use super::*;

pub(in crate::Graphics::Pipelines::Pipeline::Make) static RELEASED: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Pipelines::Pipeline::Make) static DONE: (Mutex<()>, Condvar) = (Mutex::new(()), Condvar::new());

pub(in crate::Graphics::Pipelines::Pipeline::Make) static DONE_WAITERS: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Pipelines::Pipeline::Make) struct DoneWaiterGuard;

impl DoneWaiterGuard {
    pub(in crate::Graphics::Pipelines::Pipeline::Make) fn enter() -> Self {
        DONE_WAITERS.fetch_add(1, Ordering::SeqCst);
        Self
    }
}

impl Drop for DoneWaiterGuard {
    fn drop(&mut self) {
        DONE_WAITERS.fetch_sub(1, Ordering::Release);
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn notify_done() {
    fence(Ordering::SeqCst);
    if DONE_WAITERS.load(Ordering::Acquire) > 0 {
        let (lock, done) = &DONE;
        let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
        done.notify_all();
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) const WAIT_BUDGET: Duration = Duration::from_millis(500);

pub(in crate::Graphics::Pipelines::Pipeline::Make) static WAITING: AtomicU64 = AtomicU64::new(0);

pub(crate) fn waiting() -> u64 {
    WAITING.load(Ordering::Relaxed)
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn budget_for_ready(p: &Pending, configured: Option<Duration>) -> Option<Duration> {
    if p.lasting() || p.dropped_once.load(Ordering::Relaxed) {
        return None;
    }
    configured
}

pub(crate) fn ready(p: &Arc<Pending>) -> Option<&HostPipeline> {
    if let Some(made) = p.made.get() {
        return made.as_ref();
    }
    let frame = crate::Graphics::Frame::current();
    if p.asked.load(Ordering::Relaxed) == u64::MAX
        && p.asked
            .compare_exchange(u64::MAX, frame, Ordering::Release, Ordering::Relaxed)
            .is_ok()
    {
        if let Some(base) = &p.base {
            super::super::Created::note_quad(&base.key);
        } else if !p.computes() && !p.early {
            note_early(&p.key);
        }
    }
    if p.made.get().is_none() {
        let debug_wait_start = crate::System::DebugMode::is_enabled().then(std::time::Instant::now);
        start(p, REQUESTED);
        if p.dropped_while_compiled() {
            return p.made.get()?.as_ref();
        }
        if p.can_compile_drop() && !super::super::Blobs::warm_map_hit(&p.key) {
            wait_compile_drop(p, frame);
        } else if !p.lasting() && p.base.is_some() && pipeline_wait_budget().is_some() {
        } else {
            let must_wait = p.dropped_once.load(Ordering::Relaxed);
            if let Some(budget) = budget_for_ready(p, pipeline_wait_budget()) {
                wait_budgeted(p, frame, budget);
                if p.made.get().is_none() && !p.dropped_while_compiled() {
                    p.dropped_once.store(true, Ordering::Relaxed);
                    bump(p);
                }
            } else if must_wait || waits_for_all() {
                wait_for(p, frame);
            } else {
                wait(p, frame);
                if p.made.get().is_none() && p.lasting() && p.asked.load(Ordering::Relaxed) == frame
                {
                    wait_lasting(p, frame);
                }
            }
        }
        if let Some(t0) = debug_wait_start {
            let wait_us = t0.elapsed().as_micros() as u64;
            let dropped = p.made.get().is_none();
            crate::System::DebugMode::record_pso_wait(&p.key, wait_us, dropped);
        }
    }
    p.made.get()?.as_ref()
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn pipeline_wait_once() -> bool {
    static ONCE: OnceLock<bool> = OnceLock::new();
    *ONCE.get_or_init(|| {
        let raw = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            
            .ok();
        let on = !matches!(raw.as_deref().map(str::trim), Some("0"));
        tracing::info!(
            on,
            "pipelines: budgeted waits wait at most one frame per pipeline"
        );
        on
    })
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) const DEFAULT_PIPELINE_WAIT_MS: u64 = 3;

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn parse_wait_budget(raw: Option<&str>) -> Option<Duration> {
    match raw {
        Some(s) => {
            let ms = s.trim().parse::<u64>().ok()?;
            (ms > 0).then(|| Duration::from_millis(ms))
        }
        None => Some(Duration::from_millis(DEFAULT_PIPELINE_WAIT_MS)),
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn pipeline_wait_budget() -> Option<Duration> {
    static BUDGET: OnceLock<Option<Duration>> = OnceLock::new();
    *BUDGET.get_or_init(|| {
        let raw = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            
            .ok();
        let budget = parse_wait_budget(raw.as_deref());
        if let Some(d) = budget {
            tracing::info!(
                budget_ms = d.as_millis() as u64,
                "pipelines: graphics pipelines use opt-in per-frame wait budget"
            );
        }
        budget
    })
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn two_tier() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let raw = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            
            .ok();
        let on = !matches!(raw.as_deref().map(str::trim), Some("0"));
        tracing::info!(
            on,
            "pipelines: two-tier compilation mode"
        );
        on
    })
}

#[allow(dead_code)]
pub(crate) fn fast_start() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            
            .ok()
            .is_some_and(|v| v.trim() == "1");
        if on {
            tracing::info!("pipelines: fast start=1 active");
        }
        on
    })
}

pub(crate) fn host_memory_status() -> Option<(u64, u64, u64)> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut ms = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        dwMemoryLoad: 0,
        ullTotalPhys: 0,
        ullAvailPhys: 0,
        ullTotalPageFile: 0,
        ullAvailPageFile: 0,
        ullTotalVirtual: 0,
        ullAvailVirtual: 0,
        ullAvailExtendedVirtual: 0,
    };
    // SAFETY: properly sized `MEMORYSTATUSEX`.
    if unsafe { GlobalMemoryStatusEx(&mut ms) } != 0 {
        Some((ms.ullTotalPhys, ms.ullAvailPhys, ms.ullAvailPageFile))
    } else {
        None
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn is_low_ram_host() -> bool {
    static LOW: OnceLock<bool> = OnceLock::new();
    *LOW.get_or_init(|| {
        host_memory_status().is_some_and(|(total, _, _)| total > 0 && total < (20 << 30))
    })
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn compile_memory_pacing() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let env = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            
            .ok();
        let on = match env.as_deref().map(str::trim) {
            Some("1") => true,
            Some("0") => false,
            _ => is_low_ram_host(),
        };
        if on {
            tracing::info!(
                low_ram = is_low_ram_host(),
                "pipelines: compile-memory concurrency pacing active"
            );
        }
        on
    })
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn pace_worker_compile() {
    if !compile_memory_pacing() {
        return;
    }
    const MIN_AVAIL_PHYS: u64 = 1 << 30;
    const MIN_AVAIL_COMMIT: u64 = 1536 << 20;
    const MAX_WAIT: Duration = Duration::from_secs(2);
    let started = Instant::now();
    while BUSY.load(Ordering::Relaxed) >= 1 && started.elapsed() < MAX_WAIT {
        let Some((_, avail_phys, avail_commit)) = host_memory_status() else {
            break;
        };
        if avail_phys >= MIN_AVAIL_PHYS && avail_commit >= MIN_AVAIL_COMMIT {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn waits_for_all() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = HEARTBEAT.load(Ordering::Relaxed) != 0;
        tracing::info!(
            on,
            "pipelines: draws and dispatches wait for every pipeline being made, however long (where app \
             watchdog is fed)"
        );
        on
    })
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) static HEARTBEAT: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn feed_watchdog_at(at: usize) {
    HEARTBEAT.store(at, Ordering::Relaxed);
    feeder();
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn feeds_always() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        None::<std::ffi::OsString>.is_some()
            && None::<std::ffi::OsString>.is_some()
    })
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) static IN_WAIT: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Pipelines::Pipeline::Make) struct Episode {
    pub(in crate::Graphics::Pipelines::Pipeline::Make) began: Instant,
    pub(in crate::Graphics::Pipelines::Pipeline::Make) frame: u64,

    pub(in crate::Graphics::Pipelines::Pipeline::Make) made: u64,
    pub(in crate::Graphics::Pipelines::Pipeline::Make) here: u64,
    pub(in crate::Graphics::Pipelines::Pipeline::Make) waits: u64,
    pub(in crate::Graphics::Pipelines::Pipeline::Make) longest: Duration,

    pub(in crate::Graphics::Pipelines::Pipeline::Make) ended: Option<Instant>,

    pub(in crate::Graphics::Pipelines::Pipeline::Make) told: Option<Instant>,
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) static EPISODE: Mutex<Option<Episode>> = Mutex::new(None);

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn made_so_far() -> u64 {
    super::super::Blobs::MADE.load(Ordering::Relaxed) + super::super::Blobs::LOADED.load(Ordering::Relaxed)
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) static SHORT: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn notify_urgent() {
    let _queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    if URGENT_WORKERS.load(Ordering::Relaxed) > 0 {
        URGENT_AVAILABLE.notify_all();
    } else {
        AVAILABLE.notify_all();
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn wait_for(p: &Arc<Pending>, frame: u64) {
    let _zone = crate::Profiling::zone!("pipeline: wait until made");
    feeder();
    if IN_WAIT.fetch_add(1, Ordering::Relaxed) == 0 {
        let mut episode = EPISODE.lock().unwrap_or_else(|e| e.into_inner());
        match episode.as_mut() {
            Some(e) => e.ended = None,
            None => {
                *episode = Some(Episode {
                    began: Instant::now(),
                    frame,
                    made: made_so_far(),
                    here: MADE_HERE.load(Ordering::Relaxed),
                    waits: 0,
                    longest: Duration::ZERO,
                    ended: None,
                    told: None,
                })
            }
        }
    }
    let started = Instant::now();

    notify_urgent();
    let allow_here = !p.can_compile_drop() || super::super::Blobs::warm_map_hit(&p.key);
    if allow_here && claim(p) {
        let _noted = crate::Graphics::Stall::doing(crate::Graphics::Stall::Doing::PipelineMake, frame);
        make_here(p);
    } else {
        if INTEL_SERIALIZED.load(Ordering::Acquire) {
            bump(p);
        }
        let _noted = crate::Graphics::Stall::doing(crate::Graphics::Stall::Doing::PipelineWait, frame);
        let _waiter = DoneWaiterGuard::enter();
        let (lock, done) = &DONE;
        let mut held = lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut said = Duration::from_secs(60);
        while p.made.get().is_none() && !p.dropped_while_compiled() {
            held = done
                .wait_timeout(held, Duration::from_secs(1))
                .unwrap_or_else(|e| e.into_inner())
                .0;
            if started.elapsed() >= said {
                said *= 2;
                tracing::warn!(
                    s = started.elapsed().as_secs(),
                    being_made = waiting(),
                    shaders = ?p.shaders,
                    "pipeline: a draw or dispatch is still waiting for it"
                );
            }
        }
    }
    let waited = started.elapsed();
    let mut episode = EPISODE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(e) = episode.as_mut() {
        e.waits += 1;
        e.longest = e.longest.max(waited);
        if IN_WAIT.fetch_sub(1, Ordering::Relaxed) == 1 {
            e.ended = Some(Instant::now());
        }
    } else {
        IN_WAIT.fetch_sub(1, Ordering::Relaxed);
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn end_episode() {
    let mut episode = EPISODE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(e) = episode.as_ref() else { return };
    let Some(ended) = e.ended else { return };
    if IN_WAIT.load(Ordering::Relaxed) != 0 || ended.elapsed() < Duration::from_secs(1) {
        return;
    }
    let took = ended.duration_since(e.began);
    if took >= Duration::from_secs(1) {
        tracing::warn!(
            frames_begun_meanwhile = crate::Graphics::Frame::current().saturating_sub(e.frame),
            first_frame = e.frame,
            s = format_args!("{:.1}", took.as_secs_f64()),
            pipelines_made_meanwhile = made_so_far().saturating_sub(e.made),
            made_by_title_threads = MADE_HERE.load(Ordering::Relaxed).saturating_sub(e.here),
            waits = e.waits,
            longest_s = format_args!("{:.1}", e.longest.as_secs_f64()),
            still_being_made = waiting(),
            "pipelines: title threads waited for pipelines being made"
        );
    } else if took >= Duration::from_millis(250) {
        tracing::info!(
            frames_begun_meanwhile = crate::Graphics::Frame::current().saturating_sub(e.frame),
            first_frame = e.frame,
            s = format_args!("{:.2}", took.as_secs_f64()),
            pipelines_made_meanwhile = made_so_far().saturating_sub(e.made),
            made_by_title_threads = MADE_HERE.load(Ordering::Relaxed).saturating_sub(e.here),
            waits = e.waits,
            longest_s = format_args!("{:.2}", e.longest.as_secs_f64()),
            still_being_made = waiting(),
            "pipelines: title threads waited for pipelines being made"
        );
        SHORT[0].fetch_add(1, Ordering::Relaxed);
        SHORT[1].fetch_add(took.as_millis() as u64, Ordering::Relaxed);
    } else {
        SHORT[0].fetch_add(1, Ordering::Relaxed);
        SHORT[1].fetch_add(took.as_millis() as u64, Ordering::Relaxed);
    }
    *episode = None;
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn tell_episode() {
    const EVERY: Duration = Duration::from_secs(30);
    let mut episode = EPISODE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(e) = episode.as_mut() else { return };
    if e.told.unwrap_or(e.began).elapsed() < EVERY {
        return;
    }
    e.told = Some(Instant::now());
    let workers = WORKERS.load(Ordering::Relaxed);
    let busy = BUSY.load(Ordering::Relaxed);
    tracing::debug!(
        s = e.began.elapsed().as_secs(),
        first_frame = e.frame,
        frames_begun_meanwhile = crate::Graphics::Frame::current().saturating_sub(e.frame),
        pipelines_made_meanwhile = made_so_far().saturating_sub(e.made),
        made_by_title_threads = MADE_HERE.load(Ordering::Relaxed).saturating_sub(e.here),
        waits_ended = e.waits,
        title_threads_waiting = IN_WAIT.load(Ordering::Relaxed),
        title_threads_making = HERE_NOW.load(Ordering::Relaxed),
        workers_making = busy,
        workers_idle = workers.saturating_sub(busy),
        being_made = waiting(),
        "pipelines: title threads are waiting for pipelines being made (every 30 s while it lasts)"
    );
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn feeder() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let spawned = std::thread::Builder::new().name("SeriesEmu-watchdog-feed".into()).spawn(|| {
            crate::System::Threads::hint_background();
            let mut fed = false;
            loop {
                std::thread::sleep(Duration::from_millis(500));
                let at = HEARTBEAT.load(Ordering::Relaxed);
                if at != 0
                    && (WAITING.load(Ordering::Relaxed) != 0
                        || IN_WAIT.load(Ordering::Relaxed) != 0
                        || HOLD.load(Ordering::Relaxed)
                        || AT_PHASES.load(Ordering::Relaxed)
                        || feeds_always())
                {
                    // SAFETY: the heartbeat of this build of the title

                    unsafe { (*(at as *const AtomicU64)).fetch_add(1, Ordering::Relaxed) };
                    FEEDS.fetch_add(1, Ordering::Relaxed);
                    if !fed {
                        fed = true;
                        if feeds_always() {
                            tracing::info!("title's watchdog: fed for the whole run (GPU-based validation is on)");
                        } else {
                            tracing::info!("title's watchdog: fed while pipelines are being made");
                        }
                    }
                }
                end_episode();
                tell_episode();
            }
        });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "title's watchdog: no thread to feed it");
        }
    });
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) static FEEDS: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Pipelines::Pipeline::Make) const LASTING_BANK: Duration = Duration::from_secs(8);

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn bump(p: &Arc<Pending>) {
    let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    if p.queue_state.load(Ordering::Relaxed) == REQUESTED {
        queue.requested.push_front(p.clone());
        if URGENT_WORKERS.load(Ordering::Relaxed) > 0 {
            URGENT_AVAILABLE.notify_one();
        } else {
            AVAILABLE.notify_one();
        }
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn claim(p: &Pending) -> bool {
    if INTEL_SERIALIZED.load(Ordering::Acquire) && WORKERS.load(Ordering::Relaxed) > 0 {
        return false;
    }
    let _queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let state = p.queue_state.load(Ordering::Relaxed);
    if state != QUEUED && state != REQUESTED {
        return false;
    }
    p.queue_state.store(MAKING, Ordering::Relaxed);
    true
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn make_here(p: &Pending) {
    HERE_NOW.fetch_add(1, Ordering::Relaxed);
    p.make();
    HERE_NOW.fetch_sub(1, Ordering::Relaxed);
    MADE_HERE.fetch_add(1, Ordering::Relaxed);
    finished();
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) static MADE_HERE: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Pipelines::Pipeline::Make) static HERE_NOW: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Pipelines::Pipeline::Make) static BUSY: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Pipelines::Pipeline::Make) static URGENT_BUSY: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Pipelines::Pipeline::Make) static WORKERS: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Pipelines::Pipeline::Make) const LASTING_FRAME: Duration = Duration::from_secs(4);
