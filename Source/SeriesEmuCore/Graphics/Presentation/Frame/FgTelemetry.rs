use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

mod RescueMethods;
pub use self::RescueMethods::*;
mod LogRescueStep;
use self::LogRescueStep::*;
