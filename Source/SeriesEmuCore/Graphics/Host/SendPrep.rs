use std::cell::RefCell;
use std::sync::OnceLock;

use crate::Graphics::ComObjects::This;

/// Submissions below this weight (host lists, steps, and 64 KiB byte units) are not split.
const MIN_WEIGHT: u64 = 256;

/// Maximum failed split-boundary probes per submission before keeping the remainder intact.
const MAX_TRIES: usize = 4;

/// Maximum number of groups allowed by [`parts`].
const MAX_PARTS: usize = 8;

/// High-water cap for TLS scratch buffers before shrinking excess spike capacity.
const SCRATCH_SHRINK_TRIGGER: usize = 4096;
const SCRATCH_SHRINK_TARGET: usize = 1024;

#[inline(always)]
fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(init_on)
}

#[cold]
#[inline(never)]
fn init_on() -> bool {
    let on = !Err::<String, std::env::VarError>(std::env::VarError::NotPresent).is_ok_and(|v| {
        matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "0" | "off" | "false" | "no"
        )
    });
    tracing::info!(
        on,
        parts = parts(),
        "perf switch: send as prepared (each group of a submission goes to the queue once prepared)"
    );
    on
}

/// Maximum number of groups a submission can be partitioned into (clamped to `2..=8`).
#[inline(always)]
fn parts() -> usize {
    static PARTS: OnceLock<usize> = OnceLock::new();
    *PARTS.get_or_init(init_parts)
}

#[cold]
#[inline(never)]
fn init_parts() -> usize {
    Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(3usize)
        .clamp(2, MAX_PARTS)
}

// Step read classifications.
const K_REFRESH: u8 = 0;
const K_FILL: u8 = 1;
const K_HOST: u8 = 2;
const K_COPY: u8 = 3;

/// Fixed-capacity stack buffer holding `[0, .., n]` partition boundaries (`len <= MAX_PARTS + 1`).
struct Bounds {
    data: [usize; MAX_PARTS + 1],
    len: usize,
}

impl Bounds {
    #[inline(always)]
    fn whole(n: usize) -> Self {
        let mut data = [0; MAX_PARTS + 1];
        data[1] = n;
        Self { data, len: 2 }
    }

    #[inline(always)]
    fn new() -> Self {
        Self {
            data: [0; MAX_PARTS + 1],
            len: 1,
        }
    }

    #[inline(always)]
    fn push(&mut self, boundary: usize) {
        self.data[self.len] = boundary;
        self.len += 1;
    }

    #[inline(always)]
    fn as_slice(&self) -> &[usize] {
        &self.data[..self.len]
    }
}

/// Slice offsets into [`Scratch`]'s flat arenas for one title list.
#[derive(Clone, Copy)]
struct ListSpan {
    reads_start: usize,
    reads_end: usize,
    writes_start: usize,
    writes_end: usize,
    title_writes_start: usize,
}

/// Reusable thread-local arenas eliminating per-submission and per-list heap churn.
#[derive(Default)]
struct Scratch {
    line_written: Vec<(usize, usize)>,
    line_by_copy: Vec<(usize, usize, usize)>,
    reads: Vec<(usize, usize, usize, u8)>,
    writes: Vec<(usize, usize, usize)>,
    title_writes: Vec<(usize, usize)>,
    spans: Vec<ListSpan>,
    prefix_written: Vec<(usize, usize)>,
    prefix_by_copy: Vec<(usize, usize, usize)>,
    prefix_read: Vec<(usize, usize)>,
}

impl Scratch {
    #[inline]
    fn clear(&mut self) {
        self.line_written.clear();
        self.line_by_copy.clear();
        self.reads.clear();
        self.writes.clear();
        self.title_writes.clear();
        self.spans.clear();
        self.prefix_written.clear();
        self.prefix_by_copy.clear();
        self.prefix_read.clear();
    }

    #[inline]
    fn trim_spikes(&mut self) {
        fn trim<T>(v: &mut Vec<T>) {
            if v.capacity() > SCRATCH_SHRINK_TRIGGER {
                v.clear();
                v.shrink_to(SCRATCH_SHRINK_TARGET);
            }
        }
        trim(&mut self.line_written);
        trim(&mut self.line_by_copy);
        trim(&mut self.reads);
        trim(&mut self.writes);
        trim(&mut self.title_writes);
        trim(&mut self.spans);
        trim(&mut self.prefix_written);
        trim(&mut self.prefix_by_copy);
        trim(&mut self.prefix_read);
    }

    /// Merges list slices `[from_list..to_list)` into the prefix in a single batch.
    #[inline]
    fn advance_prefix(&mut self, from_list: usize, to_list: usize) {
        let w_lo = self.spans[from_list].writes_start;
        let w_hi = self.spans[to_list - 1].writes_end;
        if w_lo < w_hi {
            let slice = &self.writes[w_lo..w_hi];
            super::join_ranges(
                &mut self.prefix_written,
                slice.iter().map(|&(_, a, b)| (a, b)),
            );
            super::join_copy_ranges(&mut self.prefix_by_copy, slice.iter().copied());
        }

        let r_lo = self.spans[from_list].reads_start;
        let r_hi = self.spans[to_list - 1].reads_end;
        if r_lo < r_hi {
            let slice = &self.reads[r_lo..r_hi];
            super::join_ranges(
                &mut self.prefix_read,
                slice.iter().map(|&(_, a, b, _)| (a, b)),
            );
        }
    }

    /// Checks whether all lists from `split_at..` are dependency-closed against the prefix.
    #[inline]
    fn is_closed(&self, split_at: usize) -> bool {
        let span = self.spans[split_at];

        if !self.prefix_read.is_empty() {
            for &(a, b) in &self.title_writes[span.title_writes_start..] {
                if super::touches(&self.prefix_read, a, b) {
                    return false;
                }
            }
        }

        if !self.prefix_written.is_empty() {
            for &(copy, a, b, kind) in &self.reads[span.reads_start..] {
                let hit = if kind == K_REFRESH {
                    super::touches_other(&self.prefix_written, &self.prefix_by_copy, copy, a, b)
                } else {
                    super::touches(&self.prefix_written, a, b)
                };
                if hit {
                    return false;
                }
            }
        }

        true
    }
}

thread_local! {
    static SCRATCH: RefCell<Scratch> = RefCell::new(Scratch::default());
}

/// Computes partition boundaries `[0, .., n]` for title lists that can run immediately.
fn plan(lists: &[This]) -> Bounds {
    use super::Step;

    let n = lists.len();
    if n < 2 {
        return Bounds::whole(n);
    }

    for i in 1..n {
        let l = lists[i];
        if !l.is_null() && lists[..i].contains(&l) {
            return Bounds::whole(n);
        }
    }

    // Pass 1: gather host lists, total weight, and last `Step::Run` index before
    // taking `super::line()` or building dependency arenas.
    let mut host_groups: Vec<(Vec<&super::HostList>, u64)> = Vec::with_capacity(n);
    let mut total = 0u64;
    let mut last_run: Option<usize> = None;

    for (i, &l) in lists.iter().enumerate() {
        let list_hosts = crate::Graphics::List::host_lists_of(l);
        let mut weight = 0u64;
        for &h in &list_hosts {
            let d = h.deferred();
            weight += 1 + d.copies.len() as u64;
            for step in &d.copies {
                match step {
                    Step::Copy(_, _, len, _) | Step::Fill(_, _, len, _) => {
                        weight += (*len >> 16) as u64;
                    }
                    Step::Run(_) => last_run = Some(i),
                    _ => {}
                }
            }
        }
        total += weight;
        host_groups.push((list_hosts, weight));
    }

    if total < MIN_WEIGHT {
        return Bounds::whole(n);
    }

    let p = parts();
    let target_count = p - 1;
    let mut targets = [0u64; MAX_PARTS];
    for k in 1..p {
        targets[k - 1] = total >> (p - k);
    }

    // Every boundary `j <= last_run` fails `closed` because `lists[j..]` contains a `Run`.
    if let Some(run_idx) = last_run {
        if run_idx + 1 >= n {
            return Bounds::whole(n);
        }
        let mut w = 0u64;
        let mut pre_tries = 0usize;
        for j in 1..=run_idx {
            w += host_groups[j - 1].1;
            if w >= targets[0] {
                pre_tries += 1;
                if pre_tries >= MAX_TRIES {
                    return Bounds::whole(n);
                }
            }
        }
    }

    SCRATCH.with_borrow_mut(|scratch| {
        scratch.clear();

        {
            let line = super::line();
            scratch.line_written.extend_from_slice(&line.written);
            scratch.line_by_copy.extend_from_slice(&line.by_copy);
        }

        let has_line_writes = !scratch.line_written.is_empty();
        scratch.spans.reserve(n);

        for (hosts, _) in &host_groups {
            let reads_start = scratch.reads.len();
            let writes_start = scratch.writes.len();
            let title_writes_start = scratch.title_writes.len();

            for &h in hosts {
                let d = h.deferred();
                for step in &d.copies {
                    match step {
                        &Step::Copy(dst, src, len, _) => {
                            let src_end = src + len;
                            let dst_end = dst + len;
                            scratch.reads.push((0, src, src_end, K_COPY));
                            scratch.reads.push((0, dst, dst_end, K_COPY));
                            scratch.title_writes.push((dst, dst_end));
                            if has_line_writes
                                && (super::touches(&scratch.line_written, src, src_end)
                                    || super::touches(&scratch.line_written, dst, dst_end))
                            {
                                scratch.writes.push((0, dst, dst_end));
                            }
                        }
                        &Step::Fill(_, src, len, _) => {
                            scratch.reads.push((0, src, src + len, K_FILL));
                        }
                        Step::HostRead(src, len, _) => {
                            scratch.reads.push((0, *src, *src + *len, K_HOST));
                        }
                        Step::Refresh(copy, address, len, _)
                        | Step::Exact(copy, address, len, _) => {
                            let from = *address;
                            let to = from + *len;
                            let mine = std::sync::Arc::as_ptr(copy) as usize;
                            scratch.reads.push((mine, from, to, K_REFRESH));
                            if matches!(step, Step::Refresh(..))
                                && has_line_writes
                                && super::touches_other(
                                    &scratch.line_written,
                                    &scratch.line_by_copy,
                                    mine,
                                    from,
                                    to,
                                )
                            {
                                for &(o, a, b) in &scratch.line_by_copy {
                                    if o != mine && a < to && from < b {
                                        scratch.writes.push((o, a.max(from), b.min(to)));
                                    }
                                }
                            }
                        }
                        Step::GpuWrite(copy, address, len) => {
                            scratch.writes.push((
                                std::sync::Arc::as_ptr(copy) as usize,
                                *address,
                                *address + *len,
                            ));
                        }
                        Step::Run(_) | Step::Host(_) => {}
                    }
                }
                for &(_, at, [row, rows, pitch]) in d.backs.iter() {
                    if row > 0 && rows > 0 {
                        let span = rows
                            .saturating_sub(1)
                            .saturating_mul(pitch)
                            .saturating_add(row);
                        scratch.writes.push((0, at, at.saturating_add(span)));
                    }
                }
            }

            scratch.spans.push(ListSpan {
                reads_start,
                reads_end: scratch.reads.len(),
                writes_start,
                writes_end: scratch.writes.len(),
                title_writes_start,
            });
        }

        let mut bounds = Bounds::new();
        let mut t = 0usize;
        let mut weight = 0u64;
        let mut prefix_until = 0usize;
        let mut tries = 0usize;

        for j in 1..n {
            weight += host_groups[j - 1].1;
            if weight < targets[t] {
                continue;
            }
            if last_run.is_some_and(|r| j <= r) {
                tries += 1;
                if tries >= MAX_TRIES {
                    break;
                }
                continue;
            }

            if prefix_until < j {
                scratch.advance_prefix(prefix_until, j);
                prefix_until = j;
            }

            if scratch.is_closed(j) {
                bounds.push(j);
                while t < target_count && weight >= targets[t] {
                    t += 1;
                }
                if t >= target_count {
                    break;
                }
            } else {
                tries += 1;
                if tries >= MAX_TRIES {
                    break;
                }
            }
        }

        bounds.push(n);
        scratch.trim_spikes();
        bounds
    })
}

/// Dispatches ready lists from `submit_cut` group-by-group as each group is prepared.
/// Returns `false` when disabled so the caller submits them in one batch.
pub(crate) fn execute(host: &super::Host, lists: &[This], queue: usize) -> bool {
    if !on() {
        return false;
    }
    let bounds = plan(lists);
    for pair in bounds.as_slice().windows(2) {
        let (taken, order) = crate::Graphics::List::detach(&lists[pair[0]..pair[1]]);
        host.execute_late(taken, order, queue, [0; 2]);
    }
    true
}