use std::cell::RefCell;
use std::sync::atomic::{AtomicI32, AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::Instant;

use crate::Execution::CallHook::{self, Regs};

use crate::Runtime::Modules::GameInput::Mouse;

thread_local! {

    static LOOK_CALLS: RefCell<Vec<(u64, u64)>> = const { RefCell::new(Vec::new()) };
}

mod LookReturned;
pub use self::LookReturned::*;
mod VehicleSeatOps;
pub use self::VehicleSeatOps::*;
