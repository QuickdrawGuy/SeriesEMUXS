use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::Instant;

static PRESENTS: AtomicU64 = AtomicU64::new(0);
static BUSY: AtomicU32 = AtomicU32::new(u32::MAX);
static LAST_PRESENTS: AtomicU64 = AtomicU64::new(0);
static LAST_MS: AtomicU64 = AtomicU64::new(0);
static LAST_FPS_BITS: AtomicU32 = AtomicU32::new(u32::MAX);

fn epoch() -> Instant {
    static T0: OnceLock<Instant> = OnceLock::new();
    *T0.get_or_init(Instant::now)
}

pub fn pill_enabled() -> bool {
    true
}

pub fn set_pill_enabled(_on: bool) {}

pub fn stats_open() -> bool {
    false
}

pub fn set_stats_open(_on: bool) {}

pub fn toggle() {}

pub(crate) fn presented() {
    PRESENTS.fetch_add(1, Ordering::Relaxed);
}

pub(crate) fn second(busy_percent: f64, _copied_mb: f64) {
    BUSY.store((busy_percent as f32).to_bits(), Ordering::Relaxed);
}

pub(crate) fn frame() {
    let busy_bits = BUSY.load(Ordering::Relaxed);
    let gpu_busy = if busy_bits == u32::MAX {
        None
    } else {
        let v = f32::from_bits(busy_bits);
        v.is_finite().then_some(v)
    };

    let now_ms = epoch().elapsed().as_millis() as u64;
    let prev_ms = LAST_MS.load(Ordering::Relaxed);
    if prev_ms == 0 {
        LAST_MS.store(now_ms.max(1), Ordering::Relaxed);
        LAST_PRESENTS.store(PRESENTS.load(Ordering::Relaxed), Ordering::Relaxed);
    } else if now_ms.saturating_sub(prev_ms) >= 480
        && LAST_MS
            .compare_exchange(prev_ms, now_ms, Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
    {
        let cur_p = PRESENTS.load(Ordering::Relaxed);
        let prev_p = LAST_PRESENTS.swap(cur_p, Ordering::Relaxed);
        let dt_s = (now_ms - prev_ms) as f32 / 1000.0;
        if dt_s > 0.05 && cur_p > prev_p {
            let total_fps = (cur_p - prev_p) as f32 / dt_s;
            LAST_FPS_BITS.store(total_fps.to_bits(), Ordering::Relaxed);
        }
    }

    let fps_bits = LAST_FPS_BITS.load(Ordering::Relaxed);
    let presented_fps = if fps_bits == u32::MAX {
        None
    } else {
        let v = f32::from_bits(fps_bits);
        (v.is_finite() && v > 0.5).then_some(v)
    };

    super::Hud::on_frame(gpu_busy, presented_fps);
    if crate::System::DebugMode::is_enabled() {
        if let Some(host) = crate::Graphics::Host::host() {
            host.log_messages();
        }
        crate::System::DebugMode::on_frame_present(gpu_busy);
    }
}
