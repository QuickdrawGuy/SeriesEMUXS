use super::*;

pub(crate) const PAGE: usize = 64 << 10;

pub(in crate::Graphics::Diagnostics::Watch) const KERNEL_PAGE: usize = 4096;

pub(in crate::Graphics::Diagnostics::Watch) struct Journal {
    pub(in crate::Graphics::Diagnostics::Watch) asked: u64,

    pub(in crate::Graphics::Diagnostics::Watch) written: BTreeMap<usize, u64>,

    pub(in crate::Graphics::Diagnostics::Watch) found: Vec<usize>,

    pub(in crate::Graphics::Diagnostics::Watch) ahead: Vec<(usize, usize)>,
    pub(in crate::Graphics::Diagnostics::Watch) ahead_asked: u64,

    pub(in crate::Graphics::Diagnostics::Watch) kept: bool,
}

impl Journal {
    #[inline]
    pub(in crate::Graphics::Diagnostics::Watch) fn has_ahead(&self, first: usize, last: usize) -> bool {
        self.ahead.iter().any(|&(a, b)| a <= first && last <= b)
    }
}

pub(in crate::Graphics::Diagnostics::Watch) static JOURNAL: RwLock<Journal> = RwLock::new(Journal {
    asked: 0,
    written: BTreeMap::new(),
    found: Vec::new(),
    ahead: Vec::new(),
    ahead_asked: 0,
    kept: false,
});

pub(in crate::Graphics::Diagnostics::Watch) static AHEAD_KEPT: AtomicBool = AtomicBool::new(false);

pub(in crate::Graphics::Diagnostics::Watch) fn record_kernel_pages(written: &mut BTreeMap<usize, u64>, found: &[usize], now: u64) {
    let mut prev = usize::MAX;
    for &at in found {
        let page = at / PAGE;
        if page != prev {
            prev = page;
            written.insert(page, now);
        }
    }
}

pub(in crate::Graphics::Diagnostics::Watch) const AHEAD_GAP: usize = (8 << 20) / PAGE;

pub(in crate::Graphics::Diagnostics::Watch) const AHEAD_MAX: usize = (1 << 30) / PAGE;

pub(crate) fn ask_ahead(ranges: &[(usize, usize)]) {
    let _zone = crate::Profiling::zone!("write watch: ask ahead");
    if AHEAD_KEPT.load(std::sync::atomic::Ordering::Acquire) {
        return;
    }
    let mut pieces: Vec<(usize, usize)> = ranges
        .iter()
        .filter(|r| r.0 < r.1)
        .map(|&(start, end)| (start / PAGE, end.div_ceil(PAGE)))
        .collect();

    {
        let g = guards();
        let before = pieces.len();
        pieces.retain(|p| !known_view_in_range(&g, p.0, p.1));
        for _ in pieces.len()..before {
            crate::Graphics::VmCalls::spared();
        }
    }
    if pieces.len() < 2 {
        return;
    }
    pieces.sort_unstable();
    let mut j = journal_write();

    if j.kept {
        return;
    }
    let j = &mut *j;
    j.asked += 1;
    j.ahead_asked = j.asked;
    j.ahead.clear();
    let mut i = 0;
    while i < pieces.len() {
        let first = pieces[i].0;
        let mut last = pieces[i].1;
        let mut k = i + 1;
        while k < pieces.len()
            && pieces[k].0 <= last + AHEAD_GAP
            && last.max(pieces[k].1) - first <= AHEAD_MAX
        {
            last = last.max(pieces[k].1);
            k += 1;
        }
        ask_run(j, &pieces[i..k]);
        i = k;
    }
}

pub(crate) fn ask_ahead_done() {
    if AHEAD_KEPT.load(std::sync::atomic::Ordering::Acquire) {
        return;
    }
    let mut j = journal_write();
    if !j.kept {
        j.ahead.clear();
    }
}

pub(crate) fn ask_once(ranges: &[(usize, usize)]) {
    let _zone = crate::Profiling::zone!("write watch: one asking");
    ask_once_end();
    ask_ahead(ranges);
    let mut j = journal_write();
    let j = &mut *j;
    if j.ahead.is_empty() {
        j.asked += 1;
        j.ahead_asked = j.asked;
    }

    for &(start, end) in ranges {
        if start >= end {
            continue;
        }
        let (first, last) = (start / PAGE, end.div_ceil(PAGE));
        if !j.has_ahead(first, last) && ask_kernel(j, first, last) {
            j.ahead.push((first, last));
        }
    }
    j.kept = !j.ahead.is_empty();
    AHEAD_KEPT.store(j.kept, std::sync::atomic::Ordering::Release);
}

pub(crate) fn ask_once_end() {
    if !AHEAD_KEPT.load(std::sync::atomic::Ordering::Acquire) {
        return;
    }
    let mut j = journal_write();
    if j.kept {
        j.kept = false;
        j.ahead.clear();
        AHEAD_KEPT.store(false, std::sync::atomic::Ordering::Release);
    }
}

pub(crate) fn wrote(at: usize, len: usize) {
    if len == 0 || !AHEAD_KEPT.load(std::sync::atomic::Ordering::Acquire) {
        return;
    }
    let mut j = journal_write();
    if !j.kept {
        return;
    }
    j.asked += 1;
    let now = j.asked;
    j.ahead_asked = now;
    for page in at / PAGE..at.saturating_add(len).div_ceil(PAGE) {
        j.written.insert(page, now);
    }
}

pub(in crate::Graphics::Diagnostics::Watch) fn ask_run(j: &mut Journal, pieces: &[(usize, usize)]) {
    if pieces.len() < 2 {
        return;
    }
    let first = pieces[0].0;
    let last = pieces.iter().map(|p| p.1).max().unwrap_or(first);
    if ask_kernel(j, first, last) {
        j.ahead.push((first, last));
        return;
    }
    let (a, b) = pieces.split_at(pieces.len() / 2);
    ask_run(j, a);
    ask_run(j, b);
}

pub(in crate::Graphics::Diagnostics::Watch) fn ask_kernel(j: &mut Journal, first: usize, last: usize) -> bool {
    let _zone = crate::Profiling::zone!("write watch: GetWriteWatch over the asked run");
    if first >= last {
        return false;
    }
    if known_view_in_range(&guards(), first, last) {
        crate::Graphics::VmCalls::spared();
        return false;
    }
    use windows_sys::Win32::System::Memory::GetWriteWatch;
    const WRITE_WATCH_FLAG_RESET: u32 = 1;
    let mut count = (last - first) * PAGE / KERNEL_PAGE;
    j.found.resize(count.max(j.found.len()), 0);
    let mut granularity = 0;
    // SAFETY: the answer buffer holds `count` entries.
    let failed = crate::Graphics::VmCalls::timed(
        || unsafe {
            GetWriteWatch(
                WRITE_WATCH_FLAG_RESET,
                (first * PAGE) as *const _,
                (last - first) * PAGE,
                j.found.as_mut_ptr().cast(),
                &mut count,
                &mut granularity,
            )
        },
        |r| {
            if *r == 0 {
                crate::Graphics::VmCalls::Vm::Watch
            } else {
                crate::Graphics::VmCalls::Vm::WatchFailed
            }
        },
    ) != 0;
    if failed {
        return false;
    }
    let now = j.ahead_asked;
    record_kernel_pages(&mut j.written, &j.found[..count], now);
    true
}

pub(crate) fn asked(start: usize, end: usize) -> Option<(u64, Vec<(usize, u64)>)> {
    let (first, last) = (start / PAGE, end.div_ceil(PAGE));
    let j = journal_read();
    j.has_ahead(first, last).then(|| {
        (
            j.ahead_asked,
            j.written
                .range(first..last)
                .map(|(&p, &w)| (p, w))
                .collect(),
        )
    })
}

pub(crate) fn writes(start: usize, end: usize) -> Option<(u64, Vec<(usize, u64)>)> {
    let _zone = crate::Profiling::zone_fine!("write watch: writes in a range");
    use windows_sys::Win32::System::Memory::GetWriteWatch;
    const WRITE_WATCH_FLAG_RESET: u32 = 1;
    let (first, last) = (start / PAGE, end.div_ceil(PAGE));

    {
        let j = journal_read();
        if j.has_ahead(first, last) {
            return Some((
                j.ahead_asked,
                j.written
                    .range(first..last)
                    .map(|(&p, &w)| (p, w))
                    .collect(),
            ));
        }
        if j.asked > 0 && first < last && is_all_clean(&guards(), first, last) {
            crate::Graphics::VmCalls::spared();
            return Some((
                j.asked,
                j.written
                    .range(first..last)
                    .map(|(&p, &w)| (p, w))
                    .collect(),
            ));
        }
    }
    let mut j = journal_write();
    let j = &mut *j;

    if j.has_ahead(first, last) {
        return Some((
            j.ahead_asked,
            j.written
                .range(first..last)
                .map(|(&p, &w)| (p, w))
                .collect(),
        ));
    }
    let mut count = (last - first) * PAGE / KERNEL_PAGE;
    j.found.resize(count.max(j.found.len()), 0);
    let mut granularity = 0;

    let view = known_view_in_range(&guards(), first, last);
    if view {
        crate::Graphics::VmCalls::spared();
    }
    // SAFETY: the answer buffer holds `count` entries.
    let failed = view
        || crate::Graphics::VmCalls::timed(
            || unsafe {
                GetWriteWatch(
                    WRITE_WATCH_FLAG_RESET,
                    (first * PAGE) as *const _,
                    (last - first) * PAGE,
                    j.found.as_mut_ptr().cast(),
                    &mut count,
                    &mut granularity,
                )
            },
            |r| {
                if *r == 0 {
                    crate::Graphics::VmCalls::Vm::Watch
                } else {
                    crate::Graphics::VmCalls::Vm::WatchFailed
                }
            },
        ) != 0;
    let guarded = if failed {
        count = 0;
        let written = guard(first * PAGE, last * PAGE);
        written?
    } else {
        Vec::new()
    };
    j.asked += 1;
    let now = j.asked;
    record_kernel_pages(&mut j.written, &j.found[..count], now);
    for page in guarded {
        j.written.insert(page, now);
    }
    Some((
        now,
        j.written
            .range(first..last)
            .map(|(&p, &w)| (p, w))
            .collect(),
    ))
}

pub(in crate::Graphics::Diagnostics::Watch) const BLOCK: usize = PAGE;

pub(in crate::Graphics::Diagnostics::Watch) struct Guards {
    pub(in crate::Graphics::Diagnostics::Watch) protected: BTreeSet<usize>,

    pub(in crate::Graphics::Diagnostics::Watch) clean: BTreeSet<usize>,

    pub(in crate::Graphics::Diagnostics::Watch) absent: BTreeSet<usize>,

    pub(in crate::Graphics::Diagnostics::Watch) alias: BTreeMap<usize, BTreeSet<usize>>,

    pub(in crate::Graphics::Diagnostics::Watch) alias_of: BTreeMap<usize, BTreeSet<usize>>,

    pub(in crate::Graphics::Diagnostics::Watch) views: BTreeSet<usize>,

    pub(in crate::Graphics::Diagnostics::Watch) next_write: u64,

    pub(in crate::Graphics::Diagnostics::Watch) writing: Vec<(u64, usize, usize)>,
}

impl Guards {
    pub(in crate::Graphics::Diagnostics::Watch) fn is_writing(&self, block: usize) -> bool {
        !self.writing.is_empty()
            && self
                .writing
                .iter()
                .any(|&(_, a, b)| a <= block && block < b)
    }
}

pub(in crate::Graphics::Diagnostics::Watch) struct WritePin(pub(in crate::Graphics::Diagnostics::Watch) u64);

impl Drop for WritePin {
    fn drop(&mut self) {
        let mut g = guards();
        if let Some(i) = g.writing.iter().position(|w| w.0 == self.0) {
            g.writing.swap_remove(i);
        }
    }
}

pub(in crate::Graphics::Diagnostics::Watch) static GUARDS: Mutex<Guards> = Mutex::new(Guards {
    protected: BTreeSet::new(),
    clean: BTreeSet::new(),
    absent: BTreeSet::new(),
    alias: BTreeMap::new(),
    alias_of: BTreeMap::new(),
    views: BTreeSet::new(),
    next_write: 1,
    writing: Vec::new(),
});

pub(crate) const MANY_VIEWS: usize = 64;

pub(crate) static ALIASES: [std::sync::atomic::AtomicU64; 3] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 3];

pub(in crate::Graphics::Diagnostics::Watch) fn known_view(g: &Guards, block: usize) -> bool {
    g.views.contains(&block) || g.protected.contains(&block) || g.absent.contains(&block)
}

pub(in crate::Graphics::Diagnostics::Watch) fn known_view_in_range(g: &Guards, first: usize, last: usize) -> bool {
    if first >= last {
        return false;
    }
    g.views.range(first..last).next().is_some()
        || g.protected.range(first..last).next().is_some()
        || g.absent.range(first..last).next().is_some()
}

pub(in crate::Graphics::Diagnostics::Watch) fn is_all_clean(g: &Guards, first: usize, last: usize) -> bool {
    if first >= last {
        return false;
    }
    let mut expected = first;
    for &b in g.clean.range(first..last) {
        if b != expected {
            return false;
        }
        expected += 1;
    }
    expected == last
}

pub(in crate::Graphics::Diagnostics::Watch) fn note_lock_wait(which: usize, started: std::time::Instant) {
    let us = started.elapsed().as_micros() as u64;
    LOCK_WAITS[which].fetch_add(us, std::sync::atomic::Ordering::Relaxed);
    if us >= 100 {
        LOCK_WAITS[2 + which].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
}

pub(in crate::Graphics::Diagnostics::Watch) fn guards() -> std::sync::MutexGuard<'static, Guards> {
    let g = match GUARDS.try_lock() {
        Ok(g) => g,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => {
            let started = std::time::Instant::now();
            let _noted = crate::Graphics::Stall::doing(crate::Graphics::Stall::Doing::GuardsLock, 0);
            let g = GUARDS.lock().unwrap_or_else(|e| e.into_inner());
            note_lock_wait(0, started);
            g
        }
    };
    crate::Graphics::Stall::took(0);
    g
}

pub(in crate::Graphics::Diagnostics::Watch) fn journal_read() -> std::sync::RwLockReadGuard<'static, Journal> {
    let g = match JOURNAL.try_read() {
        Ok(g) => g,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => {
            let started = std::time::Instant::now();
            let _noted = crate::Graphics::Stall::doing(crate::Graphics::Stall::Doing::JournalLock, 0);
            let g = JOURNAL.read().unwrap_or_else(|e| e.into_inner());
            note_lock_wait(1, started);
            g
        }
    };
    crate::Graphics::Stall::took(1);
    g
}

pub(in crate::Graphics::Diagnostics::Watch) fn journal_write() -> std::sync::RwLockWriteGuard<'static, Journal> {
    let g = match JOURNAL.try_write() {
        Ok(g) => g,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => {
            let started = std::time::Instant::now();
            let _noted = crate::Graphics::Stall::doing(crate::Graphics::Stall::Doing::JournalLock, 0);
            let g = JOURNAL.write().unwrap_or_else(|e| e.into_inner());
            note_lock_wait(1, started);
            g
        }
    };
    crate::Graphics::Stall::took(1);
    g
}

pub(crate) static LOCK_WAITS: [std::sync::atomic::AtomicU64; 4] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 4];

pub(crate) fn locks_state() -> (bool, bool, String) {
    let mut text = String::new();
    let guards_held = matches!(GUARDS.try_lock(), Err(std::sync::TryLockError::WouldBlock));
    let journal_held = matches!(
        JOURNAL.try_write(),
        Err(std::sync::TryLockError::WouldBlock)
    );
    match SPANS.try_lock() {
        Ok(s) => {
            text += &format!(
                "reads in place {} (first {:x?}), changes of mapping {:x?}, threads waiting {}",
                s.reads.len(),
                s.reads.iter().take(6).collect::<Vec<_>>(),
                s.changes.iter().take(6).collect::<Vec<_>>(),
                s.waiting
            );
        }
        Err(_) => text += "the spans' lock held",
    }
    (guards_held, journal_held, text)
}

pub(in crate::Graphics::Diagnostics::Watch) fn guard(start: usize, end: usize) -> Option<Vec<usize>> {
    let _zone = crate::Profiling::zone_fine!("guards: guard a range");

    let (first, last) = (start / BLOCK, end.div_ceil(BLOCK));
    {
        let mut g = guards();
        if known_view(&g, first) {
            if first < last && (!g.views.contains(&first) || !g.views.contains(&(last - 1))) {
                g.views.extend(first..last);
            }
            return Some(guard_view_locked(&mut g, first, last));
        }
    }
    if !is_view(start, end) {
        return None;
    }
    install();
    let mut g = guards();
    g.views.extend(first..last);
    Some(guard_view_locked(&mut g, first, last))
}
