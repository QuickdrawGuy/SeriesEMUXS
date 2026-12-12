use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use crate::Graphics::Host::transition;

mod SharedMethods;
pub(crate) use self::SharedMethods::*;
mod ContextMethods;
