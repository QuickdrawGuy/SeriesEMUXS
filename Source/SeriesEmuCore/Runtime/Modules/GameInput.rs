#![allow(non_snake_case)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::collections::VecDeque;
use std::ffi::c_void;
use std::ops::Deref;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Condvar, LazyLock, Mutex, MutexGuard, PoisonError};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use super::XAsync::{E_INVALIDARG, E_NOTIMPL};
use super::XGameRuntime::{HRESULT, S_OK};
use crate::Runtime::{HleExport, HleModule};

pub mod KbmBridge;
pub(crate) mod KbmInput;
pub mod Mouse;
mod Playstation;
mod Script;
mod Sdl;
mod Stats;

mod Host;

mod MenuShare;

mod MenuInput;
mod Taps;
pub use self::MenuInput::*;
mod StateMethods;
pub use self::StateMethods::*;
mod RegisterDevice;
pub(crate) use self::RegisterDevice::*;
