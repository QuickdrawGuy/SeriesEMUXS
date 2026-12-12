use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering, fence};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::Shader;
use super::Host::{GraphicsState, HostPipeline};

thread_local! {

    static MAKING_HERE: std::cell::Cell<*const Pending> =
        const { std::cell::Cell::new(std::ptr::null()) };
}

#[cfg(test)]
mod Tests;

mod PendingMethods;
pub(crate) use self::PendingMethods::*;
mod WaitFor;
pub(crate) use self::WaitFor::*;
mod MaybeStartTier2Trickle;
pub(crate) use self::MaybeStartTier2Trickle::*;
mod ListedOps;
pub use self::ListedOps::*;
mod WorkersOps;
use self::WorkersOps::*;
mod PreloadOps;
pub use self::PreloadOps::*;
