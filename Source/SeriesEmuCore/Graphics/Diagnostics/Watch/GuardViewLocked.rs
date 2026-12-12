use super::*;

pub(in crate::Graphics::Diagnostics::Watch) fn guard_view_locked(g: &mut Guards, first: usize, last: usize) -> Vec<usize> {
    let _zone = crate::Profiling::zone_fine!("guards: guard a view");
    if first >= last {
        return Vec::new();
    }

    let mut expected = first;
    for &b in g.clean.range(first..last) {
        if b != expected {
            break;
        }
        expected += 1;
    }
    if expected == last {
        return Vec::new();
    }
    let mut written = Vec::new();
    let mut run: Option<usize> = None;

    let clean: Vec<usize> = g.clean.range(expected..last).copied().collect();
    let mut next_clean = 0;
    let mut uncommitted_until = expected;
    for block in expected..=last {
        while next_clean < clean.len() && clean[next_clean] < block {
            next_clean += 1;
        }
        let is_clean = next_clean < clean.len() && clean[next_clean] == block;
        if block < last && g.is_writing(block) {
            if let Some(from) = run.take() {
                protect(g, from, block);
            }

            written.extend(block * BLOCK / PAGE..(block + 1) * BLOCK / PAGE);
            continue;
        }
        let mut open = block < last && !is_clean;
        if open && g.absent.contains(&block) {
            if block >= uncommitted_until {
                uncommitted_until = uncommitted_end(block);
            }
            open = block >= uncommitted_until;
            if open {
                g.absent.remove(&block);
            }
        }
        if open {
            written.extend(block * BLOCK / PAGE..(block + 1) * BLOCK / PAGE);
            if g.protected.contains(&block) {
                g.clean.insert(block);

                protect_aliases(g, block, block + 1);
            } else {
                run.get_or_insert(block);
                continue;
            }
        }
        if let Some(from) = run.take() {
            protect(g, from, block);
        }
    }
    written
}

pub(in crate::Graphics::Diagnostics::Watch) fn is_view(start: usize, end: usize) -> bool {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_MAPPED, MEMORY_BASIC_INFORMATION, VirtualQuery,
    };
    let mut at = start;
    loop {
        // SAFETY: plain data filled in by the query.
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: a valid out pointer of the right size.
        let n = crate::Graphics::VmCalls::timed(
            || unsafe { VirtualQuery(at as *const _, &mut info, size_of_val(&info)) },
            |_| crate::Graphics::VmCalls::Vm::Query,
        );
        if n == 0 {
            return false;
        }
        if info.Type == MEM_MAPPED {
            return true;
        }

        if info.State == MEM_COMMIT {
            return false;
        }

        let next = (info.BaseAddress as usize).saturating_add(info.RegionSize);
        if next <= at || next >= end {
            return true;
        }
        at = next;
    }
}

pub(in crate::Graphics::Diagnostics::Watch) fn protect(g: &mut Guards, from: usize, to: usize) {
    let _zone = crate::Profiling::zone!("guards: protect blocks");
    use windows_sys::Win32::System::Memory::{PAGE_READONLY, VirtualProtect};
    let set = |from: usize, to: usize| {
        let mut old = 0;
        // SAFETY: title view memory; only its protection changes.
        crate::Graphics::VmCalls::timed(
            || unsafe {
                VirtualProtect(
                    (from * BLOCK) as *const _,
                    (to - from) * BLOCK,
                    PAGE_READONLY,
                    &mut old,
                )
            },
            |_| crate::Graphics::VmCalls::Vm::Protect,
        ) != 0
    };
    let note = |g: &mut Guards, from: usize, to: usize| {
        g.protected.extend(from..to);
        g.clean.extend(from..to);
    };
    if set(from, to) {
        note(g, from, to);
    } else {
        for block in from..to {
            if set(block, block + 1) {
                note(g, block, block + 1);
            } else if block < uncommitted_end(block) {
                g.absent.insert(block);
            }
        }
    }
    protect_aliases(g, from, to);
}

pub(crate) fn views_mapped(at: usize, len: usize) {
    if len == 0 {
        return;
    }
    let mut others = Vec::new();
    for block in at / BLOCK..at.saturating_add(len).div_ceil(BLOCK) {
        let aliases = crate::Graphics::TitleViews::aliases_of_block(block * BLOCK);
        if aliases.len() < MANY_VIEWS {
            others.extend(aliases.into_iter().map(|a| a / BLOCK));
        }
    }
    if others.is_empty() {
        return;
    }
    let mut g = guards();
    for block in others {
        if g.protected.contains(&block) && g.clean.remove(&block) {
            ALIASES[1].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }
}

pub(crate) fn read_only_why(at: usize, len: usize) -> u8 {
    if len == 0 {
        return 3;
    }
    let (first, last) = (at / BLOCK, at.saturating_add(len).div_ceil(BLOCK));
    let g = match GUARDS.try_lock() {
        Ok(g) => g,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return 1,
    };
    if g.protected.range(first..last).count() == last - first {
        return 0;
    }
    let known = |b: &usize| {
        g.protected.contains(b)
            || g.absent.contains(b)
            || g.views.contains(b)
            || g.alias.contains_key(b)
            || g.alias_of.contains_key(b)
    };
    if (first..last).all(|b| known(&b)) {
        2
    } else {
        3
    }
}

pub(in crate::Graphics::Diagnostics::Watch) fn set_block(block: usize, protection: u32) -> bool {
    use windows_sys::Win32::System::Memory::VirtualProtect;
    let mut old = 0;
    // SAFETY: title view memory; only its protection changes.
    crate::Graphics::VmCalls::timed(
        || unsafe { VirtualProtect((block * BLOCK) as *const _, BLOCK, protection, &mut old) },
        |_| crate::Graphics::VmCalls::Vm::Protect,
    ) != 0
}

pub(in crate::Graphics::Diagnostics::Watch) fn protect_aliases(g: &mut Guards, from: usize, to: usize) {
    use windows_sys::Win32::System::Memory::PAGE_READONLY;
    for block in from..to {
        if !g.protected.contains(&block) {
            continue;
        }
        let aliases = crate::Graphics::TitleViews::aliases_of_block(block * BLOCK);
        if aliases.len() >= MANY_VIEWS {
            ALIASES[2].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            continue;
        }
        if !aliases.is_empty() && !g.alias_of.contains_key(&block) {
            ALIASES[0].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        for alias in aliases {
            let a = alias / BLOCK;

            let read_only = g.protected.contains(&a) || g.alias.contains_key(&a);
            if !read_only && (g.is_writing(a) || !set_block(a, PAGE_READONLY)) {
                g.clean.remove(&block);
                continue;
            }
            g.alias.entry(a).or_default().insert(block);
            g.alias_of.entry(block).or_default().insert(a);
        }
    }
}

pub(in crate::Graphics::Diagnostics::Watch) fn release_aliases(g: &mut Guards, block: usize) -> usize {
    use windows_sys::Win32::System::Memory::PAGE_READWRITE;
    let mut opened = 0;
    for a in g.alias_of.remove(&block).unwrap_or_default() {
        let Some(shown) = g.alias.get_mut(&a) else {
            continue;
        };
        shown.remove(&block);
        if shown.is_empty() {
            g.alias.remove(&a);
            if !g.protected.contains(&a) {
                opened += usize::from(set_block(a, PAGE_READWRITE));
            }
        }
    }
    opened
}

pub(in crate::Graphics::Diagnostics::Watch) fn uncommitted_end(block: usize) -> usize {
    use windows_sys::Win32::System::Memory::{
        MEM_FREE, MEM_RESERVE, MEMORY_BASIC_INFORMATION, VirtualQuery,
    };
    // SAFETY: plain data filled in by the query.
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: a valid out pointer of the right size.
    let n = crate::Graphics::VmCalls::timed(
        || unsafe { VirtualQuery((block * BLOCK) as *const _, &mut info, size_of_val(&info)) },
        |_| crate::Graphics::VmCalls::Vm::Query,
    );
    if n != 0 && matches!(info.State, MEM_RESERVE | MEM_FREE) {
        (info.BaseAddress as usize).saturating_add(info.RegionSize) / BLOCK
    } else {
        block
    }
}

pub(in crate::Graphics::Diagnostics::Watch) fn open(g: &mut Guards, start: usize, end: usize) -> bool {
    let mut to_open = Vec::new();
    let opened = open_into(g, start, end, &mut to_open);
    open_blocks(to_open);
    opened
}

pub(crate) fn opening(ranges: impl Iterator<Item = (usize, usize)>) {
    let ranges: Vec<(usize, usize)> = ranges.collect();
    for &(at, len) in &ranges {
        crate::Graphics::Finals::written(at, len, true);
    }
    let ranges = ranges.into_iter();

    let mut spans: Vec<(usize, usize)> = Vec::new();
    for (at, len) in ranges {
        spans.push((at, at.saturating_add(len)));
    }
    let mut g = guards();

    let mut to_open = Vec::new();
    for (a, b) in spans {
        open_into(&mut g, a, b, &mut to_open);
    }
    open_blocks(to_open);
}

pub(in crate::Graphics::Diagnostics::Watch) fn open_into(g: &mut Guards, start: usize, end: usize, to_open: &mut Vec<usize>) -> bool {
    let range = start / BLOCK..end.div_ceil(BLOCK);
    let blocks: Vec<usize> = g.protected.range(range.clone()).copied().collect();

    let shown: Vec<usize> = g
        .alias
        .range(range)
        .flat_map(|(_, s)| s.iter().copied())
        .collect();
    let mut opened = false;
    for block in blocks.into_iter().chain(shown) {
        if g.protected.remove(&block) {
            g.clean.remove(&block);

            to_open.push(block);
            opened = true;
        }

        opened |= release_aliases(g, block) > 0;
    }
    opened
}

pub(in crate::Graphics::Diagnostics::Watch) fn open_blocks(mut to_open: Vec<usize>) {
    let _zone = crate::Profiling::zone!("guards: open blocks");
    use windows_sys::Win32::System::Memory::PAGE_READWRITE;
    if !to_open.is_empty() {
        to_open.sort_unstable();
        to_open.dedup();
        let mut i = 0;
        while i < to_open.len() {
            let mut k = i + 1;
            while k < to_open.len() && to_open[k] == to_open[k - 1] + 1 {
                k += 1;
            }

            if !set_blocks(to_open[i], to_open[k - 1] + 1, PAGE_READWRITE) {
                for &block in &to_open[i..k] {
                    set_block(block, PAGE_READWRITE);
                }
            }
            i = k;
        }
    }
}

pub(in crate::Graphics::Diagnostics::Watch) fn set_blocks(from: usize, to: usize, protection: u32) -> bool {
    use windows_sys::Win32::System::Memory::VirtualProtect;
    let mut old = 0;
    // SAFETY: title view memory; only its protection changes.
    crate::Graphics::VmCalls::timed(
        || unsafe {
            VirtualProtect(
                (from * BLOCK) as *const _,
                (to - from) * BLOCK,
                protection,
                &mut old,
            )
        },
        |_| crate::Graphics::VmCalls::Vm::Protect,
    ) != 0
}

#[must_use]
pub(crate) fn writing(at: usize, len: usize) -> Writing {
    write_begins(at, len);
    Writing(at, len)
}

pub(crate) struct Writing(pub(in crate::Graphics::Diagnostics::Watch) usize, pub(in crate::Graphics::Diagnostics::Watch) usize);

impl Drop for Writing {
    fn drop(&mut self) {
        write_told(self.0, self.1);
    }
}

pub(in crate::Graphics::Diagnostics::Watch) fn write_begins(at: usize, len: usize) {
    if len == 0 {
        return;
    }

    crate::Graphics::Finals::written(at, len, false);

    let end = at.saturating_add(len);
    let mut g = guards();
    open(&mut g, at, end);
}

pub(in crate::Graphics::Diagnostics::Watch) fn write_told(at: usize, len: usize) {
    crate::Graphics::TextureEvents::ours(at, len);
}

pub(crate) fn our_write<R>(at: usize, len: usize, write: impl FnOnce() -> R) -> R {
    crate::Graphics::Finals::written(at, len, true);

    crate::Graphics::BufferObjects::layer_writes(at, len);

    crate::Graphics::TextureEvents::ours(at, len);

    let pin = if len > 0 {
        let end = at.saturating_add(len);
        let (first, last) = (at / BLOCK, end.div_ceil(BLOCK));
        let mut g = guards();
        open(&mut g, at, end);
        let id = g.next_write;
        g.next_write = g.next_write.wrapping_add(1);
        g.writing.push((id, first, last));
        Some(WritePin(id))
    } else {
        None
    };
    let r = write();
    drop(pin);

    crate::Graphics::HeapFeed::layer_wrote(at, len);
    r
}

pub fn kernel_write_begins(at: usize, len: usize) {
    write_begins(at, len);
}

pub fn kernel_wrote(at: usize, len: usize) {
    write_told(at, len);
}

pub(in crate::Graphics::Diagnostics::Watch) struct Spans {
    pub(in crate::Graphics::Diagnostics::Watch) next: u64,

    pub(in crate::Graphics::Diagnostics::Watch) reads: Vec<(u64, usize, usize)>,

    pub(in crate::Graphics::Diagnostics::Watch) changes: Vec<(u64, usize, usize, bool)>,

    pub(in crate::Graphics::Diagnostics::Watch) waiting: usize,
}

pub(in crate::Graphics::Diagnostics::Watch) static SPANS: Mutex<Spans> = Mutex::new(Spans {
    next: 0,
    reads: Vec::new(),
    changes: Vec::new(),
    waiting: 0,
});

pub(in crate::Graphics::Diagnostics::Watch) static SPANS_LEFT: std::sync::Condvar = std::sync::Condvar::new();

pub(in crate::Graphics::Diagnostics::Watch) fn spans() -> std::sync::MutexGuard<'static, Spans> {
    SPANS.lock().unwrap_or_else(|e| e.into_inner())
}

pub(in crate::Graphics::Diagnostics::Watch) fn spans_wait(
    mut s: std::sync::MutexGuard<'static, Spans>,
    what: crate::Graphics::Stall::Doing,
    at: usize,
) -> std::sync::MutexGuard<'static, Spans> {
    let _noted = crate::Graphics::Stall::doing(what, at as u64);
    s.waiting += 1;
    let mut s = SPANS_LEFT.wait(s).unwrap_or_else(|e| e.into_inner());
    s.waiting -= 1;
    s
}

pub(in crate::Graphics::Diagnostics::Watch) fn meet(a: usize, b: usize, c: usize, d: usize) -> bool {
    a < d && c < b
}

impl Spans {
    pub(in crate::Graphics::Diagnostics::Watch) fn read(&mut self, at: usize, end: usize) -> Span {
        self.next += 1;
        self.reads.push((self.next, at, end));
        Span(self.next, false)
    }
}

pub(in crate::Graphics::Diagnostics::Watch) struct Span(pub(in crate::Graphics::Diagnostics::Watch) u64, pub(in crate::Graphics::Diagnostics::Watch) bool);

impl Drop for Span {
    fn drop(&mut self) {
        let mut s = spans();
        if self.1 {
            s.changes.retain(|c| c.0 != self.0);
        } else if let Some(i) = s.reads.iter().position(|r| r.0 == self.0) {
            s.reads.swap_remove(i);
        }
        if s.waiting > 0 {
            SPANS_LEFT.notify_all();
        }
    }
}

pub(crate) static REMAPS: [std::sync::atomic::AtomicU64; 3] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 3];

pub(crate) static VIEW_CALLS: [std::sync::atomic::AtomicU64; 12] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 12];

pub(in crate::Graphics::Diagnostics::Watch) static CHANGED: [std::sync::atomic::AtomicUsize; 2] = [
    std::sync::atomic::AtomicUsize::new(usize::MAX),
    std::sync::atomic::AtomicUsize::new(0),
];

#[derive(Clone, Copy)]
pub enum ViewShort {
    Section,

    Place,

    Placeholders,

    Joined,
}

pub fn title_memory_view_short(why: ViewShort, n: usize) {
    let i = match why {
        ViewShort::Section => 8,
        ViewShort::Place => 9,
        ViewShort::Placeholders => 10,
        ViewShort::Joined => 11,
    };
    VIEW_CALLS[i].fetch_add(n as u64, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) static VIEWS_ALIVE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn title_memory_view_call(map: bool, pages: usize, alive: usize) {
    use std::sync::atomic::Ordering::Relaxed;
    let i = if map { 0 } else { 2 };
    VIEW_CALLS[i].fetch_add(1, Relaxed);
    VIEW_CALLS[i + 1].fetch_add(pages as u64, Relaxed);
    VIEWS_ALIVE.store(alive as u64, Relaxed);
}

pub fn title_memory_view_cut(again: usize) {
    use std::sync::atomic::Ordering::Relaxed;
    VIEW_CALLS[4].fetch_add(1, Relaxed);
    VIEW_CALLS[5].fetch_add(again as u64, Relaxed);
}
