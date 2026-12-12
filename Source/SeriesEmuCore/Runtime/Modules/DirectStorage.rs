#![allow(non_snake_case)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::ffi::{CStr, c_char, c_void};
use std::ops::{Deref, DerefMut};
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use crate::Codecs::BcPack::{self, Tables};
use crate::Graphics::Mips::Destination;

mod Destinations;
mod Stats;
mod Store;

use Stats::{Phase, Served, Stamp};

use super::XAsync::{E_INVALIDARG, E_NOTIMPL, E_PENDING};
use super::XGameRuntime::{Guid, HRESULT, Methods, Object, S_OK, add_ref, missing, put};
use crate::Runtime::{HleModule, hle_export};

mod BufferPool;

#[cfg(test)]
mod QueueTests;

mod TryDispatchStrip;
pub use self::TryDispatchStrip::*;
mod LanesMethods;
pub use self::LanesMethods::*;
mod ExecuteOps;
pub(crate) use self::ExecuteOps::*;
