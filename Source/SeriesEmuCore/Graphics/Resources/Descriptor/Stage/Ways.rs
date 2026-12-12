use std::cell::Cell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use super::Way;

const N: usize = Way::Outside as usize + 1;
static TOTAL: [AtomicU64; N] = [const { AtomicU64::new(0) }; N];

struct Local {
    counts: [Cell<u64>; N],
    adds: Cell<u32>,
}

thread_local! {
    static LOCAL: Local = const {
        Local {
            counts: [const { Cell::new(0) }; N],
            adds: Cell::new(0),
        }
    };
}

pub(crate) const TOGETHER: u32 = 256;

#[cold]
#[inline(never)]
fn flush_local(local: &Local) {
    local.adds.set(0);
    for (total, mine) in TOTAL.iter().zip(&local.counts) {
        let count = mine.replace(0);
        if count != 0 {
            total.fetch_add(count, Relaxed);
        }
    }
}

#[inline]
pub(crate) fn add(way: Way) {
    if !crate::Graphics::CardZones::times() {
        return;
    }
    LOCAL.with(|local| {
        let cell = &local.counts[way as usize];
        cell.set(cell.get() + 1);
        let adds = local.adds.get() + 1;
        if adds == TOGETHER {
            flush_local(local);
        } else {
            local.adds.set(adds);
        }
    });
}

fn text(seen: &Mutex<[u64; N]>, frames: f64) -> String {
    let denom = frames.max(1.0);
    let v: [f64; N] = {
        let mut seen = seen.lock().unwrap_or_else(|e| e.into_inner());
        std::array::from_fn(|i| {
            let now = TOTAL[i].load(Relaxed);
            let delta = now.wrapping_sub(seen[i]);
            seen[i] = now;
            delta as f64 / denom
        })
    };
    let at = |w: Way| v[w as usize];
    format!(
        "{:.0} of bytes of the fed heap, no view made (their records carry the bytes' place); made as views: {:.0} \
             typed, {:.0} unordered, {:.0} outside the fed heap",
        at(Way::Bytes),
        at(Way::Typed),
        at(Way::Unordered),
        at(Way::Outside),
    )
}

pub(crate) fn report(frames: f64) {
    static SEEN: Mutex<[u64; N]> = Mutex::new([0; N]);
    tracing::info!(
        "placed buffer views at app making, per frame over {frames:.0} frames: {}",
        text(&SEEN, frames)
    );
}
