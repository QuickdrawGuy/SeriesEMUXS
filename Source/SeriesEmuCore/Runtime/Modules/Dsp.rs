#![allow(non_snake_case)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering, fence};

use super::XAsync::E_INVALIDARG;
use super::XGameRuntime::{HRESULT, S_OK};
use crate::Runtime::{HleModule, hle_export};

#[cfg(test)]
mod Tests;

mod FastFftMethods;
pub use self::FastFftMethods::*;
mod XDspActivateOps;
pub use self::XDspActivateOps::*;
