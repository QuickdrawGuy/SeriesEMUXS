use super::*;

#[inline]
pub(in crate::Graphics::Lighting::Shadow) fn last_difference(a: &[u8], b: &[u8]) -> Option<usize> {
    let len = a.len().min(b.len());
    let (a_chunks, a_tail) = a[..len].as_chunks::<DIFF_CHUNK>();
    let (b_chunks, b_tail) = b[..len].as_chunks::<DIFF_CHUNK>();
    if let Some(i) = a_tail.iter().zip(b_tail).rposition(|(x, y)| x != y) {
        return Some(len - a_tail.len() + i);
    }
    let chunk = a_chunks.iter().zip(b_chunks).rposition(|(x, y)| x != y)?;
    a_chunks[chunk]
        .iter()
        .zip(&b_chunks[chunk])
        .rposition(|(x, y)| x != y)
        .map(|i| chunk * DIFF_CHUNK + i)
}

pub(in crate::Graphics::Lighting::Shadow) const PIECE: usize = 64 << 10;

pub(in crate::Graphics::Lighting::Shadow) type Job = Box<dyn FnOnce() + Send>;

pub(in crate::Graphics::Lighting::Shadow) struct Workers {
    pub(in crate::Graphics::Lighting::Shadow) jobs: Mutex<Vec<WideBatch>>,
    pub(in crate::Graphics::Lighting::Shadow) more: std::sync::Condvar,
    pub(in crate::Graphics::Lighting::Shadow) count: usize,
}

pub(in crate::Graphics::Lighting::Shadow) struct WideSync {
    pub(in crate::Graphics::Lighting::Shadow) remaining: std::sync::atomic::AtomicUsize,
    pub(in crate::Graphics::Lighting::Shadow) parked: std::sync::atomic::AtomicBool,
    pub(in crate::Graphics::Lighting::Shadow) lock: Mutex<()>,
    pub(in crate::Graphics::Lighting::Shadow) done: std::sync::Condvar,
}

impl WideSync {
    pub(in crate::Graphics::Lighting::Shadow) fn new() -> Self {
        Self {
            remaining: std::sync::atomic::AtomicUsize::new(0),
            parked: std::sync::atomic::AtomicBool::new(false),
            lock: Mutex::new(()),
            done: std::sync::Condvar::new(),
        }
    }

    #[inline]
    pub(in crate::Graphics::Lighting::Shadow) fn finish_one(&self) {
        if self.remaining.fetch_sub(1, Ordering::SeqCst) == 1 && self.parked.load(Ordering::SeqCst)
        {
            let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
            self.done.notify_all();
        }
    }

    pub(in crate::Graphics::Lighting::Shadow) fn wait(&self) {
        if self.remaining.load(Ordering::Acquire) == 0 {
            return;
        }
        const SPIN_US: u64 = 50;
        let spin_start = std::time::Instant::now();
        let mut spins = 0u32;
        loop {
            if self.remaining.load(Ordering::Acquire) == 0 {
                return;
            }
            spins += 1;
            if (spins & 63) == 0 && spin_start.elapsed().as_micros() >= u128::from(SPIN_US) {
                break;
            }
            std::hint::spin_loop();
        }
        let mut guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        self.parked.store(true, Ordering::SeqCst);
        let _noted = crate::Graphics::Stall::doing(
            crate::Graphics::Stall::Doing::WideWait,
            self.remaining.load(Ordering::Relaxed) as u64,
        );
        while self.remaining.load(Ordering::SeqCst) > 0 {
            guard = self.done.wait(guard).unwrap_or_else(|e| e.into_inner());
        }
        self.parked.store(false, Ordering::Release);
    }
}

pub(in crate::Graphics::Lighting::Shadow) struct WideBatch {
    pub(in crate::Graphics::Lighting::Shadow) id: u64,
    pub(in crate::Graphics::Lighting::Shadow) sync: Arc<WideSync>,
    pub(in crate::Graphics::Lighting::Shadow) jobs: std::collections::VecDeque<Job>,
}

#[inline]
pub(in crate::Graphics::Lighting::Shadow) fn take_wide_sync(count: usize) -> Arc<WideSync> {
    let sync = WIDE_SYNC_POOL.with(|pool| {
        let mut pool = pool.borrow_mut();
        if let Some(pos) = pool.iter().position(|s| Arc::strong_count(s) == 1) {
            pool.swap_remove(pos)
        } else {
            Arc::new(WideSync::new())
        }
    });
    sync.parked.store(false, Ordering::Relaxed);
    sync.remaining.store(count, Ordering::Release);
    sync
}

#[inline]
pub(in crate::Graphics::Lighting::Shadow) fn return_wide_sync(sync: Arc<WideSync>) {
    WIDE_SYNC_POOL.with(|pool| {
        let mut pool = pool.borrow_mut();
        if pool.len() < 4 {
            pool.push(sync);
        }
    });
}

#[inline(always)]
pub(crate) fn wide_behind() {
    WIDE_BEHIND.with(|b| b.set(true));
}

pub(in crate::Graphics::Lighting::Shadow) static WIDE_POOL: [AtomicU64; 7] =
    [const { AtomicU64::new(0) }; 7];

#[inline]
pub(in crate::Graphics::Lighting::Shadow) fn next_job(
    batches: &mut Vec<WideBatch>,
) -> Option<(Job, Arc<WideSync>)> {
    let pick = batches.iter().position(|b| !b.jobs.is_empty())?;
    let job = batches[pick].jobs.pop_front()?;
    let sync = Arc::clone(&batches[pick].sync);
    if batches[pick].jobs.is_empty() {
        batches.remove(pick);
    }
    Some((job, sync))
}

#[inline(always)]
pub(in crate::Graphics::Lighting::Shadow) fn wide_worker_count(
    logical: usize,
    hybrid_fast_cores: Option<usize>,
) -> usize {
    let base = (logical / 4).clamp(2, 6);
    match hybrid_fast_cores {
        Some(fast) => base.min(fast.saturating_sub(1).max(1)),
        None => base,
    }
}

pub(in crate::Graphics::Lighting::Shadow) fn workers() -> &'static Workers {
    static WORKERS: std::sync::OnceLock<Workers> = std::sync::OnceLock::new();
    static STARTED: std::sync::Once = std::sync::Once::new();
    let workers = WORKERS.get_or_init(|| {
        let logical = std::thread::available_parallelism().map_or(16, |n| n.get());
        let count = wide_worker_count(logical, crate::System::Threads::hybrid_fast_cores());
        Workers {
            jobs: Mutex::new(Vec::new()),
            more: std::sync::Condvar::new(),
            count,
        }
    });
    if !STARTED.is_completed() {
        STARTED.call_once(|| {
            for i in 0..workers.count {
                let _ = std::thread::Builder::new()
                    .name(format!("SeriesEmu-wide-{i}"))
                    .spawn(move || {
                        crate::Profiling::thread_name(&format!("SeriesEmu-wide-{i}"));
                        crate::Graphics::Host::frame_thread();
                        let workers = WORKERS.get().expect("made above");
                        loop {
                            let (job, sync) = {
                                let mut jobs =
                                    workers.jobs.lock().unwrap_or_else(|e| e.into_inner());
                                let _noted = crate::Graphics::Stall::doing(
                                    crate::Graphics::Stall::Doing::Idle,
                                    0,
                                );
                                loop {
                                    if let Some(item) = next_job(&mut jobs) {
                                        break item;
                                    }
                                    jobs = workers
                                        .more
                                        .wait(jobs)
                                        .unwrap_or_else(|e| e.into_inner());
                                }
                            };
                            let _zone = crate::Profiling::zone!("refresh job");
                            job();
                            sync.finish_one();
                            drop(sync);
                        }
                    });
            }
        });
    }
    workers
}

pub(in crate::Graphics::Lighting::Shadow) fn wide(jobs: Vec<Job>) {
    let _zone = crate::Profiling::zone!("refreshes spread over threads");
    let count = jobs.len();
    if count < 2 {
        for job in jobs {
            job();
        }
        return;
    }
    static CALLS: AtomicU64 = AtomicU64::new(0);
    let id = CALLS.fetch_add(1, Ordering::Relaxed);
    let behind = WIDE_BEHIND.with(|b| b.get());
    let started = std::time::Instant::now();
    let workers = workers();
    let sync = take_wide_sync(count);
    {
        let mut queue = workers.jobs.lock().unwrap_or_else(|e| e.into_inner());
        queue.push(WideBatch {
            id,
            sync: Arc::clone(&sync),
            jobs: std::collections::VecDeque::from(jobs),
        });
    }
    let wake = (count - 1).min(workers.count);
    if wake >= workers.count {
        workers.more.notify_all();
    } else {
        for _ in 0..wake {
            workers.more.notify_one();
        }
    }
    loop {
        let item = {
            let mut queue = workers.jobs.lock().unwrap_or_else(|e| e.into_inner());
            let foreign = queue
                .iter()
                .position(|b| !b.jobs.is_empty())
                .is_some_and(|i| queue[i].id != id);
            let item = next_job(&mut queue);
            if foreign && item.is_some() {
                WIDE_POOL[6].fetch_add(1, Ordering::Relaxed);
            }
            item
        };
        match item {
            Some((job, item_sync)) => {
                let _zone = crate::Profiling::zone!("refresh job");
                job();
                item_sync.finish_one();
                drop(item_sync);
            }
            None => break,
        }
    }
    let ran = started.elapsed();
    sync.wait();
    return_wide_sync(sync);
    let at = if behind { 3 } else { 0 };
    WIDE_POOL[at].fetch_add(1, Ordering::Relaxed);
    WIDE_POOL[at + 1].fetch_add(started.elapsed().as_micros() as u64, Ordering::Relaxed);
    WIDE_POOL[at + 2].fetch_add(
        started.elapsed().saturating_sub(ran).as_micros() as u64,
        Ordering::Relaxed,
    );
}

#[inline]
pub(crate) fn wide_run(jobs: Vec<Box<dyn FnOnce() + Send>>) {
    wide(jobs);
}

pub(in crate::Graphics::Lighting::Shadow) const WIDE_JOB: usize = 1 << 20;

pub(in crate::Graphics::Lighting::Shadow) static SNAPS: Mutex<Vec<(usize, usize, usize)>> =
    Mutex::new(Vec::new());

pub(crate) fn take_snapshots() {
    let _zone = crate::Profiling::zone!("snapshots of ranges shaders may write");
    let snaps = {
        let mut guard = SNAPS.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_empty() {
            return;
        }
        std::mem::take(&mut *guard)
    };
    RACE[6].fetch_add(snaps.len() as u64, Ordering::Relaxed);
    wide(copy_jobs(snaps));
}

#[inline]
pub(in crate::Graphics::Lighting::Shadow) fn locked<T>(
    m: &Mutex<T>,
    slot: usize,
) -> std::sync::MutexGuard<'_, T> {
    let _ = slot;
    match m.try_lock() {
        Ok(g) => g,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => m.lock().unwrap_or_else(|e| e.into_inner()),
    }
}

pub(in crate::Graphics::Lighting::Shadow) fn copy_jobs(
    copies: Vec<(usize, usize, usize)>,
) -> Vec<Job> {
    let mut jobs: Vec<Job> = Vec::new();
    let mut group: Vec<(usize, usize, usize)> = Vec::new();
    let mut bytes = 0;
    let flush = |group: &mut Vec<(usize, usize, usize)>, jobs: &mut Vec<Job>| {
        let group = std::mem::take(group);
        if !group.is_empty() {
            jobs.push(Box::new(move || {
                for (src, dst, len) in group {
                    // SAFETY: valid non-overlapping host copy and snapshot ranges.
                    unsafe {
                        std::ptr::copy_nonoverlapping(src as *const u8, dst as *mut u8, len);
                    }
                }
            }));
        }
    };
    for (src, dst, len) in copies {
        let mut at = 0;
        while at < len {
            let n = (WIDE_JOB - bytes).min(len - at);
            group.push((src + at, dst + at, n));
            at += n;
            bytes += n;
            if bytes >= WIDE_JOB {
                flush(&mut group, &mut jobs);
                bytes = 0;
            }
        }
    }
    flush(&mut group, &mut jobs);
    jobs
}

pub(crate) fn find_all(work: &[(Arc<Shadow>, usize, usize)]) -> Vec<Vec<(usize, usize)>> {
    let _zone = crate::Profiling::zone!("what shaders wrote: find changed pieces");
    let scans = work
        .iter()
        .map(|(shadow, address, end)| {
            let (from, to) = shadow.inside(*address, end.saturating_sub(*address));
            if shadow.mapped {
                mapped_read(1, to.saturating_sub(from));
            }
            match shadow
                .before
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
            {
                Some(before) => (
                    shadow.data as usize,
                    before.as_ptr() as usize,
                    shadow.start as usize,
                    from,
                    to,
                ),
                None => {
                    if from < to {
                        let id = shadow.id;
                        race(4, || {
                            format!(
                                "copy {id}: compare of {address:#x}..{end:#x} found no snapshot"
                            )
                        });
                    }
                    (0, 0, 0, 0, 0)
                }
            }
        })
        .collect();
    find_pieces(scans)
}

pub(in crate::Graphics::Lighting::Shadow) fn find_pieces(
    scans: Vec<(usize, usize, usize, usize, usize)>,
) -> Vec<Vec<(usize, usize)>> {
    type Found = Vec<(usize, usize, Vec<(usize, usize)>)>;
    type Part = (usize, usize, usize, usize, usize, usize, usize);

    let found: Arc<Mutex<Found>> = Arc::default();
    let mut jobs: Vec<Job> = Vec::new();
    let mut group: Vec<Part> = Vec::new();
    let mut bytes = 0;
    let flush = |group: &mut Vec<Part>, jobs: &mut Vec<Job>| {
        let group = std::mem::take(group);
        if group.is_empty() {
            return;
        }
        let found = Arc::clone(&found);
        jobs.push(Box::new(move || {
            let mut mine: Found = Vec::with_capacity(group.len());
            for (data, before, start, from, to, which, place) in group {
                let mut pieces = Vec::new();
                let mut at = from;
                while at < to {
                    let n = (PIECE - ((start + at) & (PIECE - 1))).min(to - at);
                    // SAFETY: within mapped copy and snapshot.
                    let (now, old) = unsafe {
                        (
                            std::slice::from_raw_parts((data + at) as *const u8, n),
                            std::slice::from_raw_parts((before + at) as *const u8, n),
                        )
                    };
                    if now != old {
                        pieces.push((at, n));
                    }
                    at += n;
                }
                mine.push((which, place, pieces));
            }
            found.lock().unwrap_or_else(|e| e.into_inner()).extend(mine);
        }));
    };
    let count = scans.len();
    for (which, (data, before, start, from, to)) in scans.into_iter().enumerate() {
        let (mut at, mut place) = (from, 0);
        while at < to {
            let room = (WIDE_JOB - bytes).max(PIECE);
            let mut next = (at + room).min(to);
            if next < to {
                next -= (start + next) & (PIECE - 1);
                if next <= at {
                    next = (at + PIECE - ((start + at) & (PIECE - 1))).min(to);
                }
            }
            group.push((data, before, start, at, next, which, place));
            bytes += next - at;
            place += 1;
            at = next;
            if bytes >= WIDE_JOB {
                flush(&mut group, &mut jobs);
                bytes = 0;
            }
        }
    }
    flush(&mut group, &mut jobs);
    wide(jobs);
    let mut found = std::mem::take(&mut *found.lock().unwrap_or_else(|e| e.into_inner()));
    found.sort_unstable_by_key(|f| (f.0, f.1));
    let mut out = vec![Vec::new(); count];
    for (which, _, pieces) in found {
        out[which].extend(pieces);
    }
    out
}

pub(in crate::Graphics::Lighting::Shadow) static BACK_CLASS: [AtomicU64; 7] =
    [const { AtomicU64::new(0) }; 7];

pub(crate) fn back_line(frames: f64) {
    let c: [f64; 7] = std::array::from_fn(|i| {
        if BACK_CLASS[i].load(Ordering::Relaxed) != 0 {
            BACK_CLASS[i].swap(0, Ordering::Relaxed) as f64 / frames
        } else {
            0.0
        }
    });
    if c.iter().all(|&v| v == 0.0) {
        return;
    }
    let mb = |v: f64| v / (1 << 20) as f64;
    tracing::debug!(
        "shader writes looked for on the CPU per frame: {:.1} MB compared in {:.0} ranges of windows outside buffers ({:.1} MB \
         snapshotted), {:.1} MB in {:.0} ranges of title buffers' copies ({:.1} MB snapshotted), of them {:.1} MB in copies \
         of 1 MiB or more (the card would look there)",
        mb(c[2]),
        c[5],
        mb(c[0]),
        mb(c[3]),
        c[6],
        mb(c[1]),
        mb(c[4]),
    );
}

#[inline]
pub(in crate::Graphics::Lighting::Shadow) fn back_piece(
    host: &mut [u8],
    old: &[u8],
    title: &mut Vec<u8>,
    runs: &mut Vec<(usize, usize)>,
    read: impl FnOnce(usize, &mut [u8]) -> bool,
) -> Option<usize> {
    let first = first_difference(host, old)?;
    let last = last_difference(host, old).unwrap_or(first);
    let n = last + 1 - first;
    let (host, old) = (&mut host[first..=last], &old[first..=last]);
    title.clear();
    title.resize(n, 0);
    if !read(first, title) {
        return None;
    }

    runs.clear();
    merge_piece(host, old, title, 0, runs);
    host.copy_from_slice(title);
    (!runs.is_empty()).then_some(first)
}

pub(in crate::Graphics::Lighting::Shadow) static MERGED: [AtomicU64; 3] =
    [const { AtomicU64::new(0) }; 3];

pub(crate) fn merged_stats() -> [u64; 3] {
    [0, 1, 2].map(|i| MERGED[i].swap(0, Ordering::Relaxed))
}

#[inline]
pub(in crate::Graphics::Lighting::Shadow) fn changed_runs(
    now: &[u8],
    was: &[u8],
) -> Vec<(usize, usize)> {
    #[cfg(target_arch = "x86_64")]
    if std::arch::is_x86_feature_detected!("avx2") {
        // SAFETY: runtime-verified AVX2 support above.
        return unsafe { changed_runs_avx2(now, was) };
    }
    changed_runs_scalar(now, was)
}

pub(in crate::Graphics::Lighting::Shadow) fn changed_runs_scalar(
    now: &[u8],
    was: &[u8],
) -> Vec<(usize, usize)> {
    let n = now.len().min(was.len());
    let mut runs = Vec::new();
    let mut i = 0;
    while i < n {
        while i + 8 <= n && now[i..i + 8] == was[i..i + 8] {
            i += 8;
        }
        while i < n && now[i] == was[i] {
            i += 1;
        }
        if i >= n {
            break;
        }
        let first = i;
        while i < n && now[i] != was[i] {
            i += 1;
        }
        runs.push((first, i - first));
    }
    runs
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
pub(in crate::Graphics::Lighting::Shadow) unsafe fn equal_mask_avx2(
    a: *const u8,
    b: *const u8,
    at: usize,
) -> u32 {
    use std::arch::x86_64::{__m256i, _mm256_cmpeq_epi8, _mm256_loadu_si256, _mm256_movemask_epi8};
    // SAFETY: caller guarantees AVX2 and `at + 32` is within both slices.
    unsafe {
        let x = _mm256_loadu_si256(a.add(at).cast::<__m256i>());
        let y = _mm256_loadu_si256(b.add(at).cast::<__m256i>());
        _mm256_movemask_epi8(_mm256_cmpeq_epi8(x, y)) as u32
    }
}
