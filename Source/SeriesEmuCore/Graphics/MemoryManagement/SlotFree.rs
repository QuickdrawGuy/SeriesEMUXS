use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};

const FRAMES: u64 = 4;

const LIMIT: usize = 65_536;

struct Waiting {
    slot: u64,

    frame: u64,

    stamp: u64,
}

static QUEUE: Mutex<VecDeque<Waiting>> = Mutex::new(VecDeque::new());

static PUSH: AtomicUsize = AtomicUsize::new(0);

const DEFERRED: usize = 0;
const PUSHED: usize = 1;
const EARLY: usize = 2;
const WAITED_FRAMES: usize = 3;

#[allow(dead_code)]
const NULLED_WAITING: usize = 4;
const COUNTS: usize = 6;
static FRAME: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];
static MOST: AtomicU64 = AtomicU64::new(0);
static EARLY_SAID: AtomicU64 = AtomicU64::new(0);



pub fn placed(push: usize) {
    PUSH.store(push, Relaxed);
}

pub fn defer(slot: u64) {
    {
        let _writing = crate::Graphics::Descriptor::writing(slot);
        // SAFETY: the slot's record, which the title gave up with this call

        unsafe { (slot as *mut u32).write_unaligned(0) };
    }
    FRAME[DEFERRED].fetch_add(1, Relaxed);
    let frame = crate::Graphics::Frame::current();
    {
        let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        q.push_back(Waiting {
            slot,
            frame,
            stamp: 0,
        });
        MOST.fetch_max(q.len() as u64, Relaxed);
    }
    send();
}

pub(crate) fn send() {
    let push = PUSH.load(Relaxed);
    if push == 0 {
        return;
    }
    let frame = crate::Graphics::Frame::current();
    let (started, finished) = (crate::Graphics::Host::started(), crate::Graphics::Host::finished());
    let mut ready = Vec::new();
    let mut early = 0u64;
    {
        let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        if q.is_empty() {
            return;
        }

        for w in q.iter_mut() {
            if w.stamp != 0 {
                continue;
            }
            if frame < w.frame + FRAMES {
                break;
            }
            w.stamp = started.max(1);
        }
        while let Some(w) = q.front() {
            let over = q.len() > LIMIT;
            if !over && (w.stamp == 0 || finished < w.stamp) {
                break;
            }
            early += u64::from(over && (w.stamp == 0 || finished < w.stamp));
            FRAME[WAITED_FRAMES].fetch_add(frame.saturating_sub(w.frame), Relaxed);
            ready.push(w.slot);
            q.pop_front();
        }
    }
    if early > 0 {
        FRAME[EARLY].fetch_add(early, Relaxed);
        if EARLY_SAID.swap(1, Relaxed) == 0 {
            tracing::warn!(
                "freed view slots: more than {LIMIT} wait to go back to app pool; the oldest go back before \
                 their lists have finished (said once; counted in the periodic line)"
            );
        }
    }
    if ready.is_empty() {
        return;
    }
    FRAME[PUSHED].fetch_add(ready.len() as u64, Relaxed);
    // SAFETY: `desc_view_pool_free(slot)` as it was, for a slot the title

    let push: extern "system" fn(u64) -> u64 = unsafe { std::mem::transmute(push) };
    for slot in ready {

        crate::Graphics::TextureEvents::slot_returning(slot);
        crate::Graphics::Descriptor::view_slot_returning(slot);
        push(slot);
    }
}

#[allow(unused_variables)]
pub(crate) fn nulled(
    handle: u64,
    buffer: bool,
    what: impl FnOnce() -> String,
    how: impl FnOnce() -> String,
) -> Option<String> {
    None
}

pub(crate) fn frame_reset() {
}



pub(crate) fn line(frames: f64) {
    let _ = frames;
}
