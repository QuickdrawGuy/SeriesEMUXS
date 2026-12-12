#![allow(non_snake_case)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::alloc::Layout;
use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::{Condvar, Mutex};
use std::sync::atomic::{AtomicU64, Ordering};

use opus_pure::OpusDecoder;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Threading::{CreateEventW, SetEvent};

use super::XAsync::E_INVALIDARG;
use super::XGameRuntime::{HRESULT, S_OK};
use crate::Runtime::{HleModule, hle_export};

#[cfg(test)]
mod Tests;


mod XApuConnectOps;
pub use self::XApuConnectOps::*;
mod StreamMethods;
pub use self::StreamMethods::*;
