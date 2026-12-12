#![allow(non_snake_case)]

use std::cell::RefCell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HANDLE, SetLastError};
use windows_sys::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, GetCurrentThread,
    GetThreadPriority, INFINITE, SetWaitableTimerEx, TIMER_ALL_ACCESS, WaitForSingleObject,
};

use crate::Runtime::{HleModule, hle_export, Runtime};

static PRIORITY_EPOCH: AtomicU64 = AtomicU64::new(1);

#[inline]
pub(crate) fn priority_epoch() -> u64 {
    PRIORITY_EPOCH.load(Ordering::Acquire)
}

#[inline]
pub(crate) fn bump_priority_epoch() {
    PRIORITY_EPOCH.fetch_add(1, Ordering::Release);
}

const THREAD_PRIORITY_TIME_CRITICAL: i32 = 15;
const STARTUP_BYPASS: Duration = Duration::from_secs(20);
const RESET_GAP: Duration = Duration::from_micros(64);
const MIN_STREAK: u32 = 8;
const PHASE1_AT: Duration = Duration::from_micros(150);
const PHASE2_AT: Duration = Duration::from_micros(500);
const PHASE1_WAIT_100NS: i64 = -1_500;
const PHASE2_WAIT_100NS: i64 = -4_000;

static STARTUP_AT: OnceLock<Instant> = OnceLock::new();

#[inline]
fn in_startup_window(now: Instant, startup: Instant) -> bool {
    now.saturating_duration_since(startup) < STARTUP_BYPASS
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Yield,
    HighResWait(i64),
}

struct BackoffState {
    last_yield: Option<Instant>,
    streak_start: Instant,
    streak: u32,
    priority_epoch: u64,
    time_critical: bool,
}

impl BackoffState {
    fn new(now: Instant) -> Self {
        Self {
            last_yield: None,
            streak_start: now,
            streak: 0,
            priority_epoch: 0,
            time_critical: false,
        }
    }

    #[inline]
    fn decide_with_startup(
        &mut self,
        now: Instant,
        is_time_critical: bool,
        in_startup: bool,
    ) -> Action {
        if is_time_critical || in_startup {
            self.last_yield = None;
            self.streak = 0;
            self.streak_start = now;
            return Action::Yield;
        }
        match self.last_yield {
            Some(prev) if now.saturating_duration_since(prev) <= RESET_GAP => {
                self.streak = self.streak.saturating_add(1);
            }
            _ => {
                self.streak = 1;
                self.streak_start = now;
            }
        }
        self.last_yield = Some(now);
        if self.streak < MIN_STREAK {
            return Action::Yield;
        }
        let elapsed = now.saturating_duration_since(self.streak_start);
        if elapsed < PHASE1_AT {
            Action::Yield
        } else if elapsed < PHASE2_AT {
            Action::HighResWait(PHASE1_WAIT_100NS)
        } else {
            Action::HighResWait(PHASE2_WAIT_100NS)
        }
    }

    #[inline]
    fn finish_wait(&mut self, after: Instant) {
        self.last_yield = Some(after);
    }
}

struct ThreadSpin {
    state: BackoffState,
    timer: HANDLE,
    timer_checked: bool,
}

impl ThreadSpin {
    fn new() -> Self {
        Self {
            state: BackoffState::new(Instant::now()),
            timer: std::ptr::null_mut(),
            timer_checked: false,
        }
    }

    #[inline]
    fn is_time_critical(&mut self) -> bool {
        let epoch = priority_epoch();
        if self.state.priority_epoch != epoch {
            // SAFETY: querying the calling thread's own priority.
            let prio = unsafe { GetThreadPriority(GetCurrentThread()) };
            self.state.time_critical = prio == THREAD_PRIORITY_TIME_CRITICAL;
            self.state.priority_epoch = epoch;
        }
        self.state.time_critical
    }

    fn wait_high_res(&mut self, due_100ns: i64) -> bool {
        // SAFETY: plain TEB last-error save/restore.
        let saved_err = unsafe { GetLastError() };
        if !self.timer_checked {
            self.timer_checked = true;
            // SAFETY: unnamed high-resolution waitable timer owned by this thread.
            self.timer = unsafe {
                CreateWaitableTimerExW(
                    std::ptr::null(),
                    std::ptr::null(),
                    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                    TIMER_ALL_ACCESS,
                )
            };
        }
        let waited = if !self.timer.is_null() {
            // SAFETY: valid timer handle and stack `due_100ns`; no completion routine.
            let ok = unsafe {
                SetWaitableTimerEx(
                    self.timer,
                    &due_100ns,
                    0,
                    None,
                    std::ptr::null(),
                    std::ptr::null(),
                    0,
                )
            };
            if ok != 0 {
                // SAFETY: waiting on our own thread-local timer.
                unsafe { WaitForSingleObject(self.timer, INFINITE) };
                true
            } else {
                false
            }
        } else {
            false
        };
        // SAFETY: restore caller's Win32 last-error code.
        unsafe { SetLastError(saved_err) };
        waited
    }
}

impl Drop for ThreadSpin {
    fn drop(&mut self) {
        if !self.timer.is_null() {
            // SAFETY: handle created by `CreateWaitableTimerExW` for this thread alone.
            unsafe { CloseHandle(self.timer) };
            self.timer = std::ptr::null_mut();
        }
    }
}

thread_local! {
    static TLS_SPIN: RefCell<ThreadSpin> = RefCell::new(ThreadSpin::new());
}

fn maybe_backoff() -> bool {
    let now = Instant::now();
    if in_startup_window(now, *STARTUP_AT.get_or_init(Instant::now)) {
        return false;
    }
    TLS_SPIN
        .try_with(|cell| {
            let Ok(mut tls) = cell.try_borrow_mut() else {
                return false;
            };
            let tc = tls.is_time_critical();
            match tls.state.decide_with_startup(now, tc, false) {
                Action::Yield => false,
                Action::HighResWait(due_100ns) => {
                    let ok = tls.wait_high_res(due_100ns);
                    if ok {
                        tls.state.finish_wait(Instant::now());
                    }
                    ok
                }
            }
        })
        .unwrap_or(false)
}

#[unsafe(naked)]
extern "system" fn Sleep(_ms: u32) {
    core::arch::naked_asm!("mov rdx, [rsp]", "jmp {from}", from = sym sleep_from)
}

extern "system" fn sleep_from(ms: u32, caller: usize) {
    let place = Runtime::main_image()
        .and_then(|base| caller.checked_sub(base))
        .unwrap_or(0);
    crate::Graphics::FrameWaits::title_sleep(place, ms, || {
        if ms == 0 && maybe_backoff() {
            return;
        }
        // SAFETY: plain wait.
        unsafe { windows_sys::Win32::System::Threading::Sleep(ms) };
    });
}

pub extern "system" fn SleepEx(ms: u32, alertable: i32) -> u32 {
    if ms == 0 && alertable == 0 && maybe_backoff() {
        return 0;
    }
    // SAFETY: forwarding app arguments unchanged.
    unsafe { windows_sys::Win32::System::Threading::SleepEx(ms, alertable) }
}

pub extern "system" fn SwitchToThread() -> i32 {
    if maybe_backoff() {
        return 1;
    }
    // SAFETY: plain yield on the calling thread.
    unsafe { windows_sys::Win32::System::Threading::SwitchToThread() }
}

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "waits",
        dlls: &[
            "kernel32.dll",
            "kernelbase.dll",
            "api-ms-win-core-synch-*",
            "api-ms-win-core-processthreads-*",
        ],
        exports: vec![
            hle_export!(Sleep),
            hle_export!(SleepEx),
            hle_export!(SwitchToThread),
        ],
    }
}

#[cfg(test)]
mod Tests;
