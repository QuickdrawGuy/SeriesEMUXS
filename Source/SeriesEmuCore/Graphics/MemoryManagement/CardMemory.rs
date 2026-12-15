use std::fmt::Write as _;
use std::sync::atomic::{
    AtomicBool, AtomicU8, AtomicU64,
    Ordering::{Acquire, Relaxed, Release, SeqCst},
    fence,
};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::Graphics::HostMemory::Pool;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub(crate) enum Class {
    Cache = 0,
    Placeable,
    TitleDemand,
    Required,
}

pub(crate) const CLASSES: [(Class, &str); 4] = [
    (Class::Cache, "cache"),
    (Class::Placeable, "placeable"),
    (Class::TitleDemand, "app streaming"),
    (Class::Required, "required"),
];

#[inline(always)]
pub(crate) fn class(pool: Pool) -> Class {
    match pool {
        Pool::Streamed | Pool::Geometry => Class::TitleDemand,
        Pool::Copies | Pool::Bind => Class::Placeable,
        Pool::Textures
        | Pool::FedHeap
        | Pool::RayTracing
        | Pool::FrameGen
        | Pool::Sharpen
        | Pool::Upload
        | Pool::ReadBack
        | Pool::Diagnostics
        | Pool::AliasPool => Class::Required,
    }
}

static ASKED: AtomicU64 = AtomicU64::new(0);

pub fn ask(budget: Option<u64>) {
    ASKED.store(budget.unwrap_or(0), Relaxed);
    if let Some(b) = budget {
        tracing::info!(
            "card memory: budget {} MB (--card-budget); the lower of it and the system's holds",
            b >> 20
        );
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Figures {
    pub(crate) budget: u64,
    pub(crate) system: u64,
    pub(crate) used: u64,
}

impl Figures {
    #[inline]
    pub(crate) fn target(&self) -> u64 {
        let extra_headroom = fg_headroom_for(crate::Graphics::DlssFrameGen::generated_each())
            .saturating_add(hw_rt_headroom());
        target_for(
            self.budget,
            margin_least(),
            small_card_overhead_for(self.budget),
            extra_headroom,
            shared_or_commit_tight(),
        )
    }

    #[inline]
    pub(crate) fn reserve(&self) -> u64 {
        (self.budget >> 4).clamp(RESERVE_LEAST, RESERVE_MOST)
    }
}

/// Cards with less memory than this for the process (8 GB cards report about 7 GB) keep
/// [`SMALL_CARD_OVERHEAD_DEFAULT_MB`] free for the desktop, other programs and the driver:
/// past what the card has, Windows moves memory out to shared memory and frames dip.
const SMALL_CARD_BUDGET: u64 = 9216 << 20;
const SMALL_CARD_OVERHEAD_DEFAULT_MB: u64 = 1536;
/// Card memory given up more while shared memory or the commit is tight, or the process
/// is past its budget.
const TIGHT_TRIM_EXTRA: u64 = 768 << 20;

const SHARED_TIGHT_NUM: u64 = 70;
const SHARED_TIGHT_DEN: u64 = 100;
const COMMIT_TIGHT_BYTES: u64 = 3 << 30;

const PRESSURE_CHECK_INTERVAL: Duration = Duration::from_millis(500);
const STEADY_WINDOW: usize = 32;
const STEADY_SHIFT: u32 = STEADY_WINDOW.trailing_zeros();

struct BudgetSmoother {
    samples: [u64; STEADY_WINDOW],
    len: usize,
    next: usize,
    sum: u128,
}

impl BudgetSmoother {
    const fn new() -> Self {
        Self {
            samples: [0; STEADY_WINDOW],
            len: 0,
            next: 0,
            sum: 0,
        }
    }

    #[inline]
    fn average(&self) -> u64 {
        if self.len == STEADY_WINDOW {
            (self.sum >> STEADY_SHIFT) as u64
        } else if self.len == 0 {
            0
        } else {
            (self.sum / self.len as u128) as u64
        }
    }

    fn push(&mut self, sample: u64) -> u64 {
        if sample == 0 {
            return self.average();
        }
        let slot = &mut self.samples[self.next];
        if self.len < STEADY_WINDOW {
            *slot = sample;
            self.sum += u128::from(sample);
            self.len += 1;
        } else {
            self.sum = self.sum - u128::from(*slot) + u128::from(sample);
            *slot = sample;
        }
        self.next = (self.next + 1) & (STEADY_WINDOW - 1);
        self.average()
    }
}

#[inline(always)]
fn small_card_overhead_for(budget: u64) -> u64 {
    const TINY_VRAM: u64 = 4608 << 20;
    const SIX_GB_VRAM: u64 = 6656 << 20;
    let base = small_card_overhead();
    if budget > 0 && budget <= TINY_VRAM {
        base.min(512 << 20)
    } else if budget > 0 && budget <= SIX_GB_VRAM {
        base.min(768 << 20)
    } else {
        base
    }
}

#[inline(always)]
fn small_card_overhead() -> u64 {
    static OVERHEAD: OnceLock<u64> = OnceLock::new();
    *OVERHEAD.get_or_init(init_small_card_overhead)
}

#[cold]
#[inline(never)]
fn init_small_card_overhead() -> u64 {
    let raw = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .or_else(|| {
            Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
                .ok()
                .filter(|v| !v.trim().is_empty())
        });
    match raw.as_deref().and_then(|v| v.trim().parse::<u64>().ok()) {
        Some(mb) => {
            let bytes = mb.min(2048) << 20;
            tracing::info!("card memory: small-card headroom {} MB", bytes >> 20);
            bytes
        }
        None => SMALL_CARD_OVERHEAD_DEFAULT_MB << 20,
    }
}

#[inline]
fn fg_headroom_for(generated_each: u32) -> u64 {
    if generated_each == 0 {
        return 0;
    }
    let extra = u64::from(generated_each.saturating_sub(1)) << 27;
    ((512 << 20) + extra).min(1024 << 20)
}

#[inline]
fn hw_rt_headroom() -> u64 {
    if crate::ShaderIr::Emit::hw_rt() {
        256 << 20
    } else {
        0
    }
}

#[inline]
fn target_for(
    budget: u64,
    margin_floor: u64,
    small_overhead: u64,
    fg_headroom: u64,
    tight: bool,
) -> u64 {
    if budget == 0 {
        return 0;
    }
    let base_margin = (budget >> 4).max(margin_floor);
    let full = budget.saturating_sub(base_margin);
    let target = if budget < SMALL_CARD_BUDGET {
        const TINY_VRAM: u64 = 4608 << 20;
        let scaled_overhead = if budget <= TINY_VRAM {
            small_overhead.min(512 << 20)
        } else {
            small_overhead
        };
        let small_card_target = if scaled_overhead > 0 {
            budget.saturating_sub(scaled_overhead).min(full)
        } else {
            full
        };
        let combined = if fg_headroom > 0 {
            small_card_target.min(full.saturating_sub(fg_headroom))
        } else {
            small_card_target
        };
        let floor = (budget >> 1).max(1024 << 20).min(budget);
        combined.max(floor)
    } else {
        full
    };
    if tight {
        let floor = (budget >> 1).min(target);
        target.saturating_sub(TIGHT_TRIM_EXTRA).max(floor)
    } else {
        target
    }
}

#[inline]
fn place_limit_for(
    f: Figures,
    margin_floor: u64,
    small_overhead: u64,
    fg_headroom: u64,
    tight: bool,
) -> u64 {
    if f.budget < SMALL_CARD_BUDGET {
        let target = target_for(f.budget, margin_floor, small_overhead, fg_headroom, false);
        if tight {
            target
        } else {
            target.saturating_sub(f.reserve() >> 1)
        }
    } else {
        (f.budget / 10) * 8
    }
}

#[inline]
fn is_shared_or_commit_tight(
    shared_budget: u64,
    shared_used: u64,
    avail_page_file: Option<u64>,
) -> bool {
    let shared_tight = shared_budget > 0
        && u128::from(shared_used) * u128::from(SHARED_TIGHT_DEN)
            >= u128::from(shared_budget) * u128::from(SHARED_TIGHT_NUM);
    let commit_tight = avail_page_file.is_some_and(|avail| avail < COMMIT_TIGHT_BYTES);
    shared_tight || commit_tight
}

fn query_avail_page_file() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: zero-initialized Win32 struct with `dwLength` set before the call.
    let mut ms: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    ms.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    // SAFETY: valid initialized output buffer pointer.
    (unsafe { GlobalMemoryStatusEx(&mut ms) } != 0).then_some(ms.ullAvailPageFile)
}

static TIGHT: AtomicBool = AtomicBool::new(false);

#[inline(always)]
pub(crate) fn shared_or_commit_tight() -> bool {
    TIGHT.load(Relaxed)
}

const MARGIN_LEAST: u64 = 256 << 20;

#[inline(always)]
fn margin_least() -> u64 {
    static MARGIN: OnceLock<u64> = OnceLock::new();
    *MARGIN.get_or_init(init_margin_least)
}

#[cold]
#[inline(never)]
fn init_margin_least() -> u64 {
    match Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
    {
        Some(mb) => {
            let bytes = mb.min(4096) << 20;
            tracing::info!("card memory: margin floor {} MB", bytes >> 20);
            bytes
        }
        None => MARGIN_LEAST,
    }
}

const RESERVE_LEAST: u64 = 256 << 20;
const RESERVE_MOST: u64 = 1 << 30;
const HELD: Duration = Duration::from_millis(50);
const HELD_NS: u64 = HELD.as_nanos() as u64;

#[inline]
fn epoch() -> Instant {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    *EPOCH.get_or_init(Instant::now)
}

#[inline]
fn instant_to_ns(now: Instant) -> u64 {
    now.saturating_duration_since(epoch()).as_nanos() as u64
}

/// Lock-free, cache-line isolated snapshot mirroring the latest `LOOK` refresh so
/// hot per-draw/per-placement reads avoid mutex contention and dirtying shared lines.
#[repr(align(64))]
struct Snapshot {
    seq: AtomicU64,
    frame: AtomicU64,
    at_ns: AtomicU64,
    has_figures: AtomicBool,
    budget: AtomicU64,
    system: AtomicU64,
    used: AtomicU64,
    heaps: AtomicU64,
}

impl Snapshot {
    const fn empty() -> Self {
        Self {
            seq: AtomicU64::new(0),
            frame: AtomicU64::new(0),
            at_ns: AtomicU64::new(0),
            has_figures: AtomicBool::new(false),
            budget: AtomicU64::new(0),
            system: AtomicU64::new(0),
            used: AtomicU64::new(0),
            heaps: AtomicU64::new(0),
        }
    }

    #[inline]
    fn try_read(&self, frame: u64) -> Option<(Option<Figures>, u64)> {
        let s1 = self.seq.load(Acquire);
        if s1 == 0 || (s1 & 1) != 0 {
            return None;
        }
        if self.frame.load(Relaxed) != frame {
            return None;
        }
        let at_ns = self.at_ns.load(Relaxed);
        let has_figures = self.has_figures.load(Relaxed);
        let budget = self.budget.load(Relaxed);
        let system = self.system.load(Relaxed);
        let used = self.used.load(Relaxed);
        let heaps = self.heaps.load(Relaxed);
        fence(SeqCst);
        if self.seq.load(Relaxed) != s1 {
            return None;
        }
        if instant_to_ns(Instant::now()).saturating_sub(at_ns) >= HELD_NS {
            return None;
        }
        let figures = has_figures.then_some(Figures {
            budget,
            system,
            used,
        });
        Some((figures, heaps))
    }

    fn publish(&self, frame: u64, at_ns: u64, figures: Option<Figures>, heaps: u64) {
        let s = self.seq.load(Relaxed);
        self.seq.store(s.wrapping_add(1), Relaxed);
        fence(SeqCst);
        self.frame.store(frame, Relaxed);
        self.at_ns.store(at_ns, Relaxed);
        if let Some(f) = figures {
            self.has_figures.store(true, Relaxed);
            self.budget.store(f.budget, Relaxed);
            self.system.store(f.system, Relaxed);
            self.used.store(f.used, Relaxed);
        } else {
            self.has_figures.store(false, Relaxed);
        }
        self.heaps.store(heaps, Relaxed);
        self.seq.store(s.wrapping_add(2), Release);
    }
}

static SNAPSHOT: Snapshot = Snapshot::empty();

struct Look {
    frame: u64,
    at: Option<Instant>,
    figures: Option<Figures>,
    heaps: u64,
    smoother: BudgetSmoother,
    avail_page_file: Option<u64>,
    pressure_checked: Option<Instant>,
}

static LOOK: Mutex<Look> = Mutex::new(Look {
    frame: 0,
    at: None,
    figures: None,
    heaps: 0,
    smoother: BudgetSmoother::new(),
    avail_page_file: None,
    pressure_checked: None,
});

#[inline]
fn look() -> (Option<Figures>, u64) {
    let frame = crate::Graphics::Frame::current();
    if let Some(cached) = SNAPSHOT.try_read(frame) {
        return cached;
    }
    look_slow(frame)
}

#[cold]
#[inline(never)]
fn look_slow(frame: u64) -> (Option<Figures>, u64) {
    let mut l = LOOK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if l.at
        .is_some_and(|at| l.frame == frame && at.elapsed() < HELD)
    {
        return (l.figures, l.heaps);
    }
    let _zone = crate::Profiling::zone!("cardmem: look");
    let asked = ASKED.load(Relaxed);
    let now = Instant::now();
    if l.pressure_checked
        .is_none_or(|at| now.saturating_duration_since(at) >= PRESSURE_CHECK_INTERVAL)
    {
        l.avail_page_file = query_avail_page_file();
        l.pressure_checked = Some(now);
    }
    let raw = crate::Graphics::Host::host().and_then(|h| h.video_memory());
    let (shared_budget, shared_used) = match raw {
        Some([raw_system, used, sb, su]) => {
            let system = l.smoother.push(raw_system);
            l.figures = Some(Figures {
                budget: if asked == 0 {
                    system
                } else {
                    system.min(asked)
                },
                system,
                used,
            });
            (sb, su)
        }
        None => {
            l.figures = None;
            (0, 0)
        }
    };
    // Past the budget, Windows has started moving card memory out to shared memory.
    let over_budget = l.figures.is_some_and(|f| f.used > f.budget);
    let tight = over_budget || is_shared_or_commit_tight(shared_budget, shared_used, l.avail_page_file);
    if tight != TIGHT.load(Relaxed) {
        TIGHT.store(tight, Relaxed);
        log_pressure_transition(tight, shared_used, shared_budget, l.avail_page_file);
    }
    l.heaps = crate::Graphics::TextureHeap::bytes().map_or(0, |[heaps, _]| heaps);
    PLACED_SINCE.store(0, Relaxed);
    (l.frame, l.at) = (frame, Some(now));
    SNAPSHOT.publish(frame, instant_to_ns(now), l.figures, l.heaps);
    add(LOOKS, 1);
    if l.figures.is_some_and(|f| f.used > f.target()) {
        add(LOOKS_OVER, 1);
    }
    (l.figures, l.heaps)
}

#[cold]
#[inline(never)]
fn log_pressure_transition(
    tight: bool,
    shared_used: u64,
    shared_budget: u64,
    avail_page_file: Option<u64>,
) {
    if tight {
        tracing::warn!(
            shared_used_mb = shared_used >> 20,
            shared_budget_mb = shared_budget >> 20,
            avail_commit_mb = avail_page_file.unwrap_or(0) >> 20,
            "card memory: shared GPU or OS commit tight; tightening VRAM trims before 0x8007000E"
        );
    } else {
        tracing::info!(
            shared_used_mb = shared_used >> 20,
            shared_budget_mb = shared_budget >> 20,
            avail_commit_mb = avail_page_file.unwrap_or(0) >> 20,
            "card memory: shared GPU and OS commit pressure cleared"
        );
    }
}

#[inline]
pub(crate) fn figures() -> Option<Figures> {
    look().0
}

static TEXTURE_DROP: AtomicU64 = AtomicU64::new(0);
static TEXTURE_DROP_PLACED: AtomicBool = AtomicBool::new(false);

pub fn ask_texture_drop(levels: u32) {
    let levels = levels.min(MOST_TEXTURE_DROP);
    if TEXTURE_DROP.swap(u64::from(levels), Relaxed) != u64::from(levels) {
        tracing::info!("card memory: streamed textures {levels} levels below app choice");
    }
}

const MOST_TEXTURE_DROP: u32 = 2;

#[inline(always)]
pub fn texture_drop() -> u32 {
    TEXTURE_DROP.load(Relaxed) as u32
}

#[inline]
pub fn texture_drop_placed() {
    if !TEXTURE_DROP_PLACED.load(Relaxed) {
        TEXTURE_DROP_PLACED.store(true, Relaxed);
    }
}

pub fn texture_drop_status() -> String {
    if TEXTURE_DROP_PLACED.load(Relaxed) {
        String::new()
    } else {
        crate::System::I18n::text("status.texture_drop_inactive").to_owned()
    }
}

#[inline]
pub(crate) fn may_grow(bytes: u64) -> bool {
    let (Some(f), at_look) = look() else {
        return true;
    };
    let grown = crate::Graphics::TextureHeap::bytes()
        .map_or(0, |[heaps, _]| heaps.saturating_sub(at_look));
    f.used.saturating_add(grown).saturating_add(bytes) <= f.target()
}

#[inline]
pub(crate) fn may_place(bytes: u64) -> bool {
    let Some(f) = figures() else { return true };
    let extra_headroom = fg_headroom_for(crate::Graphics::DlssFrameGen::generated_each())
        .saturating_add(hw_rt_headroom());
    let limit = place_limit_for(
        f,
        margin_least(),
        small_card_overhead_for(f.budget),
        extra_headroom,
        shared_or_commit_tight(),
    );
    let may = f
        .used
        .saturating_add(PLACED_SINCE.load(Relaxed))
        .saturating_add(bytes)
        <= limit;
    if may && bytes != 0 {
        PLACED_SINCE.fetch_add(bytes, Relaxed);
    }
    may
}

/// 0 = undecided, 1 = disabled, 2 = enabled.
static SHARE_POOL_STATE: AtomicU8 = AtomicU8::new(0);

#[inline(always)]
pub(crate) fn share_pool() -> bool {
    match SHARE_POOL_STATE.load(Relaxed) {
        2 => true,
        1 => false,
        _ => resolve_share_pool(),
    }
}

#[cold]
#[inline(never)]
fn resolve_share_pool() -> bool {
    static ASKED: OnceLock<Option<bool>> = OnceLock::new();
    let asked = *ASKED.get_or_init(|| {
        let raw = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            .ok()
            .filter(|v| !v.trim().is_empty())
            .or_else(|| {
                Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
                    .ok()
                    .filter(|v| !v.trim().is_empty())
            });
        match raw.as_deref().map(str::trim) {
            Some("1") => Some(true),
            Some("0") => Some(false),
            _ => None,
        }
    });

    let resolved = match asked {
        Some(v) => v,
        None => {
            let Some(f) = figures() else {
                return false;
            };
            f.budget < SHARE_UNDER
        }
    };

    let code = if resolved { 2 } else { 1 };
    match SHARE_POOL_STATE.compare_exchange(0, code, Relaxed, Relaxed) {
        Ok(_) => resolved,
        Err(existing) => existing == 2,
    }
}

const SHARE_UNDER: u64 = 10 << 30;

static PLACED_SINCE: AtomicU64 = AtomicU64::new(0);

const LOOKS: usize = 0;
const LOOKS_OVER: usize = 1;

pub(crate) const KEPT_DROPPED: usize = 2;
pub(crate) const KEPT_DROPPED_BYTES: usize = 3;

pub(crate) const PAST_TARGET: usize = 4;
pub(crate) const OWN_HEAP: usize = 5;

pub(crate) const PLACED: usize = 6;
pub(crate) const PLACED_SMALL: usize = 7;
pub(crate) const PLACED_SMALL_SAVED: usize = 8;
const COUNTS: usize = 9;

static COUNT: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];

#[inline(always)]
pub(crate) fn add(what: usize, n: u64) {
    COUNT[what].fetch_add(n, Relaxed);
}

pub(crate) fn line(a: &crate::Graphics::HostMemory::Account, kept: u64) -> String {
    let c: [u64; COUNTS] = std::array::from_fn(|i| COUNT[i].swap(0, Relaxed));
    let mb = |b: u64| b >> 20;
    let Some(f) = figures() else {
        return "; the card's budget: the system reports no figures, so nothing is bounded"
            .to_owned();
    };
    let mut by = [0u64; CLASSES.len()];
    for (pool, bytes) in a.largest(crate::Graphics::HostMemory::Place::Card) {
        by[class(pool) as usize] += bytes;
    }

    let kept = kept.min(by[Class::TitleDemand as usize]);
    by[Class::TitleDemand as usize] -= kept;
    by[Class::Cache as usize] += kept + a.free[crate::Graphics::HostMemory::Place::Card as usize];
    let named: u64 = by.iter().sum();
    by[Class::Required as usize] += f.used.saturating_sub(named);

    let target = f.target();
    let mut out = String::with_capacity(384);
    let _ = write!(
        out,
        "; the card's budget: target {} of a budget of {}{}, the use {} it by {}; by class: ",
        mb(target),
        mb(f.budget),
        if f.budget < f.system {
            " (--card-budget)"
        } else {
            ""
        },
        if f.used > target { "over" } else { "under" },
        mb(f.used.abs_diff(target)),
    );
    for (idx, &(c_kind, name)) in CLASSES.iter().enumerate() {
        if idx != 0 {
            out.push_str(", ");
        }
        let _ = write!(out, "{name} {}", mb(by[c_kind as usize]));
    }
    out.push_str(" (what no pool names is with the required)");
    if let Some([blocks, pooled, all]) = crate::Graphics::TextureHeap::blocks() {
        let _ = write!(
            out,
            "; the streamed textures' heaps: {blocks} of {} MB, {} MB in heaps of one texture",
            mb(crate::Graphics::TextureHeap::BLOCK),
            mb(all.saturating_sub(pooled)),
        );
    }
    let _ = write!(
        out,
        "; since the last line: {} of {} looks over the target, {} kept textures dropped for \
         it ({} MB), {} textures placed in a heap made past it, {} given a heap of their own; of {} streamed textures \
         placed {} on 4 KiB, {} MB less than at 64 KiB",
        c[LOOKS_OVER],
        c[LOOKS],
        c[KEPT_DROPPED],
        mb(c[KEPT_DROPPED_BYTES]),
        c[PAST_TARGET],
        c[OWN_HEAP],
        c[PLACED],
        c[PLACED_SMALL],
        mb(c[PLACED_SMALL_SAVED]),
    );
    out
}

#[cfg(test)]
mod Tests;