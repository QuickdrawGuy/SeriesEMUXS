//! Where a frame's host-side CPU time goes, per subsystem, in ms/frame.
//!
//! Off unless prof cpu=1`: every hook is a flag test then a timestamp
//! pair, and the totals are logged with the frame report.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

pub(crate) const DRAW: usize = 0;
pub(crate) const DISPATCH: usize = 1;
pub(crate) const MEMORY: usize = 2;
pub(crate) const VIEWS: usize = 4;
pub(crate) const VIEW_FILL: usize = 7;
pub(crate) const VIEW_WRITES: usize = 8;
pub(crate) const VIEW_SEEN: usize = 9;
pub(crate) const ENTRY: usize = 10;
pub(crate) const ENTRY_TAKE: usize = 11;
pub(crate) const ENTRY_READY: usize = 12;
pub(crate) const PUT: usize = 13;

const NAMES: [&str; 14] = [
    "draw",
    "dispatch",
    "memory ready",
    "shadow copies",
    "descriptor views",
    "texture events",
    "pipelines",
    "table fill",
    "view writes",
    "seen walk",
    "table entries (all of them)",
    "entries: staged view taken",
    "entries: made readable",
    "table words placed",
];

/// Table entries by the way they were answered: the quick repeat, a staged
/// view taken, a view read from the heap, null, constants.
static ENTRY_WAYS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

pub(crate) fn entry_way(way: usize) {
    if on() {
        local_add(KINDS + 3 + way, 1);
    }
}

const KINDS: usize = NAMES.len();

/// Per-thread sums (time in TSC ticks per kind, then the three table
/// resolve outcomes, then the five entry ways), handed to the shared totals
/// every [`TOGETHER`] additions. The recording threads add hundreds of
/// thousands of times a frame; one shared atomic each time had them fighting
/// over the same cache lines, which cost more than what was measured.
const SLOTS: usize = KINDS + 3 + 5;
const TOGETHER: u32 = 512;

struct Local {
    sums: [std::cell::Cell<u64>; SLOTS],
    adds: std::cell::Cell<u32>,
}

thread_local! {
    static LOCAL: Local = const {
        Local { sums: [const { std::cell::Cell::new(0) }; SLOTS], adds: std::cell::Cell::new(0) }
    };
}

#[inline(always)]
fn local_add(slot: usize, by: u64) {
    let _ = LOCAL.try_with(|l| {
        let c = &l.sums[slot];
        c.set(c.get().wrapping_add(by));
        let adds = l.adds.get() + 1;
        if adds < TOGETHER {
            l.adds.set(adds);
            return;
        }
        l.adds.set(0);
        for (i, sum) in l.sums.iter().enumerate() {
            let v = sum.replace(0);
            if v == 0 {
                continue;
            }
            match i {
                i if i < KINDS => NANOS[i].fetch_add(v, Relaxed),
                i if i < KINDS + 3 => STANDS[i - KINDS].fetch_add(v, Relaxed),
                i => ENTRY_WAYS[i - KINDS - 3].fetch_add(v, Relaxed),
            };
        }
    });
}

static ON: AtomicBool = AtomicBool::new(false);
static SET: AtomicBool = AtomicBool::new(false);
/// TSC ticks per kind (turned into time at the report).
static NANOS: [AtomicU64; KINDS] = [const { AtomicU64::new(0) }; KINDS];

#[inline(always)]
pub(crate) fn on() -> bool {
    if SET.load(Relaxed) {
        return ON.load(Relaxed);
    }
    let on = Err::<String, std::env::VarError>(std::env::VarError::NotPresent).is_ok_and(|v| v.trim() == "1");
    ON.store(on, Relaxed);
    SET.store(true, Relaxed);
    on
}

#[inline(always)]
fn now() -> u64 {
    // SAFETY: the time-stamp counter is readable at any privilege level on x86-64.
    unsafe { core::arch::x86_64::_rdtsc() }
}

#[inline(always)]
pub(crate) fn started() -> u64 {
    if on() { now() } else { 0 }
}

#[inline(always)]
pub(crate) fn ended(kind: usize, at: u64) {
    if at == 0 {
        return;
    }
    local_add(kind, now().saturating_sub(at));
}

fn ticks_per_second() -> u64 {
    static HZ: AtomicU64 = AtomicU64::new(0);
    let hz = HZ.load(Relaxed);
    if hz != 0 {
        return hz;
    }
    let hz = measured_hz();
    HZ.store(hz, Relaxed);
    hz
}

fn measured_hz() -> u64 {
    let start = std::time::Instant::now();
    // SAFETY: as `now`.
    let t0 = unsafe { core::arch::x86_64::_rdtsc() };
    while start.elapsed().as_millis() < 20 {
        std::hint::spin_loop();
    }
    // SAFETY: as `now`.
    let t1 = unsafe { core::arch::x86_64::_rdtsc() };
    let elapsed = start.elapsed().as_nanos().max(1) as u64;
    ((t1 - t0).saturating_mul(1_000_000_000) / elapsed).max(1)
}

/// Wraps a call and adds its time to `kind`. Costs nothing while off.
#[inline(always)]
pub(crate) fn timed<T>(kind: usize, what: impl FnOnce() -> T) -> T {
    let at = started();
    let out = what();
    ended(kind, at);
    out
}

static STANDS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// How a table's resolve ended: 0 built from the title's memory, 1 retaken
/// because a placement moved, 2 kept as it stood.
pub(crate) fn stand_outcome(kind: usize) {
    if !on() {
        return;
    }
    local_add(KINDS + kind, 1);
}

static BY_PROGRAM: std::sync::Mutex<Vec<(String, u64)>> = std::sync::Mutex::new(Vec::new());

/// One dispatch of the program an `Arc<str>` names (its shader hashes).
pub(crate) fn dispatched(name: &str) {
    // A lock and a search by name for every dispatch: only when asked for.
    static PROGRAMS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !on() || !*PROGRAMS.get_or_init(|| None::<std::ffi::OsString>.is_some()) {
        return;
    }
    let mut by = BY_PROGRAM.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(slot) = by.iter_mut().find(|(n, _)| n == name) {
        slot.1 += 1;
        return;
    }
    if by.len() < 256 {
        by.push((name.to_owned(), 1));
    }
}

pub(crate) fn wants_targets() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| None::<std::ffi::OsString>.is_some())
}

/// Once per program, what it binds.
pub(crate) fn targets(name: &str, views: &[String]) {
    static SEEN: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if seen.iter().any(|n| n == name) {
        return;
    }
    if seen.len() >= 256 {
        return;
    }
    seen.push(name.to_owned());
    tracing::info!("targets {name} {views:?}");
}

pub(crate) fn report(frames: f64) {
    if !on() || frames <= 0.0 {
        return;
    }
    let mut parts: Vec<String> = Vec::with_capacity(KINDS);
    let mut total = 0u64;
    for (kind, name) in NAMES.iter().enumerate() {
        let ticks = NANOS[kind].swap(0, Relaxed);
        let ns = (u128::from(ticks) * 1_000_000_000 / u128::from(ticks_per_second())) as u64;
        total = total.saturating_add(ns);
        if ns > 0 {
            parts.push(format!("{name} {:.2}", ns as f64 / frames / 1_000_000.0));
        }
    }
    {
        let mut by = BY_PROGRAM.lock().unwrap_or_else(|e| e.into_inner());
        by.sort_by(|a, b| b.1.cmp(&a.1));
        let top: Vec<String> = by
            .iter()
            .take(40)
            .map(|(name, n)| format!("{name} {:.1}", *n as f64 / frames))
            .collect();
        by.clear();
        if !top.is_empty() {
            tracing::info!("dispatches per frame, busiest first: {}", top.join(" | "));
        }
    }
    let stands: Vec<String> = ["built", "retaken", "kept"]
        .iter()
        .enumerate()
        .map(|(kind, name)| format!("{name} {:.0}", STANDS[kind].swap(0, Relaxed) as f64 / frames))
        .collect();
    let ways: Vec<String> = ["quick repeat", "staged taken", "from the heap", "null", "other"]
        .iter()
        .enumerate()
        .map(|(k, name)| format!("{name} {:.0}", ENTRY_WAYS[k].swap(0, Relaxed) as f64 / frames))
        .collect();
    tracing::info!(
        "host CPU in ms/frame: {} (summed {:.2}; nested kinds counted in both); table resolves per frame: {}; table entries per frame: {}",
        parts.join(", "),
        total as f64 / frames / 1_000_000.0,
        stands.join(", "),
        ways.join(", ")
    );
}
