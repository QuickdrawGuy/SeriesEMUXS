#![allow(non_snake_case)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard};
use std::time::Duration;

use super::XGameRuntime::{Guid, HRESULT, Interface, Methods, Object, S_OK, add_ref, missing};

mod PortMethods;
pub use self::PortMethods::*;
mod PendingWith;
pub use self::PendingWith::*;
