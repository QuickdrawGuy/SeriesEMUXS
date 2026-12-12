use std::collections::{BTreeSet, HashMap, VecDeque};
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::atomic::{
    AtomicBool, AtomicPtr, AtomicU32, AtomicU64,
    Ordering::{AcqRel, Acquire, Relaxed, Release, SeqCst},
};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use windows::Win32::Graphics::Direct3D12::*;

use super::{KIND_SHIFT, MIP, PLACED, Record, View, view_at};
use crate::Graphics::ComObjects::This;

#[cold]
#[inline(never)]
fn init_mine() -> Arc<Mutex<Mine>> {
    let mine = Arc::new(Mutex::new(Mine {
        slots: Vec::new(),
        set: FrameSet::new(),
        framed_in: 0,
        fallback: Map::default(),
        made: 0,
        heap: Vec::new(),
        heap_told: u64::MAX,
    }));
    MINES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(Arc::clone(&mine));
    mine
}

thread_local! {
    static MINE: Arc<Mutex<Mine>> = init_mine();
}

pub(crate) mod Ways;

mod Changed;
pub(crate) use self::Changed::*;
mod KMethods;
pub(crate) use self::KMethods::*;
mod TakePlaced;
pub(crate) use self::TakePlaced::*;
mod MineMethods;
pub(crate) use self::MineMethods::*;
