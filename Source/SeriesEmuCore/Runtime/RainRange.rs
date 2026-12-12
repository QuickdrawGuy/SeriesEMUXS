use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use crate::Title::Hooks::RainHeightRange;

static TABLE: OnceLock<&'static RainHeightRange> = OnceLock::new();

static RANGE: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];

pub fn hooked(table: &'static RainHeightRange) {
    if TABLE.set(table).is_ok() {
    }
}

pub unsafe fn prepared(phase: usize) {
    let Some(table) = TABLE.get() else { return };
    // SAFETY: two floats of the phase object (the caller); read as bits.
    let pair = unsafe { ((phase + table.range_at) as *const [u32; 2]).read_unaligned() };
    RANGE[0].store(pair[0], Relaxed);
    RANGE[1].store(pair[1], Relaxed);
}

pub fn read() -> usize {
    let range_at = TABLE.get().map_or(0, |t| t.range_at);
    (RANGE.as_ptr() as usize).wrapping_sub(range_at)
}

