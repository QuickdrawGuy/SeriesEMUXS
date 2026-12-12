#![allow(non_snake_case)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::c_void;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Mutex, Once, OnceLock};

use crate::Runtime::Modules::Files::host;
use crate::Runtime::{HleModule, hle_export};

#[cfg(test)]
mod Tests;

mod ClassifyTopology;
pub use self::ClassifyTopology::*;
mod SweepRuntimeCompileThreads;
pub use self::SweepRuntimeCompileThreads::*;
mod CreateThreadOps;
pub use self::CreateThreadOps::*;
mod SetThreadGroupAffinityOps;
pub use self::SetThreadGroupAffinityOps::*;
