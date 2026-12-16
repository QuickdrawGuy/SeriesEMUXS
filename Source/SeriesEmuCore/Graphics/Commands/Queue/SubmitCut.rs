use super::*;

use std::fmt::Write as _;
use std::sync::{Condvar, Mutex, MutexGuard, Once, OnceLock, TryLockError};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

pub(in crate::Graphics::Commands::Queue) const QUEUE_IIDS: [Iid; 4] = [
    guid(
        0x0ec870a6,
        0x5d7e,
        0x4c22,
        [0x8c, 0xfc, 0x5b, 0xaa, 0xe0, 0x76, 0x16, 0xed],
    ),
    PAGEABLE_IIDS[0],
    PAGEABLE_IIDS[1],
    PAGEABLE_IIDS[2],
];

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub(crate) struct QueueDesc {
    pub(in crate::Graphics::Commands::Queue) kind: u32,
    pub(in crate::Graphics::Commands::Queue) priority: i32,
    pub(in crate::Graphics::Commands::Queue) flags: u32,
    pub(in crate::Graphics::Commands::Queue) nodes: u32,
}

#[repr(C)]
pub(in crate::Graphics::Commands::Queue) struct Queue {
    pub(in crate::Graphics::Commands::Queue) object: Object,
    pub(in crate::Graphics::Commands::Queue) kind: u32,
    pub(in crate::Graphics::Commands::Queue) desc: QueueDesc,
    pub(in crate::Graphics::Commands::Queue) held: Mutex<Vec<Held>>,
}

const _: () = assert!(std::mem::offset_of!(Queue, kind) == 0x10);

pub(in crate::Graphics::Commands::Queue) enum Held {
    Wait(usize, u64),
    Value(crate::Graphics::List::ValueWait),
    Run(Vec<crate::Graphics::List::Detached>, Vec<usize>, [u64; 2]),
    Signal(usize, u64),
}

pub(in crate::Graphics::Commands::Queue) static WAITING: Mutex<Vec<usize>> = Mutex::new(Vec::new());

pub(in crate::Graphics::Commands::Queue) static RELEASING: Mutex<()> = Mutex::new(());

#[derive(Clone, Copy)]
pub(crate) enum Releaser {
    Queue = 0,
    Present = 1,
    Fence = 2,
    Helper = 3,
    Watcher = 4,
}

pub(in crate::Graphics::Commands::Queue) static RELEASE_WAITED: [AtomicU64; 5] =
    [const { AtomicU64::new(0) }; 5];

// ------------------------------------------------------------------------
// Asynchronous submission worker ("SeriesEmu-submit"): executes plain
// submissions, trailing signals, and presents in strict FIFO order off the
// title thread so CPU recording overlaps with host submission.
// ------------------------------------------------------------------------

pub(in crate::Graphics::Commands::Queue) struct Sent<T>(
    pub(in crate::Graphics::Commands::Queue) T,
);

// SAFETY: detached command lists and raw guest addresses are processed strictly
// in submission order on the dedicated submit thread, matching GPU queue semantics.
unsafe impl<T> Send for Sent<T> {}

pub(in crate::Graphics::Commands::Queue) enum Job {
    Execute(
        Sent<(Vec<crate::Graphics::List::Detached>, Vec<usize>)>,
        usize,
        Sent<crate::Graphics::DlssFrameGen::Taken>,
    ),
    Signal(usize, usize, u64),
    Present(Vec<usize>),
}

pub(in crate::Graphics::Commands::Queue) struct Fifo {
    pub(in crate::Graphics::Commands::Queue) jobs: std::collections::VecDeque<Job>,
    pub(in crate::Graphics::Commands::Queue) running: bool,
    pub(in crate::Graphics::Commands::Queue) presents: u32,
    pub(in crate::Graphics::Commands::Queue) started: bool,
}

pub(in crate::Graphics::Commands::Queue) static FIFO: Mutex<Fifo> = Mutex::new(Fifo {
    jobs: std::collections::VecDeque::new(),
    running: false,
    presents: 0,
    started: false,
});

pub(in crate::Graphics::Commands::Queue) static FIFO_ADDED: Condvar = Condvar::new();

pub(in crate::Graphics::Commands::Queue) static FIFO_DONE: Condvar = Condvar::new();

#[cold]
#[inline(never)]
fn spawn_fifo_worker() -> std::io::Result<std::thread::JoinHandle<()>> {
    std::thread::Builder::new()
        .name("SeriesEmu-submit".into())
        .spawn(fifo_worker)
}

#[inline]
pub(in crate::Graphics::Commands::Queue) fn fifo_push(job: Job) {
    let mut f = lock(&FIFO);
    if !f.started {
        f.started = true;
        if let Err(error) = spawn_fifo_worker() {
            f.started = false;
            drop(f);
            tracing::warn!(%error, "queues: no submit thread; carried out in the call");
            fifo_run(job);
            return;
        }
    }
    // Only wake the worker when idle; an active worker drains `jobs` before sleeping.
    let wake = !f.running;
    f.jobs.push_back(job);
    drop(f);
    if wake {
        FIFO_ADDED.notify_one();
    }
}

/// Blocks until all queued async submissions complete (no-op on the submit thread).
#[inline]
pub(in crate::Graphics::Commands::Queue) fn fifo_drain() {
    if ON_WORKER.get() {
        return;
    }
    let mut f = lock(&FIFO);
    while !f.jobs.is_empty() || f.running {
        f = FIFO_DONE.wait(f).unwrap_or_else(|e| e.into_inner());
    }
}

/// OS thread ID of the active submit worker (used by profiling).
pub(crate) static SUBMIT_TID: AtomicU32 = AtomicU32::new(0);

#[inline]
fn pop_or_wait_job() -> Job {
    let mut f = lock(&FIFO);
    loop {
        if let Some(job) = f.jobs.pop_front() {
            f.running = true;
            return job;
        }
        f = FIFO_ADDED.wait(f).unwrap_or_else(|e| e.into_inner());
    }
}

pub(in crate::Graphics::Commands::Queue) fn fifo_worker() {
    ON_WORKER.set(true);
    // SAFETY: plain Win32 query for the calling thread's ID.
    SUBMIT_TID.store(
        unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() },
        Ordering::Relaxed,
    );

    let mut next_job = pop_or_wait_job();
    loop {
        let was_present = matches!(next_job, Job::Present(_));
        fifo_run(next_job);

        let mut f = lock(&FIFO);
        if was_present {
            f.presents = f.presents.saturating_sub(1);
        }
        if let Some(job) = f.jobs.pop_front() {
            // Keep `running = true` and roll directly into the next job under one lock.
            drop(f);
            if was_present {
                FIFO_DONE.notify_all();
            }
            next_job = job;
        } else {
            f.running = false;
            if f.jobs.capacity() > 128 {
                f.jobs.shrink_to(32);
            }
            drop(f);
            FIFO_DONE.notify_all();
            next_job = pop_or_wait_job();
        }
    }
}

pub(in crate::Graphics::Commands::Queue) fn fifo_run(job: Job) {
    match job {
        Job::Execute(Sent((taken, order)), to, Sent(fg)) => {
            if let Some(host) = crate::Graphics::Host::host() {
                host.execute_late(taken, order, to, [0; 2]);
            }
            crate::Graphics::DlssFrameGen::apply_submitted(fg);
        }
        Job::Signal(this, fence, value) => {
            let _ = signal_now(this as This, fence as This, value);
        }
        Job::Present(resources) => {
            let len = resources.len();
            if len <= 8 {
                let mut stack = [0usize as This; 8];
                for (dst, src) in stack.iter_mut().zip(resources) {
                    *dst = src as This;
                }
                let _ = present_now(&stack[..len]);
            } else {
                let resources: Vec<This> = resources.into_iter().map(|r| r as This).collect();
                let _ = present_now(&resources);
            }
        }
    }
}

#[inline]
pub(in crate::Graphics::Commands::Queue) fn releasing(by: Releaser) -> MutexGuard<'static, ()> {
    match RELEASING.try_lock() {
        Ok(guard) => guard,
        Err(TryLockError::Poisoned(e)) => e.into_inner(),
        Err(TryLockError::WouldBlock) => releasing_contended(by),
    }
}

#[cold]
#[inline(never)]
fn releasing_contended(by: Releaser) -> MutexGuard<'static, ()> {
    let waiting = Instant::now();
    let guard = lock(&RELEASING);
    let micros = waiting.elapsed().as_micros() as u64;
    if micros != 0 {
        RELEASE_WAITED[by as usize].fetch_add(micros, Ordering::Relaxed);
    }
    guard
}

pub(crate) fn release_waited() -> [u64; 5] {
    RELEASE_WAITED.each_ref().map(|w| {
        if w.load(Ordering::Relaxed) != 0 {
            w.swap(0, Ordering::Relaxed)
        } else {
            0
        }
    })
}

pub(in crate::Graphics::Commands::Queue) static STANDS_AT_VALUE: (Mutex<bool>, Condvar) =
    (Mutex::new(false), Condvar::new());

pub(in crate::Graphics::Commands::Queue) const VALUE_WATCH: Duration = Duration::from_micros(100);

#[cold]
#[inline(never)]
fn log_untriggered_value_met(times: u64) {
    tracing::debug!(
        times,
        "queues: a memory value a queue stood at was stored with no call behind it; the queues are looked at"
    );
}

pub(in crate::Graphics::Commands::Queue) fn watch_values() {
    crate::Graphics::Host::frame_thread();
    loop {
        {
            let mut stands = lock(&STANDS_AT_VALUE.0);
            while !*stands {
                let _noted = crate::Graphics::Stall::doing(crate::Graphics::Stall::Doing::Idle, 0);
                stands = STANDS_AT_VALUE
                    .1
                    .wait(stands)
                    .unwrap_or_else(|e| e.into_inner());
            }
        }
        std::thread::sleep(VALUE_WATCH);

        let met = WAITING.try_lock().is_ok_and(|waiting| {
            waiting.iter().any(|&q| {
                // SAFETY: `q` stays live while listed in `WAITING` (`release` unlinks under the same lock).
                let held = unsafe { &(*(q as *const Queue)).held };
                held.try_lock()
                    .is_ok_and(|held| matches!(held.first(), Some(Held::Value(wait)) if wait.met()))
            })
        });
        if met {
            static SEEN: AtomicU64 = AtomicU64::new(0);
            let seen = SEEN.fetch_add(1, Ordering::Relaxed) + 1;
            if seen <= 4 || seen.is_power_of_two() {
                log_untriggered_value_met(seen);
            }
            release_held(false, Releaser::Watcher);
        }
    }
}

#[cold]
#[inline(never)]
fn ensure_value_watcher() {
    static WATCHER: Once = Once::new();
    WATCHER.call_once(|| {
        if let Err(e) = std::thread::Builder::new()
            .name("SeriesEmu-value-wait".into())
            .spawn(watch_values)
        {
            tracing::warn!(error = %e, "queues: no thread to watch the memory values they wait for");
        }
    });
}

#[inline]
pub(in crate::Graphics::Commands::Queue) fn stands_at_value(stands: bool) {
    let mut now = lock(&STANDS_AT_VALUE.0);
    if *now == stands {
        return;
    }
    *now = stands;
    drop(now);
    if stands {
        ensure_value_watcher();
        STANDS_AT_VALUE.1.notify_one();
    }
}

#[inline(always)]
pub(in crate::Graphics::Commands::Queue) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Submission routing counters:
/// 0 async worker, 1 cut list, 2 empty immediate batch, 3 not late,
/// 4 off, 5 memory wait pending, 6 queue held, 7 queue waits.
pub(in crate::Graphics::Commands::Queue) static ASYNC_WHY: [AtomicU64; 8] =
    [const { AtomicU64::new(0) }; 8];

pub(crate) fn async_report(frames: f64) -> String {
    const NAMES: [&str; 8] = [
        "to our thread",
        "cut",
        "none at once",
        "not late",
        "off",
        "memory wait",
        "held",
        "queue waits",
    ];
    let mut out = String::with_capacity(160);
    for (i, name) in NAMES.iter().enumerate() {
        if i != 0 {
            out.push_str(", ");
        }
        let count = if ASYNC_WHY[i].load(Ordering::Relaxed) != 0 {
            ASYNC_WHY[i].swap(0, Ordering::Relaxed)
        } else {
            0
        };
        let _ = write!(out, "{name} {:.1}", count as f64 / frames);
    }
    out
}

#[cold]
#[inline(never)]
fn log_split_submission(
    kind: u32,
    lists_len: usize,
    run_at_once: usize,
    parts: &[(
        Vec<crate::Graphics::List::ValueWait>,
        Vec<crate::Graphics::List::Detached>,
        Vec<usize>,
    )],
) {
    static SEEN: AtomicU64 = AtomicU64::new(0);
    if SEEN.load(Ordering::Relaxed) < 8 && SEEN.fetch_add(1, Ordering::Relaxed) < 8 {
        tracing::debug!(
            kind,
            lists = lists_len,
            run_at_once,
            parts = parts.len(),
            waits = parts.iter().map(|p| p.0.len()).sum::<usize>(),
            "queues: a submission is given to its queue part by part (its lists wait for memory values)"
        );
    }
}

pub(in crate::Graphics::Commands::Queue) fn submit_cut(this: This, lists: &[This]) {
    let Some(host) = crate::Graphics::Host::host() else {
        return;
    };
    let q = queue(this);
    let late = crate::Graphics::Host::late();

    let (first, why) = if lists.is_empty() {
        (0, 2)
    } else if !lock(&q.held).is_empty() {
        (0, 1)
    } else if let Some(cut_at) = lists
        .iter()
        .position(|&l| crate::Graphics::List::cut_list(l))
    {
        crate::System::DebugMode::record_cut_list();
        (cut_at, 1)
    } else if !late {
        (lists.len(), 3)
    } else if !lock(&WAITING).is_empty() {
        (lists.len(), 5)
    } else if !lock(&q.held).is_empty() {
        (lists.len(), 6)
    } else {
        (lists.len(), 0)
    };

    ASYNC_WHY[why].fetch_add(1, Ordering::Relaxed);
    if why == 0 {
        let to = crate::Graphics::Queues::for_kind(q.kind);
        let taken = crate::Graphics::List::detach(lists);
        let fg = crate::Graphics::DlssFrameGen::take_submitted(lists);
        fifo_push(Job::Execute(Sent(taken), to, Sent(fg)));
        return;
    }

    fifo_drain();
    if first > 0 {
        if late {
            let to = crate::Graphics::Queues::for_kind(q.kind);
            if !crate::Graphics::Host::SendPrep::execute(host, &lists[..first], to) {
                let (taken, order) = crate::Graphics::List::detach(&lists[..first]);
                host.execute_late(taken, order, to, [0; 2]);
            }
        } else {
            let mut now = Vec::with_capacity(first);
            for &l in &lists[..first] {
                now.extend(crate::Graphics::List::host_lists_of(l));
            }
            host.execute(&now);
            crate::Graphics::List::tables_done(&lists[..first]);
        }
    }

    crate::Graphics::DlssFrameGen::submitted(lists);
    if first < lists.len() {
        let parts = crate::Graphics::List::detach_parts(&lists[first..]);
        log_split_submission(q.kind, lists.len(), first, &parts);
        {
            let mut held = lock(&q.held);
            let extra = parts.iter().map(|p| p.0.len() + 1).sum();
            held.reserve(extra);
            for (waits, taken, order) in parts {
                held.extend(waits.into_iter().map(Held::Value));
                held.push(Held::Run(taken, order, [0; 2]));
            }
        }
        let mut waiting = lock(&WAITING);
        let addr = this as usize;
        if !waiting.contains(&addr) {
            waiting.push(addr);
        }
    }

    release_held(false, Releaser::Queue);
}

#[inline]
pub(in crate::Graphics::Commands::Queue) fn hold(this: This, what: impl FnOnce() -> Held) -> bool {
    if this.is_null() {
        return false;
    }
    let mut held = lock(&queue(this).held);
    if held.is_empty() {
        return false;
    }
    held.push(what());
    true
}

#[inline]
pub(crate) fn release_held(all: bool, by: Releaser) {
    if lock(&WAITING).is_empty() {
        return;
    }
    let _zones = crate::Graphics::SubmitZones::enter(crate::Graphics::SubmitZones::Place::Release);
    if release_held_fast() {
        release_held_flagged(all, by);
        return;
    }
    let _one = releasing(by);
    drain_held(all);
}

#[inline(always)]
pub(in crate::Graphics::Commands::Queue) fn release_held_fast() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(init_release_held_fast)
}

#[cold]
#[inline(never)]
fn init_release_held_fast() -> bool {
    let on = !Err::<String, std::env::VarError>(std::env::VarError::NotPresent).is_ok_and(|v| {
        matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "0" | "off" | "false" | "no"
        )
    });
    tracing::info!(
        on,
        "perf switch: release held (release passes that do not wait for another)"
    );
    on
}

/// Flag raised by speculative release passes that find [`RELEASING`] contended.
///
/// Protocol: the flag is stored with `SeqCst` before the failed `try_lock`, and
/// every lock holder clears it before running a pass and reloads it with `SeqCst`
/// after releasing [`RELEASING`], ensuring no wakeup is lost.
pub(in crate::Graphics::Commands::Queue) static RECHECK: AtomicBool = AtomicBool::new(false);

pub(in crate::Graphics::Commands::Queue) fn release_held_flagged(all: bool, by: Releaser) {
    let speculative =
        !all && matches!(by, Releaser::Queue | Releaser::Helper | Releaser::Watcher);
    let mut one = if speculative {
        RECHECK.store(true, Ordering::SeqCst);
        match RELEASING.try_lock() {
            Ok(g) => g,
            Err(TryLockError::Poisoned(e)) => e.into_inner(),
            Err(TryLockError::WouldBlock) => return,
        }
    } else {
        releasing(by)
    };
    let mut all = all;
    loop {
        RECHECK.store(false, Ordering::SeqCst);
        drain_held(all);
        drop(one);
        if !RECHECK.load(Ordering::SeqCst) {
            break;
        }
        all = false;
        one = match RELEASING.try_lock() {
            Ok(g) => g,
            Err(TryLockError::Poisoned(e)) => e.into_inner(),
            Err(TryLockError::WouldBlock) => break,
        };
    }
}