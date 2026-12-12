#![allow(non_snake_case)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::alloc::Layout;
use std::collections::{BTreeMap, VecDeque};
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, RwLock, RwLockReadGuard};
use std::time::Instant;

use super::XAsync::{E_INVALIDARG, E_NOTIMPL};
use super::XGameRuntime::{HRESULT, S_OK};
use crate::Runtime::{HleModule, hle_export};


use crate::Codecs::XmaCodec;

#[cfg(test)]
mod Tests;

mod FastHeapMapMethods;
pub use self::FastHeapMapMethods::*;
mod XmaMethods;
pub use self::XmaMethods::*;
mod Submit;
pub use self::Submit::*;
