use std::collections::HashMap;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;
use windows::core::Interface;

use crate::Graphics::ComObjects::This;

#[cfg(test)]
mod Tests;

mod StatusOps;
pub use self::StatusOps::*;
mod DiscoverModelPathsFrom;
pub(crate) use self::DiscoverModelPathsFrom::*;
mod PrepareOps;
pub use self::PrepareOps::*;
mod DispatchOps;
pub use self::DispatchOps::*;
