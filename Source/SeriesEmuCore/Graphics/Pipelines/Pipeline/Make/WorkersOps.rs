use super::*;

pub(in crate::Graphics::Pipelines::Pipeline::Make) const MAKING: u8 = 3;

const DEQUE_SHRINK_TRIGGER: usize = 256;
const DEQUE_SHRINK_TARGET: usize = 64;

#[inline]
fn reclaim_if_oversized(deque: &mut VecDeque<Arc<Pending>>) {
    if deque.is_empty() && deque.capacity() > DEQUE_SHRINK_TRIGGER {
        deque.shrink_to(DEQUE_SHRINK_TARGET);
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) struct Queue {
    pub(in crate::Graphics::Pipelines::Pipeline::Make) queued: VecDeque<Arc<Pending>>,
    pub(in crate::Graphics::Pipelines::Pipeline::Make) compute_queued: VecDeque<Arc<Pending>>,
    pub(in crate::Graphics::Pipelines::Pipeline::Make) requested: VecDeque<Arc<Pending>>,
}

impl Queue {
    pub(in crate::Graphics::Pipelines::Pipeline::Make) const fn new() -> Self {
        Self {
            queued: VecDeque::new(),
            compute_queued: VecDeque::new(),
            requested: VecDeque::new(),
        }
    }

    #[inline]
    pub(in crate::Graphics::Pipelines::Pipeline::Make) fn push(
        &mut self,
        p: &Arc<Pending>,
        priority: u8,
    ) -> Option<bool> {
        let prev = p.queue_state.load(Ordering::Relaxed);
        if prev >= priority {
            return None;
        }
        p.queue_state.store(priority, Ordering::Release);
        let item = Arc::clone(p);
        if priority == REQUESTED {
            self.requested.push_back(item);
        } else if p.computes() {
            self.compute_queued.push_back(item);
        } else {
            self.queued.push_back(item);
        }
        Some(prev == NOT_QUEUED)
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Make) fn pop_requested(
        &mut self,
    ) -> Option<Arc<Pending>> {
        while let Some(p) = self.requested.pop_front() {
            if p.queue_state.load(Ordering::Relaxed) == REQUESTED {
                p.queue_state.store(MAKING, Ordering::Release);
                reclaim_if_oversized(&mut self.requested);
                return Some(p);
            }
        }
        reclaim_if_oversized(&mut self.requested);
        None
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Make) fn pop_queued(
        &mut self,
    ) -> Option<Arc<Pending>> {
        while let Some(p) = self.compute_queued.pop_front() {
            if p.queue_state.load(Ordering::Relaxed) == QUEUED {
                p.queue_state.store(MAKING, Ordering::Release);
                reclaim_if_oversized(&mut self.compute_queued);
                return Some(p);
            }
        }
        reclaim_if_oversized(&mut self.compute_queued);

        while let Some(p) = self.queued.pop_front() {
            if p.queue_state.load(Ordering::Relaxed) == QUEUED {
                p.queue_state.store(MAKING, Ordering::Release);
                reclaim_if_oversized(&mut self.queued);
                return Some(p);
            }
        }
        reclaim_if_oversized(&mut self.queued);
        None
    }

    #[inline]
    pub(in crate::Graphics::Pipelines::Pipeline::Make) fn pop(
        &mut self,
    ) -> Option<(Arc<Pending>, bool)> {
        if let Some(p) = self.pop_requested() {
            return Some((p, true));
        }
        self.pop_queued().map(|p| (p, false))
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) static QUEUE: Mutex<Queue> =
    Mutex::new(Queue::new());

pub(in crate::Graphics::Pipelines::Pipeline::Make) static AVAILABLE: Condvar = Condvar::new();

pub(in crate::Graphics::Pipelines::Pipeline::Make) static URGENT_AVAILABLE: Condvar =
    Condvar::new();

pub(in crate::Graphics::Pipelines::Pipeline::Make) static URGENT_WORKERS: AtomicU64 =
    AtomicU64::new(0);

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn start(p: &Arc<Pending>, priority: u8) {
    if priority != REQUESTED {
        if p.queue_state.load(Ordering::Acquire) >= priority {
            return;
        }
    } else if p.asked_queued.load(Ordering::Acquire)
        && p.queue_state.load(Ordering::Acquire) >= REQUESTED
    {
        return;
    }

    if !workers() {
        if p.queue_state
            .compare_exchange(NOT_QUEUED, MAKING, Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
        {
            p.make();
        }
        return;
    }

    let (enqueued, new_waiting) = {
        let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        let pushed = queue.push(p, priority);
        if priority == REQUESTED
            && p.asked.load(Ordering::Relaxed) != u64::MAX
            && !p.asked_queued.load(Ordering::Relaxed)
        {
            p.asked_queued.store(true, Ordering::Release);
        }
        // Increment `WAITING` before releasing `QUEUE` so a woken worker cannot
        // pop and finish before the counter reflects the new entry.
        let waiting = if pushed == Some(true) {
            Some(WAITING.fetch_add(1, Ordering::Relaxed) + 1)
        } else {
            None
        };
        (pushed.is_some(), waiting)
    };

    if let Some(waiting) = new_waiting
        && waiting > PEAK.load(Ordering::Relaxed)
    {
        PEAK.fetch_max(waiting, Ordering::Relaxed);
    }

    // Signal workers after dropping `QUEUE` to avoid waking threads into a held mutex.
    if enqueued {
        let has_urgent = URGENT_WORKERS.load(Ordering::Relaxed) > 0;
        if priority == REQUESTED && has_urgent {
            URGENT_AVAILABLE.notify_one();
        } else {
            AVAILABLE.notify_one();
            if has_urgent && (HOLD.load(Ordering::Relaxed) || AT_PHASES.load(Ordering::Relaxed)) {
                URGENT_AVAILABLE.notify_one();
            }
        }
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn next_urgent() -> (Arc<Pending>, bool) {
    let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        if let Some(p) = queue.pop_requested() {
            return (p, true);
        }
        if (HOLD.load(Ordering::Relaxed) || AT_PHASES.load(Ordering::Relaxed))
            && let Some(p) = queue.pop_queued()
        {
            return (p, false);
        }
        queue = URGENT_AVAILABLE
            .wait(queue)
            .unwrap_or_else(|e| e.into_inner());
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn next() -> (Arc<Pending>, bool) {
    let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        let urgent_handles_requested = URGENT_WORKERS.load(Ordering::Relaxed) > 0
            && !HOLD.load(Ordering::Relaxed)
            && !AT_PHASES.load(Ordering::Relaxed);
        let popped = if urgent_handles_requested {
            queue.pop_queued().map(|p| (p, false))
        } else {
            queue.pop()
        };
        if let Some(item) = popped {
            return item;
        }
        queue = AVAILABLE.wait(queue).unwrap_or_else(|e| e.into_inner());
    }
}

#[inline]
pub(in crate::Graphics::Pipelines::Pipeline::Make) fn ram_worker_cap(
    total_phys: Option<u64>,
) -> usize {
    const GIB_16_5: u64 = (16 << 30) + (512 << 20);
    const GIB_24_5: u64 = (24 << 30) + (512 << 20);
    const GIB_32_5: u64 = (32 << 30) + (512 << 20);
    const GIB_64_5: u64 = (64 << 30) + (512 << 20);
    match total_phys {
        Some(total) if total > 0 && total <= GIB_16_5 => 4,
        Some(total) if total > 0 && total <= GIB_24_5 => 4,
        Some(total) if total > 0 && total <= GIB_32_5 => 12,
        Some(total) if total > 0 && total <= GIB_64_5 => 16,
        Some(total) if total > GIB_64_5 => 24,
        _ => 8,
    }
}

/// Returns any configured worker-count override, or `None` to size automatically.
pub(in crate::Graphics::Pipelines::Pipeline::Make) fn worker_env_val() -> Option<String> {
    None
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn worker_count_forced() -> bool {
    Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
        .ok()
        .is_some_and(|v| v.trim() == "1")
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn intel_parallel_pso_override() -> bool {
    worker_count_forced()
        || Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            .ok()
            .is_some_and(|v| {
                let s = v.trim();
                s == "1" || s.eq_ignore_ascii_case("true") || s.eq_ignore_ascii_case("on")
            })
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) static INTEL_SERIALIZED: AtomicBool =
    AtomicBool::new(false);

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn resolve_worker_pool(
    bg_workers: usize,
    low_ram: bool,
    is_intel: bool,
    allow_intel_parallel: bool,
) -> (usize, usize, bool) {
    if is_intel && !allow_intel_parallel {
        return (1, 0, true);
    }
    let bg = bg_workers.max(1);
    let urgent = if bg <= 1 {
        0
    } else if low_ram {
        2
    } else {
        4
    };
    (bg, urgent, false)
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn parse_worker_env(
    default_workers: usize,
    logical: usize,
    env_val: Option<&str>,
) -> usize {
    let Some(raw) = env_val.map(str::trim) else {
        return default_workers;
    };
    if raw.eq_ignore_ascii_case("low") {
        (logical / 4).max(1)
    } else if raw.eq_ignore_ascii_case("medium") || raw.eq_ignore_ascii_case("med") {
        (logical / 2).max(2)
    } else if raw.eq_ignore_ascii_case("high") {
        (logical * 3 / 4).clamp(2, 24)
    } else if raw.eq_ignore_ascii_case("max") || raw.eq_ignore_ascii_case("full") {
        logical.clamp(2, 32)
    } else {
        raw.parse::<usize>()
            .ok()
            .map_or(default_workers, |v| v.clamp(1, 32))
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn resolve_worker_count_for(
    logical: usize,
    env_val: Option<&str>,
    total_phys: Option<u64>,
    force: bool,
) -> (usize, Option<usize>) {
    let low_ram = total_phys.is_some_and(|total| total > 0 && total < (20 << 30));
    let default_workers = if low_ram {
        (logical / 2).clamp(2, 8)
    } else {
        (logical * 3 / 4).clamp(2, 24)
    };
    let raw = parse_worker_env(default_workers, logical, env_val);
    if force {
        return (raw, None);
    }
    let ram_cap = ram_worker_cap(total_phys);
    let capped = raw.min(ram_cap).max(1);
    let clamped_from = (capped < raw).then_some(raw);
    (capped, clamped_from)
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn worker_count() -> usize {
    static COUNT: OnceLock<usize> = OnceLock::new();
    *COUNT.get_or_init(|| {
        let logical = std::thread::available_parallelism().map_or(4, |n| n.get());
        let total_phys = host_memory_status().map(|(total, _, _)| total);
        let env_val = worker_env_val();
        let force = worker_count_forced();
        let ram_cap = ram_worker_cap(total_phys);
        let (mut workers, clamped_from) =
            resolve_worker_count_for(logical, env_val.as_deref(), total_phys, force);
        if crate::Graphics::Device::is_intel_adapter() && !intel_parallel_pso_override() {
            tracing::info!(
                requested_workers = workers,
                workers = 1,
                urgent_workers = 0,
                "host pipeline workers: Intel adapter detected; serializing PSO compilation to 1 worker / 0 urgent workers to avoid igc-default64.dll concurrent compile crashes"
            );
            workers = 1;
        } else if env_val.is_some()
            && let Some(requested) = clamped_from
        {
            tracing::info!(
                requested,
                workers,
                ram_cap,
                "host pipeline workers: capped by physical RAM"
            );
        }
        tracing::info!(
            workers,
            ram_cap,
            low_ram = is_low_ram_host(),
            "host pipeline workers: started"
        );
        amd_compile_cap(workers)
    })
}

/// AMD's shader compiler (amdxc64) has crashed with many pipelines made at once: at most
/// this many at a time on an AMD card.
const AMD_MOST_WORKERS: usize = 4;
const AMD_LOW_RAM_WORKERS: usize = 2;
const AMD_LOW_AVAIL_PHYS: u64 = 6 << 30;

fn amd_compile_cap(workers: usize) -> usize {
    if crate::Graphics::Device::adapter_vendor_id() == 0x1002 {
        let low_avail = host_memory_status()
            .is_some_and(|(_, avail_phys, _)| avail_phys > 0 && avail_phys < AMD_LOW_AVAIL_PHYS);
        let cap = if is_low_ram_host() || low_avail {
            AMD_LOW_RAM_WORKERS
        } else {
            AMD_MOST_WORKERS
        };
        if workers > cap {
            tracing::info!(
                requested_workers = workers,
                workers = cap,
                "host pipeline workers: AMD card, capped"
            );
            return cap;
        }
    }
    workers
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn preload_worker_count() -> usize {
    let logical = std::thread::available_parallelism().map_or(4, |n| n.get());
    let total_phys = host_memory_status().map(|(total, _, _)| total);
    let low_ram = is_low_ram_host();
    let ram_cap = ram_worker_cap(total_phys);
    let default_workers = if low_ram
    {
        (logical / 2).clamp(2, ram_cap.max(2))
    }
    else if total_phys.is_some_and(|total| total >= (22 << 30))
    {
        /*24 GB Windows laptops report ~23.2-23.7 GiB ullTotalPhys; use all logical cores for offline prewarm.*/
        logical.clamp(2, 32)
    }
    else
    {
        (logical * 3 / 4).clamp(2, 24)
    };
    let env_val = worker_env_val();
    let mut workers = parse_worker_env(default_workers, logical, env_val.as_deref());
    if low_ram && !worker_count_forced() {
        workers = workers.min(ram_cap).max(1);
    }
    if crate::Graphics::Device::is_intel_adapter() && !intel_parallel_pso_override() {
        tracing::info!(
            requested_workers = workers,
            workers = 1,
            "offline preload workers: Intel adapter detected; serializing PSO compilation to 1 worker to avoid igc-default64.dll concurrent compile crashes"
        );
        workers = 1;
    }
    tracing::info!(
        workers,
        ram_cap,
        low_ram,
        "offline preload workers: configured"
    );
    amd_compile_cap(workers)
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn explicit_worker_priority() -> Option<i32> {
    Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
        .ok()
        .and_then(|s| s.trim().parse::<i32>().ok())
        .map(|p| p.clamp(-2, 2))
}

#[inline]
pub(in crate::Graphics::Pipelines::Pipeline::Make) fn desired_bg_priority(
    explicit: Option<i32>,
    urgent_item: bool,
) -> i32 {
    if let Some(p) = explicit {
        return p;
    }
    if urgent_item || HOLD.load(Ordering::Relaxed) || AT_PHASES.load(Ordering::Relaxed) {
        0
    } else {
        -2
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn set_current_thread_priority(priority: i32) {
    use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY};
    // SAFETY: applies priority to the calling thread's pseudo-handle.
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY(priority));
    }
}

#[inline]
fn duration_to_ns(d: Duration) -> u64 {
    u64::try_from(d.as_nanos()).unwrap_or(u64::MAX)
}

#[inline(always)]
pub(in crate::Graphics::Pipelines::Pipeline::Make) fn workers() -> bool {
    static RUNNING: OnceLock<bool> = OnceLock::new();
    *RUNNING.get_or_init(init_workers)
}

#[cold]
#[inline(never)]
fn init_workers() -> bool {
    let mut running = false;
    let requested_bg = worker_count();
    let explicit = explicit_worker_priority();
    let is_intel = crate::Graphics::Device::is_intel_adapter();
    let allow_intel_parallel = intel_parallel_pso_override();
    let (bg_count, urgent_count, intel_serialized) = resolve_worker_pool(
        requested_bg,
        is_low_ram_host(),
        is_intel,
        allow_intel_parallel,
    );
    if intel_serialized {
        INTEL_SERIALIZED.store(true, Ordering::Release);
    }

    let urgent_prio = explicit.map_or(0, |p| p.max(0));
    for i in 0..urgent_count {
        let spawned = std::thread::Builder::new()
            .name(format!("SeriesEmu-pipelines-urgent-{i}"))
            .stack_size(8 << 20)
            .spawn(move || {
                if urgent_prio != 0 {
                    set_current_thread_priority(urgent_prio);
                }
                loop {
                    let asked = Instant::now();
                    let (p, is_requested) = next_urgent();
                    if !is_requested && !super::super::Blobs::warm_map_hit(&p.key) {
                        pace_worker_compile();
                    }
                    let began = Instant::now();
                    URGENT_BUSY.fetch_add(1, Ordering::Relaxed);
                    BUSY.fetch_add(1, Ordering::Relaxed);
                    make_guarded(&p);
                    BUSY.fetch_sub(1, Ordering::Relaxed);
                    URGENT_BUSY.fetch_sub(1, Ordering::Relaxed);
                    WORKER_NS[0].fetch_add(
                        duration_to_ns(began.saturating_duration_since(asked)),
                        Ordering::Relaxed,
                    );
                    WORKER_NS[1].fetch_add(duration_to_ns(began.elapsed()), Ordering::Relaxed);
                    finished();
                }
            });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "host pipeline urgent workers: one not started");
        } else {
            URGENT_WORKERS.fetch_add(1, Ordering::Relaxed);
            WORKERS.fetch_add(1, Ordering::Relaxed);
            running = true;
        }
    }

    for i in 0..bg_count {
        let spawned = std::thread::Builder::new()
            .name(format!("SeriesEmu-pipelines-{i}"))
            .stack_size(8 << 20)
            .spawn(move || {
                crate::System::Threads::hint_background();
                let mut current_prio = 0;
                let init_prio = desired_bg_priority(explicit, false);
                if init_prio != current_prio {
                    set_current_thread_priority(init_prio);
                    current_prio = init_prio;
                }
                loop {
                    wait_for_commit(i);
                    let asked = Instant::now();
                    let (p, is_requested) = next();
                    let want_prio = desired_bg_priority(
                        explicit,
                        is_requested || p.asked.load(Ordering::Relaxed) != u64::MAX,
                    );
                    if want_prio != current_prio {
                        set_current_thread_priority(want_prio);
                        current_prio = want_prio;
                    }
                    if !is_requested && !super::super::Blobs::warm_map_hit(&p.key) {
                        pace_worker_compile();
                    }
                    let began = Instant::now();
                    BUSY.fetch_add(1, Ordering::Relaxed);
                    make_guarded(&p);
                    BUSY.fetch_sub(1, Ordering::Relaxed);
                    WORKER_NS[0].fetch_add(
                        duration_to_ns(began.saturating_duration_since(asked)),
                        Ordering::Relaxed,
                    );
                    WORKER_NS[1].fetch_add(duration_to_ns(began.elapsed()), Ordering::Relaxed);
                    finished();
                }
            });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "host pipeline workers: one not started");
        } else {
            WORKERS.fetch_add(1, Ordering::Relaxed);
            running = true;
        }
    }

    tracing::info!(
        bg_workers = bg_count,
        urgent_workers = URGENT_WORKERS.load(Ordering::Relaxed),
        intel_serialized,
        "host pipeline workers: pool ready"
    );
    running
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) static WORKER_NS: [AtomicU64; 2] =
    [const { AtomicU64::new(0) }; 2];

pub(in crate::Graphics::Pipelines::Pipeline::Make) static PEAK: AtomicU64 = AtomicU64::new(0);

#[inline]
pub(in crate::Graphics::Pipelines::Pipeline::Make) fn say_drained() {
    if PEAK.load(Ordering::Relaxed) == 0 {
        return;
    }
    if PEAK.swap(0, Ordering::Relaxed) >= 10 {
        log_drained();
    }
}

#[cold]
#[inline(never)]
fn log_drained() {
    use super::super::Blobs::{LOADED, MADE};
    tracing::debug!(
        made = MADE.load(Ordering::Relaxed),
        loaded = LOADED.load(Ordering::Relaxed),
        made_by_title_threads = MADE_HERE.load(Ordering::Relaxed),
        kept_for_draws = KEPT_FOR_DRAWS.load(Ordering::Relaxed),
        kept_warm_graphics = KEPT_WARM_GRAPHICS.load(Ordering::Relaxed),
        kept_compute = KEPT_COMPUTE.load(Ordering::Relaxed),
        released_unasked = RELEASED.load(Ordering::Relaxed),
        not_made_blob_on_disk = super::super::Blobs::PASSED_OVER.load(Ordering::Relaxed),
        lasting_waits_kept = KEPT[0].load(Ordering::Relaxed),
        lasting_waits_lost = KEPT[1].load(Ordering::Relaxed),
        lasting_wait_ms = KEPT_MS.load(Ordering::Relaxed),
        compile_dropped = COMPILE_DROPPED.load(Ordering::Relaxed),
        created_graphics = CREATED[0].load(Ordering::Relaxed),
        created_compute = CREATED[1].load(Ordering::Relaxed),
        short_wait_episodes = SHORT[0].load(Ordering::Relaxed),
        short_wait_episode_ms = SHORT[1].load(Ordering::Relaxed),
        watchdog_feeds = FEEDS.load(Ordering::Relaxed),
        resident_gb = format_args!("{:.1}", crate::Graphics::Host::private_resident() as f64 / 1e9),
        workers_waiting_s = WORKER_NS[0].load(Ordering::Relaxed) / 1_000_000_000,
        workers_making_s = WORKER_NS[1].load(Ordering::Relaxed) / 1_000_000_000,
        translating_s = super::super::TRANSLATION_NS[0].load(Ordering::Relaxed) / 1_000_000_000,
        waiting_for_translations_s =
            super::super::TRANSLATION_NS[1].load(Ordering::Relaxed) / 1_000_000_000,
        "host pipelines: all made"
    );
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) const AMD_GLASS_PREPASS: &str =
    "cad3ecfdcdcf2a7d";

pub(in crate::Graphics::Pipelines::Pipeline::Make) const WATER_LIGHT: [&str; 2] =
    ["5dc3b25986622949", "6f225b641c5b0708"];

pub(in crate::Graphics::Pipelines::Pipeline::Make) const HEAT_HAZE: &str = "731a39171b568298";

/// A mesh program whose dispatch takes an RX 9000 card down (its driver loses the device
/// there): not drawn on those cards (PCI device ids 0x75xx).
pub(in crate::Graphics::Pipelines::Pipeline::Make) const RX9000_LOST_MESH: &str = "06a8af4c912176a2";

fn rx9000_mesh_skip() -> bool {
    static SKIP: OnceLock<bool> = OnceLock::new();
    *SKIP.get_or_init(|| {
        crate::Graphics::Device::adapter_vendor_id() == 0x1002
            && crate::Graphics::Device::adapter_device_id() & 0xFF00 == 0x7500
    })
}

#[inline(always)]
pub(in crate::Graphics::Pipelines::Pipeline::Make) fn leave_out() -> &'static [String] {
    static HASHES: OnceLock<Vec<String>> = OnceLock::new();
    HASHES.get_or_init(init_leave_out)
}

#[cold]
#[inline(never)]
fn init_leave_out() -> Vec<String> {
    Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
        .or_else(|_| Err::<String, std::env::VarError>(std::env::VarError::NotPresent))
        .unwrap_or_default()
        .split(',')
        .map(|h| h.trim().to_ascii_lowercase())
        .filter(|h| h.len() == 16 && h.bytes().all(|b| b.is_ascii_hexdigit()))
        .collect()
}

#[inline(always)]
fn water_light_skip_enabled() -> bool {
    static SKIP: OnceLock<bool> = OnceLock::new();
    *SKIP.get_or_init(|| None::<std::ffi::OsString>.is_some_and(|v| v == "0"))
}

#[inline(always)]
fn heat_haze_skip_enabled() -> bool {
    static SKIP: OnceLock<bool> = OnceLock::new();
    *SKIP.get_or_init(|| !None::<std::ffi::OsString>.is_some_and(|v| v == "1"))
}

#[inline(always)]
fn amd_glass_skip_enabled() -> bool {
    static SKIP: OnceLock<bool> = OnceLock::new();
    *SKIP.get_or_init(|| {
        let keep = None::<std::ffi::OsString>
            .or_else(|| None::<std::ffi::OsString>)
            .is_some_and(|v| v == "1");
        !keep && crate::Graphics::Host::host().is_some_and(|h| h.is_amd())
    })
}



pub(in crate::Graphics::Pipelines::Pipeline::Make) fn left_out(
    shaders: &[Arc<Shader>],
) -> Option<&'static str> {
    let custom = leave_out();
    let has_custom = !custom.is_empty();
    let check_water = water_light_skip_enabled();
    let check_haze = heat_haze_skip_enabled();
    let check_amd = amd_glass_skip_enabled();
    if rx9000_mesh_skip() && shaders.iter().any(|s| s.hash.eq_ignore_ascii_case(RX9000_LOST_MESH)) {
        return Some("RX 9000 mesh program that loses the device");
    }

    if !has_custom && !check_water && !check_haze && !check_amd {
        return None;
    }

    // Single pass over `shaders` preserving exact rule precedence:
    // custom leave-out > water light > heat haze > AMD glass prepass.
    let mut best_rank: u8 = u8::MAX;
    for shader in shaders {
        let hash = shader.hash.as_str();
        if has_custom && custom.iter().any(|h| h.as_str() == hash) {
            return Some("named in leave out");
        }
        if best_rank > 1 && check_water && (hash == WATER_LIGHT[0] || hash == WATER_LIGHT[1]) {
            if !has_custom {
                return Some("water tiled volumetric light on a 32-lane host leaves dark blocks");
            }
            best_rank = 1;
        } else if best_rank > 2 && check_haze && hash == HEAT_HAZE {
            if !has_custom && !check_water {
                return Some("heat-haze in-scattering smears water blocks and DLSS");
            }
            best_rank = 2;
        } else if best_rank > 3 && check_amd && hash.eq_ignore_ascii_case(AMD_GLASS_PREPASS) {
            if !has_custom && !check_water && !check_haze {
                return Some("AMD amdxc64 breakable-glass prepass crash workaround");
            }
            best_rank = 3;
        }
    }

    match best_rank {
        1 => Some("water tiled volumetric light on a 32-lane host leaves dark blocks"),
        2 => Some("heat-haze in-scattering smears water blocks and DLSS"),
        3 => Some("AMD amdxc64 breakable-glass prepass crash workaround"),
        _ => None,
    }
}

/// Returns `(available_commit_bytes, available_phys_bytes)` from the OS.
fn memory_free() -> Option<(u64, u64)> {
    host_memory_status().map(|(_, phys, commit)| (commit, phys))
}

/// Short-TTL cache for OS memory queries so parallel workers do not hammer
/// `GlobalMemoryStatusEx` on every fast warm-cache pipeline pop.
fn cached_memory_free() -> Option<(u64, u64)> {
    const TTL_MS: u64 = 50;
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    static LAST_MS: AtomicU64 = AtomicU64::new(0);
    static LAST_COMMIT: AtomicU64 = AtomicU64::new(0);
    static LAST_PHYS: AtomicU64 = AtomicU64::new(0);

    let now_ms = Instant::now()
        .saturating_duration_since(*EPOCH.get_or_init(Instant::now))
        .as_millis() as u64
        + 1;
    let last_ms = LAST_MS.load(Ordering::Acquire);
    if last_ms != 0 && now_ms.saturating_sub(last_ms) < TTL_MS {
        let commit = LAST_COMMIT.load(Ordering::Relaxed);
        let phys = LAST_PHYS.load(Ordering::Relaxed);
        return (commit != u64::MAX).then_some((commit, phys));
    }

    let fresh = memory_free();
    let (commit, phys) = fresh.unwrap_or((u64::MAX, u64::MAX));
    LAST_COMMIT.store(commit, Ordering::Relaxed);
    LAST_PHYS.store(phys, Ordering::Relaxed);
    LAST_MS.store(now_ms, Ordering::Release);
    fresh
}

const PHYS_LOW: u64 = 2 << 30;
const PHYS_RESUME: u64 = 3 << 30;

fn wait_for_commit(worker: usize) {
    const LOW: u64 = 4 << 30;
    const RESUME: u64 = 6 << 30;
    if worker < 2 || !HOLD.load(Ordering::Relaxed) {
        return;
    }
    let Some(free) =
        cached_memory_free().filter(|&(commit, phys)| commit < LOW || phys < PHYS_LOW)
    else {
        return;
    };
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.load(Ordering::Relaxed) && !SAID.swap(true, Ordering::Relaxed) {
        tracing::warn!(
            commit_mb = free.0 >> 20,
            memory_mb = free.1 >> 20,
            "host pipeline workers: Windows is low on memory, compiling with two until it recovers"
        );
    }
    while HOLD.load(Ordering::Relaxed)
        && cached_memory_free().is_some_and(|(commit, phys)| commit < RESUME || phys < PHYS_RESUME)
    {
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Isolates panics during pipeline compilation so workers stay alive and waiters wake cleanly.
#[inline]
fn make_guarded(p: &Pending) {
    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| p.make())).is_err() {
        handle_make_panic(p);
    }
}

#[cold]
#[inline(never)]
fn handle_make_panic(p: &Pending) {
    tracing::error!(
        pipeline = %p.key,
        "host pipeline worker: a make panicked, the pipeline is left out"
    );
    let _ = p.made.set(None);
    let (lock, done) = &DONE;
    drop(lock.lock().unwrap_or_else(|e| e.into_inner()));
    done.notify_all();
}