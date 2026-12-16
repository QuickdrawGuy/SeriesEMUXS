#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::Graphics::ComObjects::{HRESULT, S_FALSE, S_OK, This};

const TIMEOUT: HRESULT = S_FALSE;

const ORIGIN: u32 = 0;

const TOKEN_ON_TIMEOUT: u32 = 2;
const SIXTIETH: Duration = Duration::from_micros(16_667);

pub fn parse_ms(spec: &str) -> Option<Duration> {
    let ms = spec
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|ms| ms.is_finite() && (0.0..=1000.0).contains(ms))?;
    Some(Duration::from_nanos((ms * 1e6).round() as u64))
}

pub fn parse_fps_cap(spec: &str) -> Option<Duration> {
    let fps = spec
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|fps| fps.is_finite() && (1.0..=1000.0).contains(fps))?;
    Some(Duration::from_nanos((1e9 / fps).round() as u64))
}

fn asked_ms() -> Option<Duration> {
    static ASKED: OnceLock<Option<Duration>> = OnceLock::new();
    *ASKED.get_or_init(|| {
        let spec = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            
            .ok()?;
        let ms = parse_ms(&spec);
        match ms {
            Some(d) => tracing::info!(
                interval = ?d,
                "frame interval overridden"
            ),
            None => tracing::warn!(
                spec,
                "frame interval ms: expected 0..=1000 ms; ignored"
            ),
        }
        ms
    })
}

fn interval_override_us() -> Option<Duration> {
    static OVERRIDE: OnceLock<Option<Duration>> = OnceLock::new();
    *OVERRIDE.get_or_init(|| {
        let raw = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            
            .ok()?;
        let us = raw.trim().parse::<u64>().ok()?;
        let interval = (1_000..=1_000_000)
            .contains(&us)
            .then(|| Duration::from_micros(us));
        match interval {
            Some(interval) => tracing::info!(
                ?interval,
                "frame interval overridden"
            ),
            None => tracing::warn!(
                us,
                "frame interval us outside 1000..=1000000: ignored"
            ),
        }
        interval
    })
}

static FPS_CAP_NS: AtomicU64 = AtomicU64::new(u64::MAX);

fn init_fps_cap_from_env() -> u64 {
    static INIT: OnceLock<u64> = OnceLock::new();
    *INIT.get_or_init(|| {
        let Some(spec) = crate::System::LaunchOptions::Get(crate::System::LaunchOptions::LaunchOption::FpsCap)
        else {
            return 0;
        };
        let trimmed = spec.trim();
        if trimmed.is_empty() || trimmed == "0" || trimmed.eq_ignore_ascii_case("off") {
            return 0;
        }
        match parse_fps_cap(trimmed) {
            Some(d) => {
                let ns = d.as_nanos() as u64;
                tracing::info!(
                    fps = format_args!("{:.2}", 1e9 / ns as f64),
                    interval = ?d,
                    "FPS cap enabled"
                );
                ns
            }
            None => {
                tracing::warn!(
                    spec,
                    "fps cap: expected 1..=1000 (or 0/off); ignored"
                );
                0
            }
        }
    })
}

pub fn fps_cap_interval() -> Option<Duration> {
    let raw = FPS_CAP_NS.load(Ordering::Relaxed);
    let ns = if raw == u64::MAX {
        let env_ns = init_fps_cap_from_env();
        let _ = FPS_CAP_NS.compare_exchange(u64::MAX, env_ns, Ordering::Relaxed, Ordering::Relaxed);
        FPS_CAP_NS.load(Ordering::Relaxed)
    } else {
        raw
    };
    (ns > 0).then(|| Duration::from_nanos(ns))
}

pub fn fps_cap() -> Option<f64> {
    fps_cap_interval().map(|d| 1e9 / d.as_nanos() as f64)
}

pub fn set_fps_cap(fps: Option<f64>) {
    let ns = fps
        .filter(|v| v.is_finite() && (1.0..=1000.0).contains(v))
        .map_or(0, |v| (1e9 / v).round() as u64);
    FPS_CAP_NS.store(ns, Ordering::Relaxed);
}

#[cfg(windows)]
fn wait_high_res(rem: Duration)
{
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::Threading::{
        CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, INFINITE,
        SetWaitableTimerEx, WaitForSingleObject,
    };
    const TIMER_ALL_ACCESS: u32 = 0x1F_0003;

    struct HiResTimer(HANDLE);
    impl Drop for HiResTimer
    {
        fn drop(&mut self)
        {
            if !self.0.is_null()
            {
                // SAFETY: owned Win32 timer handle.
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
    }

    thread_local! {
        static TIMER: HiResTimer = {
            // SAFETY: creates a private high-resolution waitable timer (Win10 1803+).
            let h = unsafe {
                CreateWaitableTimerExW(
                    std::ptr::null(),
                    std::ptr::null(),
                    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                    TIMER_ALL_ACCESS,
                )
            };
            HiResTimer(h)
        };
    }

    let slept = TIMER.with(|t| {
        if t.0.is_null()
        {
            return false;
        }
        /*Relative negative 100-nanosecond ticks.*/
        let ticks = -((rem.as_nanos() / 100).max(1) as i64);
        // SAFETY: valid timer handle and stack-allocated due time.
        let ok = unsafe {
            SetWaitableTimerEx(t.0, &ticks, 0, None, std::ptr::null(), std::ptr::null(), 0) != 0
        };
        if ok
        {
            // SAFETY: waits for the armed high-resolution timer to expire.
            unsafe {
                WaitForSingleObject(t.0, INFINITE);
            }
            true
        }
        else
        {
            false
        }
    });
    if !slept
    {
        std::thread::sleep(rem);
    }
}

pub fn pace_fps_cap()
{
    let Some(interval) = fps_cap_interval() else
    {
        return;
    };
    /*When Frame Generation (DLSS FG / FSR 3 FG) is actively pacing frames, avoid double-pacing against its swapchain pacer.*/
    if crate::Graphics::DlssFrameGen::generated_each() > 0
    {
        return;
    }
    static NEXT: Mutex<Option<Instant>> = Mutex::new(None);
    let target = {
        let mut next = NEXT.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let deadline = match *next
        {
            Some(prev) if prev + interval > now => prev + interval,
            _ => now + interval,
        };
        *next = Some(deadline);
        deadline
    };
    /*Hybrid pacing: high-resolution waitable timer for coarse sleep + 0.75 ms final spin-wait for flat frametimes.*/
    let spin_guard = Duration::from_micros(750);
    loop
    {
        let now = Instant::now();
        if now >= target
        {
            break;
        }
        let rem = target - now;
        if rem > spin_guard
        {
            #[cfg(windows)]
            wait_high_res(rem - spin_guard);
            #[cfg(not(windows))]
            std::thread::sleep(rem - spin_guard);
        }
        else
        {
            std::hint::spin_loop();
        }
    }
}

static MENU_PACING: AtomicU64 = AtomicU64::new(0);
const MENU_DEFAULT: u64 = 0;
const MENU_UNCAPPED: u64 = 1;
const MENU_FOLLOW_TITLE: u64 = 2;

static LAST_TITLE_INTERVAL_NS: AtomicU64 = AtomicU64::new(16_667_000);

pub fn set_menu_uncapped(mode: Option<bool>) {
    let raw = match mode {
        // "Uncapped" lifts the title's own cap; the launcher's FPS cap still holds.
        Some(true) => MENU_UNCAPPED,
        Some(false) => MENU_FOLLOW_TITLE,
        None => MENU_DEFAULT,
    };
    MENU_PACING.store(raw, Ordering::Relaxed);
    let title = Duration::from_nanos(LAST_TITLE_INTERVAL_NS.load(Ordering::Relaxed));
    let interval = effective_interval(title);
    let first = LAST
        .iter()
        .map(|t| t.load(Ordering::Relaxed))
        .max()
        .unwrap_or(0);
    let mut guard = clock();
    if guard.is_some() {
        *guard = Some(Clock {
            start: Instant::now(),
            interval,
            first,
        });
    }
    tracing::info!(?mode, ?interval, "frame pacing updated from settings menu");
}

fn effective_interval(asked_by_title: Duration) -> Duration {
    match MENU_PACING.load(Ordering::Relaxed) {
        MENU_UNCAPPED => return fps_cap_interval().unwrap_or(Duration::ZERO),
        MENU_FOLLOW_TITLE => return fps_cap_interval().unwrap_or(asked_by_title),
        _ => {}
    }
    asked_ms()
        .or_else(interval_override_us)
        .or_else(fps_cap_interval)
        .unwrap_or(asked_by_title)
}

struct Clock {
    start: Instant,
    interval: Duration,

    first: u64,
}

static CLOCK: Mutex<Option<Clock>> = Mutex::new(None);
static FRAME: AtomicU64 = AtomicU64::new(0);

fn clock() -> std::sync::MutexGuard<'static, Option<Clock>> {
    CLOCK.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) extern "system" fn set_interval(
    _: This,
    _output: This,
    length: u32,
    period: u32,
    flags: u32,
) -> HRESULT {
    let asked_by_title = match length {
        0 => SIXTIETH,
        us => Duration::from_micros(u64::from(us)),
    };
    LAST_TITLE_INTERVAL_NS.store(asked_by_title.as_nanos() as u64, Ordering::Relaxed);
    let interval = effective_interval(asked_by_title);
    tracing::info!(
        ?interval,
        title = ?asked_by_title,
        period,
        flags,
        "frame interval: asked by the title"
    );

    let first = LAST
        .iter()
        .map(|t| t.load(Ordering::Relaxed))
        .max()
        .unwrap_or(0);
    *clock() = Some(Clock {
        start: Instant::now(),
        interval,
        first,
    });
    S_OK
}

fn clock_interval() -> Duration {
    clock()
        .as_ref()
        .map_or_else(|| effective_interval(SIXTIETH), |c| c.interval)
}

pub(crate) extern "system" fn schedule(
    _: This,
    _kind: u32,
    _offset: u32,
    _list: *const u8,
    _flags: u32,
) -> HRESULT {
    S_OK
}

pub fn current() -> u64 {
    FRAME.load(Ordering::Relaxed)
}

static LAST: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

fn last(kind: u32) -> &'static AtomicU64 {
    &LAST[(kind as usize).min(LAST.len() - 1)]
}

fn next_tick(kind: u32) -> (u64, Duration) {
    let mut clock = clock();
    let c = clock.get_or_insert_with(|| Clock {
        start: Instant::now(),
        interval: effective_interval(SIXTIETH),
        first: 0,
    });
    if c.interval.is_zero() {
        let tick = last(kind).load(Ordering::Relaxed) + 1;
        return (tick, Duration::ZERO);
    }
    let elapsed = c.start.elapsed().as_nanos();
    let interval = c.interval.as_nanos().max(1);
    let tick =
        (c.first + (elapsed / interval + 1) as u64).max(last(kind).load(Ordering::Relaxed) + 1);
    let at = u128::from(tick - c.first) * interval;
    (
        tick,
        Duration::from_nanos(at.saturating_sub(elapsed) as u64),
    )
}

pub(crate) extern "system" fn wait(
    _: This,
    kind: u32,
    timeout_ms: u32,
    _list: *const u8,
    flags: u32,
    token: *mut u64,
) -> HRESULT {
    crate::Profiling::title_thread_name("title: waits for frame events");
    let _zones = crate::Graphics::SubmitZones::enter(crate::Graphics::SubmitZones::Place::FrameWait);
    let origin = kind == ORIGIN;
    let (mut tick, mut wait) = next_tick(kind);
    let limit = Duration::from_millis(u64::from(timeout_ms));

    let _timed = crate::Graphics::FrameWaits::call(if limit < clock_interval() {
        crate::Graphics::FrameWaits::Call::EventPoll
    } else {
        crate::Graphics::FrameWaits::Call::EventWait
    });

    static LATE_WAITS: OnceLock<bool> = OnceLock::new();
    let sleep_late = *LATE_WAITS.get_or_init(|| {
        Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            
            .is_ok_and(|v| v.trim() == "1")
    });
    if !sleep_late && limit >= wait && tick > last(kind).load(Ordering::Relaxed) + 1 {
        tick -= 1;
        wait = Duration::ZERO;
    }
    crate::Graphics::FrameWaits::slept(wait.min(limit).as_micros() as u64);
    let hr = if wait > limit {
        if !limit.is_zero() {
            std::thread::sleep(limit);
        }
        TIMEOUT
    } else {
        if !wait.is_zero() {
            std::thread::sleep(wait);
        }
        last(kind).fetch_max(tick, Ordering::Relaxed);
        S_OK
    };

    if origin && (hr == S_OK || flags & TOKEN_ON_TIMEOUT != 0) {
        let frame = FRAME.fetch_add(1, Ordering::Relaxed) + 1;
        Pace::begun();

        crate::Profiling::frame_mark_named!("title frame (origin event)");
        crate::Graphics::Host::tick();
        crate::Graphics::Stall::start();
        crate::Graphics::Reflex::submit_begin();
        if !token.is_null() {
            // SAFETY: checked non-null; the title passes its token.
            unsafe { token.write(frame) };
        }
    }
    hr
}

mod Pace;

pub(crate) extern "system" fn statistics(
    _: This,
    _token: u64,
    _kinds: u32,
    count: *mut u32,
    _out: *mut u8,
) -> HRESULT {
    if !count.is_null() {
        // SAFETY: checked non-null.
        unsafe { count.write(0) };
    }
    S_OK
}

pub mod Pacing;

pub mod FgTelemetry;

#[cfg(test)]
mod Tests;
