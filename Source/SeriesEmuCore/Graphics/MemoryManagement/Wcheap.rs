use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

use crate::Graphics::Finals::{Class, Ended};

thread_local! {
    static CREATING: Cell<Option<Creating>> = const { Cell::new(None) };

    static OBJECT: std::cell::RefCell<Option<std::sync::Arc<crate::Graphics::BufferObjects::Object>>> =
        const { std::cell::RefCell::new(None) };

    static RING_DEPTH: Cell<u32> = const { Cell::new(0) };

    static TAKEN_RING_DEPTH: Cell<u32> = const { Cell::new(0) };

    static OBJECT_RING_DEPTH: Cell<u32> = const { Cell::new(0) };
}

mod Registering;
pub use self::Registering::*;
mod Unlocking;
pub use self::Unlocking::*;
