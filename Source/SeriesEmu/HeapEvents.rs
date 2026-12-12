use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering, fence};
use std::sync::{Condvar, Mutex, OnceLock, PoisonError};

use SeriesEmuCore::Title::Hooks::{Function, HeapEvents, ViewItems};
use SeriesEmuCore::Runtime::HeapFeed::{self, Event};

thread_local! {

    static KEEPING: Cell<Option<Keeping>> = const { Cell::new(None) };
}

mod FlipRanges;
use self::FlipRanges::*;
mod MaterialBinding;
use self::MaterialBinding::*;
mod HeapEventsOps;
pub use self::HeapEventsOps::*;
