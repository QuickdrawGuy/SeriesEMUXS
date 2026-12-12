use super::*;

pub(in crate::Graphics::Presentation::Frame::FgTelemetry) const EVERY_MS: u64 = 1_000;

pub struct Limit {
    pub(in crate::Graphics::Presentation::Frame::FgTelemetry) count: AtomicU64,
    pub(in crate::Graphics::Presentation::Frame::FgTelemetry) last_ms: AtomicU64,
}

impl Limit {
    pub const fn new() -> Self {
        Self {
            count: AtomicU64::new(0),
            last_ms: AtomicU64::new(0),
        }
    }

    pub fn note(&self, now_ms: u64) -> Option<u64> {
        self.count.fetch_add(1, Relaxed);
        let now = now_ms + 1;
        let last = self.last_ms.load(Relaxed);
        if last != 0 && now < last.saturating_add(EVERY_MS) {
            return None;
        }
        self.last_ms
            .compare_exchange(last, now, Relaxed, Relaxed)
            .ok()?;
        Some(self.count.swap(0, Relaxed))
    }
}

impl Default for Limit {
    fn default() -> Self {
        Self::new()
    }
}

pub(in crate::Graphics::Presentation::Frame::FgTelemetry) static UNTAGGED_LIMIT: Limit = Limit::new();

pub(in crate::Graphics::Presentation::Frame::FgTelemetry) static UNTAGGED_TOTAL: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Presentation::Frame::FgTelemetry) static ONE_SHOWN_LIMIT: Limit = Limit::new();

pub(in crate::Graphics::Presentation::Frame::FgTelemetry) static ONE_SHOWN_TOTAL: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Presentation::Frame::FgTelemetry) static SHORTFALL_LIMIT: Limit = Limit::new();

pub(in crate::Graphics::Presentation::Frame::FgTelemetry) static SKIPPED_GEN_TOTAL: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Presentation::Frame::FgTelemetry) static LAST_REASON: Mutex<Option<&'static str>> = Mutex::new(None);

pub(in crate::Graphics::Presentation::Frame::FgTelemetry) fn now_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

pub(in crate::Graphics::Presentation::Frame::FgTelemetry) fn note_reason(reason: &'static str) {
    *LAST_REASON.lock().unwrap_or_else(|e| e.into_inner()) = Some(reason);
}

pub fn last_drop_reason() -> Option<&'static str> {
    *LAST_REASON.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn totals() -> (u64, u64) {
    (ONE_SHOWN_TOTAL.load(Relaxed), UNTAGGED_TOTAL.load(Relaxed))
}

pub fn skipped_gen_total() -> u64 {
    SKIPPED_GEN_TOTAL.load(Relaxed)
}

pub const fn expected_shown(requested_times: u32, generate_max: u32) -> u32 {
    let req = if requested_times < 2 {
        2
    } else {
        requested_times
    };
    if generate_max > 0 {
        let cap = generate_max.saturating_add(1);
        let min = if req < cap { req } else { cap };
        if min < 2 { 2 } else { min }
    } else {
        req
    }
}

pub const fn classify_fg_loss(code: i32, shown: u32, expected: u32) -> (bool, u64) {
    let expected = if expected < 2 { 2 } else { expected };
    if code != 0 && code != 39 {
        return (true, (expected - 1) as u64);
    }
    if shown <= 1 {
        (true, (expected - 1) as u64)
    } else if shown < expected {
        (false, (expected - shown) as u64)
    } else {
        (false, 0)
    }
}

pub fn record_untagged(frame: u64, path: &'static str, why: &'static str) {
    note_reason(why);
    let total = UNTAGGED_TOTAL.fetch_add(1, Relaxed) + 1;
    if let Some(count) = UNTAGGED_LIMIT.note(now_ms()) {
        tracing::warn!(
            frame,
            path,
            why,
            count,
            total,
            "DLSS Frame Generation asked for a present without depth or motion vectors tagged (count: since the last such line)"
        );
    }
}

pub fn record_dropped_gen(frame: u64, count: u64, reason: &'static str) {
    if count == 0 {
        return;
    }
    note_reason(reason);
    let skipped_total = SKIPPED_GEN_TOTAL.fetch_add(count, Relaxed) + count;
    if let Some(burst) = SHORTFALL_LIMIT.note(now_ms()) {
        tracing::warn!(
            target: "crate::gfx::streamline::untagged",
            frame,
            reason,
            dropped = count,
            events = burst,
            skipped_total,
            skipped_gen = skipped_total,
            "DLSS Frame Generation: showed fewer generated frames than requested (skipped_total={skipped_total}, skipped_gen={skipped_total}, reason={reason})"
        );
    }
}

pub fn record_one_shown(frame: u64, path: &'static str, shown: u32) {
    note_reason("one_shown");
    let total = ONE_SHOWN_TOTAL.fetch_add(1, Relaxed) + 1;
    if let Some(count) = ONE_SHOWN_LIMIT.note(now_ms()) {
        let thread = std::thread::current();
        #[cfg(windows)]
        let tid = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
        #[cfg(not(windows))]
        let tid = 0u32;
        tracing::warn!(
            frame,
            path,
            shown,
            tid,
            thread = thread.name().unwrap_or("unnamed"),
            count,
            total,
            skipped_gen = skipped_gen_total(),
            "DLSS Frame Generation: a present with it on showed no generated frame (count: since the last such line)"
        );
    }
}

pub fn record_loss(frame: u64, path: &'static str, code: i32, shown: u32, expected: u32) {
    let (full_drop, skipped) = classify_fg_loss(code, shown, expected);
    if skipped == 0 {
        return;
    }
    let reason = if code == 39 {
        "vram_warn"
    } else if code != 0 {
        "state_error"
    } else if full_drop {
        "full_drop"
    } else {
        "mfg_shortfall"
    };
    note_reason(reason);
    let skipped_total = SKIPPED_GEN_TOTAL.fetch_add(skipped, Relaxed) + skipped;
    if full_drop {
        record_one_shown(frame, path, if code == 0 || code == 39 { shown } else { 0 });
    } else if let Some(count) = SHORTFALL_LIMIT.note(now_ms()) {
        tracing::warn!(
            frame,
            path,
            code,
            shown,
            expected,
            reason,
            count,
            skipped_gen = skipped_total,
            "DLSS Frame Generation: a present with it on showed fewer generated frames than requested (count: since the last such line)"
        );
    }
}

pub fn log_summary(
    on: u64,
    off: u64,
    shown: u64,
    status: u32,
    reflex_on: bool,
    pcl_on: bool,
    extra: &str,
) {
    let (drops_total, untagged_total) = totals();
    let skipped_gen = skipped_gen_total();
    tracing::info!(
        "DLSS Frame Generation: {on} presents with it on, {off} off, {shown} frames shown by it (status {status:#x}, drops_total={drops_total}, untagged={untagged_total}, reflex={reflex_on}, pcl={pcl_on}, skipped_gen={skipped_gen}){extra}"
    );
}

pub const RESCUE_COUNT: usize = 4;

pub const RESCUE_WINDOW_MS: u64 = 60_000;

pub const RESCUE_EVERY_MS: u64 = 30_000;

pub const RESCUE_TAG_AGE_MS: u64 = 1_000;

pub const RESCUE_OFF_FIRST_MS: u64 = 500;

pub const RESCUE_OFF_SECOND_MS: u64 = 2_000;

pub const RESCUE_WATCH_MS: u64 = 10_000;

pub struct RescueSwitches {
    pub on: bool,
    pub at_ms: Option<u64>,
    pub at_long_ms: Option<u64>,
}

impl RescueSwitches {
    pub const fn any(&self) -> bool {
        self.on || self.at_ms.is_some() || self.at_long_ms.is_some()
    }
}

pub(in crate::Graphics::Presentation::Frame::FgTelemetry) fn seconds_env(option: Option<crate::System::LaunchOptions::LaunchOption>) -> Option<u64> {
    option
        .and_then(crate::System::LaunchOptions::Get)
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|s| s.is_finite() && *s >= 0.0)
        .map(|s| (s * 1000.0) as u64)
}

pub fn rescue_switches() -> &'static RescueSwitches {
    static SWITCHES: OnceLock<RescueSwitches> = OnceLock::new();
    SWITCHES.get_or_init(|| {
        let on = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            
            .is_ok_and(|v| v.trim() == "1");
        let at_ms = seconds_env(None);
        let at_long_ms = seconds_env(None);
        let s = |ms: Option<u64>| ms.map(|ms| ms as f64 / 1000.0);
        tracing::info!(
            on,
            at_s = s(at_ms),
            at_long_s = s(at_long_ms),
            count = RESCUE_COUNT,
            window_s = RESCUE_WINDOW_MS / 1000,
            every_s = RESCUE_EVERY_MS / 1000,
            first_off_s = RESCUE_OFF_FIRST_MS as f64 / 1000.0,
            second_off_s = RESCUE_OFF_SECOND_MS as f64 / 1000.0,
            watch_s = RESCUE_WATCH_MS / 1000,
            "frame generation rescue: off for a moment and on again when presents keep showing one frame with a missing tag"
        );
        RescueSwitches { on, at_ms, at_long_ms }
    })
}

pub(in crate::Graphics::Presentation::Frame::FgTelemetry) static TAG_MISSES: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Presentation::Frame::FgTelemetry) static TAG_MISSED_MS: AtomicU64 = AtomicU64::new(0);

pub fn note_tag_error(text: &str) {
    if rescue_switches().any() && text.contains("Failed to find global tag") {
        TAG_MISSED_MS.store(crate::Graphics::Host::now_ms(), Relaxed);
        TAG_MISSES.fetch_add(1, Relaxed);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RescueWhy {
    Kept { count: usize, span_ms: u64 },
    CameBack { after_ms: u64 },
    Forced { after_ms: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RescuePhase {
    #[default]
    Idle,
    Off {
        attempt: u8,
        began_ms: u64,
        until_ms: u64,
    },
    Back {
        attempt: u8,
    },
    Watch {
        attempt: u8,
        on_ms: u64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RescueStep {
    Began {
        attempt: u8,
        off_ms: u64,
        why: RescueWhy,
    },
    OffOver {
        attempt: u8,
        held_ms: u64,
    },
    CameBack {
        attempt: u8,
        after_ms: u64,
    },
    StayedAway {
        attempt: u8,
    },
}

#[derive(Default)]
pub struct Rescue {
    pub(in crate::Graphics::Presentation::Frame::FgTelemetry) seen: Vec<u64>,
    pub(in crate::Graphics::Presentation::Frame::FgTelemetry) tags_taken: u64,
    pub(in crate::Graphics::Presentation::Frame::FgTelemetry) short_ms: Option<u64>,
    pub(in crate::Graphics::Presentation::Frame::FgTelemetry) cycle_ms: Option<u64>,
    pub(in crate::Graphics::Presentation::Frame::FgTelemetry) world_ms: Option<u64>,
    pub(in crate::Graphics::Presentation::Frame::FgTelemetry) forced_done: bool,
    pub(in crate::Graphics::Presentation::Frame::FgTelemetry) forced_long_done: bool,
    pub phase: RescuePhase,
}

impl Rescue {
    pub const fn new() -> Self {
        Self {
            seen: Vec::new(),
            tags_taken: 0,
            short_ms: None,
            cycle_ms: None,
            world_ms: None,
            forced_done: false,
            forced_long_done: false,
            phase: RescuePhase::Idle,
        }
    }

    pub fn switched(&mut self, on: bool, now: impl FnOnce() -> u64) {
        self.seen.clear();
        self.short_ms = None;
        if on && let RescuePhase::Back { attempt } = self.phase {
            self.phase = RescuePhase::Watch {
                attempt,
                on_ms: now(),
            };
        }
    }

    pub(in crate::Graphics::Presentation::Frame::FgTelemetry) fn begin(&mut self, now_ms: u64, attempt: u8, why: RescueWhy) -> RescueStep {
        let off_ms = if attempt == 1 {
            RESCUE_OFF_FIRST_MS
        } else {
            RESCUE_OFF_SECOND_MS
        };
        if attempt == 1 || matches!(why, RescueWhy::Forced { .. }) {
            self.cycle_ms = Some(now_ms);
        }
        self.seen.clear();
        self.short_ms = None;
        self.phase = RescuePhase::Off {
            attempt,
            began_ms: now_ms,
            until_ms: now_ms + off_ms,
        };
        RescueStep::Began {
            attempt,
            off_ms,
            why,
        }
    }

    pub fn hold(&mut self, now_ms: u64) -> (bool, Option<RescueStep>) {
        let RescuePhase::Off {
            attempt,
            began_ms,
            until_ms,
        } = self.phase
        else {
            return (false, None);
        };
        if now_ms < until_ms {
            return (true, None);
        }
        self.phase = RescuePhase::Back { attempt };
        (
            false,
            Some(RescueStep::OffOver {
                attempt,
                held_ms: now_ms - began_ms,
            }),
        )
    }

    pub fn note(&mut self, now_ms: u64, short: bool, tag_missed: bool) -> Option<RescueStep> {
        if !(short && tag_missed) || self.phase != RescuePhase::Idle {
            return None;
        }
        self.seen.push(now_ms);
        self.seen
            .retain(|&t| now_ms.saturating_sub(t) < RESCUE_WINDOW_MS);
        if self.seen.len() < RESCUE_COUNT
            || self
                .cycle_ms
                .is_some_and(|c| now_ms.saturating_sub(c) < RESCUE_EVERY_MS)
        {
            return None;
        }
        let why = RescueWhy::Kept {
            count: self.seen.len(),
            span_ms: now_ms.saturating_sub(self.seen[0]),
        };
        Some(self.begin(now_ms, 1, why))
    }

    pub fn forced(
        &mut self,
        now_ms: u64,
        at_ms: Option<u64>,
        at_long_ms: Option<u64>,
    ) -> Option<RescueStep> {
        let world = *self.world_ms.get_or_insert(now_ms);
        if matches!(
            self.phase,
            RescuePhase::Off { .. } | RescuePhase::Back { .. }
        ) {
            return None;
        }
        let after_ms = now_ms.saturating_sub(world);
        let due = |at: Option<u64>, done: bool| !done && at.is_some_and(|at| after_ms >= at);
        if due(at_ms, self.forced_done) {
            self.forced_done = true;
            return Some(self.begin(now_ms, 1, RescueWhy::Forced { after_ms }));
        }
        if due(at_long_ms, self.forced_long_done) {
            self.forced_long_done = true;
            return Some(self.begin(now_ms, 2, RescueWhy::Forced { after_ms }));
        }
        None
    }

    pub fn watch(&mut self, now_ms: u64, missed_ms: u64) -> Vec<RescueStep> {
        let (attempt, on_ms) = match self.phase {
            RescuePhase::Watch { attempt, on_ms } => (attempt, on_ms),
            RescuePhase::Back { attempt } => {
                self.phase = RescuePhase::Watch {
                    attempt,
                    on_ms: now_ms,
                };
                return Vec::new();
            }
            _ => return Vec::new(),
        };
        if missed_ms >= on_ms && missed_ms > 0 && missed_ms - on_ms <= RESCUE_WATCH_MS {
            let after_ms = missed_ms - on_ms;
            let came = RescueStep::CameBack { attempt, after_ms };
            if attempt == 1 {
                return vec![
                    came,
                    self.begin(now_ms, 2, RescueWhy::CameBack { after_ms }),
                ];
            }
            self.phase = RescuePhase::Idle;
            return vec![came];
        }
        if now_ms.saturating_sub(on_ms) > RESCUE_WATCH_MS {
            self.phase = RescuePhase::Idle;
            return vec![RescueStep::StayedAway { attempt }];
        }
        Vec::new()
    }

    pub fn paired(
        &mut self,
        now_ms: u64,
        short_now: bool,
        misses: u64,
        missed_ms: u64,
    ) -> (bool, bool) {
        if short_now {
            self.short_ms = Some(now_ms);
        }
        let short = self
            .short_ms
            .is_some_and(|s| now_ms.saturating_sub(s) <= RESCUE_TAG_AGE_MS);
        let tag_missed =
            misses != self.tags_taken && now_ms.saturating_sub(missed_ms) <= RESCUE_TAG_AGE_MS;
        if short && tag_missed {
            self.tags_taken = misses;
            self.short_ms = None;
        }
        (short, tag_missed)
    }

    pub fn holding(&mut self, frame: u32) -> bool {
        if !matches!(self.phase, RescuePhase::Off { .. }) {
            return false;
        }
        let (held, step) = self.hold(crate::Graphics::Host::now_ms());
        if let Some(step) = step {
            log_rescue_step(frame, step);
        }
        held
    }

    pub fn switched_now(&mut self, on: bool) {
        self.switched(on, crate::Graphics::Host::now_ms);
    }

    pub fn after_present(&mut self, frame: u32, shown: u32, asked: u32) {
        let switches = rescue_switches();
        if !switches.any() {
            return;
        }
        let now = crate::Graphics::Host::now_ms();
        let mut steps: Vec<RescueStep> = self
            .forced(now, switches.at_ms, switches.at_long_ms)
            .into_iter()
            .collect();
        if steps.is_empty() {
            steps = self.watch(now, TAG_MISSED_MS.load(Relaxed));
        }
        if steps.is_empty() && switches.on && self.phase == RescuePhase::Idle {
            let (short, tag_missed) = self.paired(
                now,
                shown < asked,
                TAG_MISSES.load(Relaxed),
                TAG_MISSED_MS.load(Relaxed),
            );
            steps.extend(self.note(now, short, tag_missed));
        }
        for step in steps {
            log_rescue_step(frame, step);
        }
    }
}

pub fn needs_after_present(shown: u32, asked: u32) -> bool {
    let s = rescue_switches();
    if !s.any() {
        return false;
    }
    s.at_ms.is_some()
        || s.at_long_ms.is_some()
        || shown < asked
        || TAG_MISSES.load(Relaxed) != 0
}
