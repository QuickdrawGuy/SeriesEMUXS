use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::time::Duration;

use crate::Execution::CallHook::{self, Regs};

thread_local! {
    /// The join this thread is in: graph, start (ticks), 1 if we woke someone.
    static OPEN: Cell<(u64, u64, u64)> = const { Cell::new((0, 0, 0)) };
}

mod EnteredOps;
pub use self::EnteredOps::*;
mod LineOps;
pub use self::LineOps::*;
