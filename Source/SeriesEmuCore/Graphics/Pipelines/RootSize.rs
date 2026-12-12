use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

static HOOKED: AtomicBool = AtomicBool::new(false);



thread_local! {

    static SET: [Cell<(u64, u64, u64)>; 2] = const { [Cell::new((0, 0, 0)), Cell::new((0, 0, 0))] };
}




pub fn hooked() {
    HOOKED.store(true, Relaxed);
}


pub fn learned(compute: bool, address: u64, size: u64) {
    if address == 0 {
        return;
    }
    let frame = crate::Graphics::Frame::current();
    let before = SET.with(|set| set[usize::from(compute)].replace((address, size, frame)));
    let _ = before;
}


pub(crate) fn bound(compute: bool, uav: bool, slot: u32, address: u64) -> Option<u64> {
    if !HOOKED.load(Relaxed) {
        return None;
    }
    let size = if uav || address == 0 {
        None
    } else {
        SET.with(|set| {
            let entry = &set[usize::from(compute)];
            let (at, size, frame) = entry.get();
            (at == address && crate::Graphics::Frame::current().saturating_sub(frame) <= 1).then(|| {
                entry.set((0, 0, 0));
                size
            })
        })
        .filter(|&size| size > 0)
    };
    let _ = slot;
    size
}




