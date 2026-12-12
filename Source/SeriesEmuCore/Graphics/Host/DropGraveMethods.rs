use super::*;

use std::sync::atomic::AtomicBool;

static HAS_RETIRED: AtomicBool = AtomicBool::new(false);

#[repr(C)]
pub(in crate::Graphics::Host) struct GoneMethods {
    pub(in crate::Graphics::Host) query: unsafe extern "system" fn(
        *mut std::ffi::c_void,
        *const windows::core::GUID,
        *mut *mut std::ffi::c_void,
    ) -> windows::core::HRESULT,
    pub(in crate::Graphics::Host) add_ref: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32,
    pub(in crate::Graphics::Host) release: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32,
}

pub(in crate::Graphics::Host) const GONE_KEY: windows::core::GUID =
    windows::core::GUID::from_u128(0x5d1c_7a3e_9b42_4f0e_8c61_2a7d_e3b9_0f14);

pub(in crate::Graphics::Host) static GONE_METHODS: GoneMethods = GoneMethods {
    query: Gone::query,
    add_ref: Gone::add_ref,
    release: Gone::release,
};

impl Gone {
    pub(in crate::Graphics::Host) fn attach(
        object: &ID3D12Resource,
        what: &'static str,
        shape: String,
    ) {
        Gone::attach_as(object, &GONE_KEY, what, shape);
    }

    pub(in crate::Graphics::Host) fn attach_as(
        object: &ID3D12Resource,
        key: &windows::core::GUID,
        what: &'static str,
        shape: String,
    ) {
        let gone = Box::into_raw(Box::new(Gone {
            methods: &GONE_METHODS,
            refs: AtomicU32::new(1),
            what,
            shape,
        }));
        // SAFETY: `Gone` begins with an `IUnknown`-compatible vtable pointer.
        let unknown = unsafe { windows::core::IUnknown::from_raw(gone.cast()) };
        // SAFETY: live D3D12 resource; COM takes its own reference.
        if let Err(e) = unsafe { object.SetPrivateDataInterface(key, &unknown) } {
            tracing::warn!(
                error = %e,
                what,
                "noted host objects: one takes no private data; its end is not said"
            );
        }
    }

    pub(in crate::Graphics::Host) unsafe extern "system" fn query(
        this: *mut std::ffi::c_void,
        iid: *const windows::core::GUID,
        out: *mut *mut std::ffi::c_void,
    ) -> windows::core::HRESULT {
        if out.is_null() {
            return windows::Win32::Foundation::E_POINTER;
        }
        // SAFETY: `this` is a live `Gone` and `out` is verified non-null.
        unsafe {
            if !iid.is_null() && *iid == windows::core::IUnknown::IID {
                Gone::add_ref(this);
                *out = this;
                return windows::Win32::Foundation::S_OK;
            }
            *out = std::ptr::null_mut();
        }
        windows::Win32::Foundation::E_NOINTERFACE
    }

    pub(in crate::Graphics::Host) unsafe extern "system" fn add_ref(
        this: *mut std::ffi::c_void,
    ) -> u32 {
        // SAFETY: `this` is a live `Gone`.
        unsafe { &*this.cast::<Gone>() }
            .refs
            .fetch_add(1, Ordering::Relaxed)
            + 1
    }

    pub(in crate::Graphics::Host) unsafe extern "system" fn release(
        this: *mut std::ffi::c_void,
    ) -> u32 {
        // SAFETY: `this` is a live `Gone`.
        let left = unsafe { &*this.cast::<Gone>() }
            .refs
            .fetch_sub(1, Ordering::AcqRel)
            - 1;
        if left == 0 {
            // SAFETY: last reference; paired with `Box::into_raw` in `attach_as`.
            let gone = unsafe { Box::from_raw(this.cast::<Gone>()) };
            tracing::debug!(
                what = gone.what,
                "noted host objects: one gone, {}",
                gone.shape
            );
        }
        left
    }
}

pub(in crate::Graphics::Host) enum DropWork {
    One(Retired),
    Batch(Vec<Retired>),
}

pub(in crate::Graphics::Host) struct DropGrave {
    pub(in crate::Graphics::Host) tx: Mutex<std::sync::mpsc::Sender<DropWork>>,
    pub(in crate::Graphics::Host) pending: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl DropGrave {
    pub(in crate::Graphics::Host) fn spawn() -> Option<Self> {
        let (tx, rx) = std::sync::mpsc::channel::<DropWork>();
        let pending_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let worker_pending = std::sync::Arc::clone(&pending_count);
        let spawned = std::thread::Builder::new()
            .name("SeriesEmu-drop".into())
            .spawn(move || {
                crate::Profiling::thread_name("SeriesEmu-drop");
                crate::System::Threads::hint_background();
                const BOOST_HIGH: usize = 64;
                const BOOST_LOW: usize = 32;
                const PACE_CHUNK: usize = 16;

                fn set_drop_priority(boosted: bool) {
                    #[cfg(windows)]
                    {
                        use windows_sys::Win32::System::Threading::{
                            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
                            THREAD_PRIORITY_NORMAL,
                        };
                        let prio = if boosted {
                            THREAD_PRIORITY_NORMAL
                        } else {
                            THREAD_PRIORITY_BELOW_NORMAL
                        };
                        // SAFETY: current thread handle with a standard Win32 priority constant.
                        unsafe {
                            let _ = SetThreadPriority(GetCurrentThread(), prio);
                        }
                    }
                    #[cfg(not(windows))]
                    let _ = boosted;
                }

                let mut boosted = false;
                set_drop_priority(false);
                let mut update_boost = |backlog: usize| -> bool {
                    if !boosted && backlog > BOOST_HIGH {
                        boosted = true;
                        set_drop_priority(true);
                    } else if boosted && backlog < BOOST_LOW {
                        boosted = false;
                        set_drop_priority(false);
                    }
                    boosted
                };

                let mut dropped_in_chunk = 0usize;
                while let Ok(first) = rx.recv() {
                    let mut pending = Some(first);
                    while let Some(work) = pending.take() {
                        let _ = update_boost(worker_pending.load(Ordering::Acquire));
                        match work {
                            DropWork::One(item) => {
                                let _zone = crate::Profiling::zone!("drop: paced bury", "1");
                                drop(item);
                                let left = worker_pending
                                    .fetch_sub(1, Ordering::AcqRel)
                                    .saturating_sub(1);
                                if update_boost(left) {
                                    dropped_in_chunk = 0;
                                } else {
                                    dropped_in_chunk += 1;
                                    if dropped_in_chunk >= PACE_CHUNK {
                                        dropped_in_chunk = 0;
                                        std::thread::yield_now();
                                    }
                                }
                            }
                            DropWork::Batch(batch) => {
                                let _zone =
                                    crate::Profiling::zone!("drop: paced bury", "{}", batch.len());
                                let mut iter = batch.into_iter();
                                while let Some(item) = iter.next() {
                                    drop(item);
                                    let left = worker_pending
                                        .fetch_sub(1, Ordering::AcqRel)
                                        .saturating_sub(1);
                                    if update_boost(left) {
                                        dropped_in_chunk = 0;
                                    } else {
                                        dropped_in_chunk += 1;
                                        if dropped_in_chunk >= PACE_CHUNK {
                                            dropped_in_chunk = 0;
                                            if iter.len() > 0 {
                                                std::thread::yield_now();
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        pending = rx.try_recv().ok();
                    }
                    let _ = update_boost(worker_pending.load(Ordering::Acquire));
                    dropped_in_chunk = 0;
                }
            });
        match spawned {
            Ok(_) => Some(Self {
                tx: Mutex::new(tx),
                pending: pending_count,
            }),
            Err(e) => {
                tracing::warn!(
                    error = %e,
                    "retired drops: could not start SeriesEmu-drop thread; dropping inline"
                );
                None
            }
        }
    }
}

#[inline]
pub(in crate::Graphics::Host) fn send_to_grave(work: DropWork) {
    static GRAVE: OnceLock<Option<DropGrave>> = OnceLock::new();
    let grave = GRAVE.get_or_init(DropGrave::spawn);
    if let Some(grave) = grave {
        let count = match &work {
            DropWork::One(_) => 1,
            DropWork::Batch(batch) => batch.len(),
        };
        grave.pending.fetch_add(count, Ordering::Release);
        if let Err(err) = grave
            .tx
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .send(work)
        {
            grave.pending.fetch_sub(count, Ordering::AcqRel);
            drop(err.0);
        }
    } else {
        drop(work);
    }
}

#[inline]
pub(crate) fn drop_later<T: 'static>(object: T) {
    send_to_grave(DropWork::One(Retired(Box::new(object))));
}

#[inline]
pub(crate) fn retire<T: 'static>(object: T) {
    let started = STARTED.load(Ordering::Acquire);
    if started <= FINISHED.load(Ordering::Acquire) {
        RETIREMENTS[0].fetch_add(1, Ordering::Relaxed);
        send_to_grave(DropWork::One(Retired(Box::new(object))));
        return;
    }
    RETIREMENTS[1].fetch_add(1, Ordering::Relaxed);
    let mut retired = RETIRED.lock().unwrap_or_else(|e| e.into_inner());
    retired.push((started, Retired(Box::new(object))));
    HAS_RETIRED.store(true, Ordering::Release);
}

pub(in crate::Graphics::Host) fn bury(finished: u64) {
    if !HAS_RETIRED.load(Ordering::Acquire) {
        return;
    }
    let _zone = crate::Profiling::zone!("host: bury");
    let done: Vec<Retired> = {
        let mut retired = RETIRED.lock().unwrap_or_else(|e| e.into_inner());
        if retired.is_empty() {
            HAS_RETIRED.store(false, Ordering::Release);
            return;
        }
        let mut done = Vec::new();
        let mut write = 0usize;
        for read in 0..retired.len() {
            if retired[read].0 <= finished {
                // Swap-extract without allocating a second `keep` Vec.
                let (_, item) = std::mem::replace(
                    &mut retired[read],
                    (0, Retired(Box::new(()))),
                );
                done.push(item);
            } else {
                if write != read {
                    retired.swap(write, read);
                }
                write += 1;
            }
        }
        retired.truncate(write);
        if retired.is_empty() {
            HAS_RETIRED.store(false, Ordering::Release);
            if retired.capacity() > 1024 {
                retired.shrink_to(256);
            }
        }
        done
    };
    if !done.is_empty() {
        send_to_grave(DropWork::Batch(done));
    }
}

pub(in crate::Graphics::Host) static RETIREMENTS: [std::sync::atomic::AtomicU64; 2] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 2];

pub(in crate::Graphics::Host) static TRAIL: Mutex<std::collections::VecDeque<(u64, u32, String)>> =
    Mutex::new(std::collections::VecDeque::new());

pub(in crate::Graphics::Host) const TRAIL_MOST: usize = 96;

#[inline]
pub(crate) fn now_us() -> u64 {
    static EPOCH: OnceLock<std::time::Instant> = OnceLock::new();
    EPOCH
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_micros() as u64
}

#[inline(always)]
pub(crate) fn thread_id() -> u32 {
    // SAFETY: plain Win32 query.
    unsafe { windows::Win32::System::Threading::GetCurrentThreadId() }
}

pub(crate) fn trail(what: impl FnOnce() -> String) {
    let entry = (now_us(), thread_id(), what());
    let mut trail = TRAIL.lock().unwrap_or_else(|e| e.into_inner());
    if trail.len() >= TRAIL_MOST {
        trail.pop_front();
    }
    trail.push_back(entry);
}

pub(in crate::Graphics::Host) static SUBMITTING: [std::sync::atomic::AtomicU64; 3] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 3];

#[inline]
pub(in crate::Graphics::Host) fn submitting(phase: u64, lists: usize) {
    SUBMITTING[1].store(lists as u64, Ordering::Relaxed);
    SUBMITTING[2].store(now_us(), Ordering::Relaxed);
    SUBMITTING[0].store(phase, Ordering::Relaxed);
}

pub(crate) fn submitting_now() -> String {
    let phase = match SUBMITTING[0].load(Ordering::Relaxed) {
        0 => "between submissions",
        1 => "preparing a submission",
        2 => "waiting for the card to run a submission",
        _ => "copying back what a submission wrote",
    };
    format!(
        "the submitting thread is {phase} (of {} lists) for {:.1} ms",
        SUBMITTING[1].load(Ordering::Relaxed),
        now_us().saturating_sub(SUBMITTING[2].load(Ordering::Relaxed)) as f64 / 1000.0
    )
}

pub(crate) fn removal_context() -> String {
    use std::fmt::Write;
    let now = now_us();
    let ms = |at: u64| now.saturating_sub(at) as f64 / 1000.0;
    let phase = SUBMITTING[0].load(Ordering::Relaxed);

    let open = STARTED
        .load(Ordering::Relaxed)
        .saturating_sub(FINISHED.load(Ordering::Relaxed));
    let card = match (phase, open) {
        (2, _) => String::new(),
        (_, 0) => " (nothing of ours was running on the card)".to_owned(),
        (_, n) => format!(" ({n} submissions started and not finished)"),
    };
    let phase = match phase {
        0 => "between submissions",
        1 => "preparing a submission",
        2 => "waiting for the card to run a submission",
        _ => "copying back what a submission wrote",
    };
    let mut text = format!(
        "the submitting thread was {phase}{card}, of {} lists, for {:.1} ms; {}; objects let go at once {} and after a running submission {}; submissions started {} finished {}",
        SUBMITTING[1].load(Ordering::Relaxed),
        ms(SUBMITTING[2].load(Ordering::Relaxed)),
        crate::Graphics::Pipeline::removal_note(),
        RETIREMENTS[0].load(Ordering::Relaxed),
        RETIREMENTS[1].load(Ordering::Relaxed),
        STARTED.load(Ordering::Relaxed),
        FINISHED.load(Ordering::Relaxed),
    );
    let trail = TRAIL.lock().unwrap_or_else(|e| e.into_inner());
    let _ = write!(text, "; the last {} things done, newest last:", trail.len());
    for (at, thread, what) in trail.iter() {
        let _ = write!(
            text,
            "\n  {:.1} ms before, thread {thread}: {what}",
            ms(*at)
        );
    }
    text
}

pub(crate) fn log_removal_context() {
    static SAID: AtomicBool = AtomicBool::new(false);
    if SAID.swap(true, Ordering::Relaxed) {
        return;
    }
    tracing::error!("device removal: {}", removal_context());
    let line = match LINE.try_lock() {
        Ok(line) => line,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => {
            tracing::error!(
                "device removal: the line of flights sent ahead was held by another thread; its flights are not said"
            );
            return;
        }
    };
    let flights = flights_of(&line);
    if !flights.is_empty() {
        say_flights(&flights, "in the line at the removal", 0, true);
    }
}

pub(in crate::Graphics::Host) static SUBMISSION_US: [std::sync::atomic::AtomicU64; 2] = [
    std::sync::atomic::AtomicU64::new(0),
    std::sync::atomic::AtomicU64::new(0),
];

pub(in crate::Graphics::Host) static COPY_BACK: [std::sync::atomic::AtomicU64; 2] = [
    std::sync::atomic::AtomicU64::new(0),
    std::sync::atomic::AtomicU64::new(0),
];

pub(in crate::Graphics::Host) static CARD_CLOCK_US: [std::sync::atomic::AtomicU64; 6] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 6];

pub(in crate::Graphics::Host) static WORKING: [std::sync::atomic::AtomicU64; 2] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 2];

#[inline]
pub(in crate::Graphics::Host) fn working(on: bool) -> bool {
    let now = now_us() + 1;
    let since = WORKING[1].swap(if on { now } else { 0 }, Ordering::Relaxed);
    if since != 0 {
        WORKING[0].fetch_add(now.saturating_sub(since), Ordering::Relaxed);
    }
    since != 0
}

#[inline]
pub(in crate::Graphics::Host) fn worked() -> u64 {
    let since = WORKING[1].load(Ordering::Relaxed);
    let now = if since != 0 {
        (now_us() + 1).saturating_sub(since)
    } else {
        0
    };
    WORKING[0].load(Ordering::Relaxed) + now
}

#[inline]
pub(in crate::Graphics::Host) fn stood(since: std::time::Instant) {
    CARD_CLOCK_US[2].fetch_add(since.elapsed().as_micros() as u64, Ordering::Relaxed);
}

pub(in crate::Graphics::Host) struct CardClock {
    pub(in crate::Graphics::Host) fences: [ID3D12Fence; 2],
    pub(in crate::Graphics::Host) host: [ID3D12Fence; 2],
    pub(in crate::Graphics::Host) state: Mutex<ClockState>,
    pub(in crate::Graphics::Host) sent: [std::sync::Condvar; 2],
    pub(in crate::Graphics::Host) waits: [std::sync::Condvar; 2],
}

pub(in crate::Graphics::Host) struct ClockState {
    pub(in crate::Graphics::Host) sent: [u64; 2],
    pub(in crate::Graphics::Host) idle: [Option<std::time::Instant>; 2],
    pub(in crate::Graphics::Host) none: Option<(std::time::Instant, u64)>,
    pub(in crate::Graphics::Host) waits: [std::collections::VecDeque<(u64, u64)>; 2],
    pub(in crate::Graphics::Host) held: [Option<std::time::Instant>; 2],
    pub(in crate::Graphics::Host) both: Option<std::time::Instant>,
}

pub(in crate::Graphics::Host) fn clock_both(state: &mut ClockState) {
    let on = (0..2).all(|q| state.idle[q].is_none() && state.held[q].is_none());
    if on {
        state.both.get_or_insert_with(std::time::Instant::now);
    } else if let Some(since) = state.both.take() {
        CARD_CLOCK_US[3].fetch_add(since.elapsed().as_micros() as u64, Ordering::Relaxed);
    }
}

pub(in crate::Graphics::Host) fn card_clock_held(clock: &'static CardClock, queue: usize) {
    // SAFETY: plain Win32 event creation.
    let Ok(event) = (unsafe { CreateEventW(None, false, false, None) }) else {
        return;
    };
    let reached = |fence: &ID3D12Fence, value: u64| {
        // SAFETY: plain fence query and wait on thread-owned event.
        unsafe {
            if fence.GetCompletedValue() < value && fence.SetEventOnCompletion(value, event).is_ok()
            {
                WaitForSingleObject(event, INFINITE);
            }
        }
    };
    let other = crate::Graphics::Queues::other(queue);
    loop {
        let (before, value) = {
            let mut state = clock.state.lock().unwrap_or_else(|e| e.into_inner());
            let _noted = crate::Graphics::Stall::doing(crate::Graphics::Stall::Doing::Idle, 0);
            loop {
                if let Some(wait) = state.waits[queue].pop_front() {
                    break wait;
                }
                state = clock.waits[queue]
                    .wait(state)
                    .unwrap_or_else(|e| e.into_inner());
            }
        };
        reached(&clock.fences[queue], before);
        // SAFETY: plain fence query.
        if unsafe { clock.host[other].GetCompletedValue() } >= value {
            continue;
        }
        {
            let mut state = clock.state.lock().unwrap_or_else(|e| e.into_inner());
            state.held[queue] = Some(std::time::Instant::now());
            clock_both(&mut state);
        }
        reached(&clock.host[other], value);
        let mut state = clock.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(since) = state.held[queue].take() {
            CARD_CLOCK_US[4 + queue]
                .fetch_add(since.elapsed().as_micros() as u64, Ordering::Relaxed);
        }
        clock_both(&mut state);
    }
}

// SAFETY: free-threaded D3D12 fences behind a mutex.
unsafe impl Send for CardClock {}
// SAFETY: as above.
unsafe impl Sync for CardClock {}
