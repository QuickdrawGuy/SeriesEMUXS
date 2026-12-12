use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

static BACKGROUND_HINT: OnceLock<fn()> = OnceLock::new();
static HYBRID_FAST_CORES: AtomicUsize = AtomicUsize::new(0);

pub fn set_background_hint(hint: fn()) {
    let _ = BACKGROUND_HINT.set(hint);
}

#[inline]
pub fn hint_background() {
    if let Some(hint) = BACKGROUND_HINT.get() {
        hint();
    }
}

pub fn set_hybrid_fast_cores(count: usize) {
    HYBRID_FAST_CORES.store(count, Ordering::Relaxed);
}

#[inline]
pub fn hybrid_fast_cores() -> Option<usize> {
    let n = HYBRID_FAST_CORES.load(Ordering::Relaxed);
    (n > 0).then_some(n)
}
