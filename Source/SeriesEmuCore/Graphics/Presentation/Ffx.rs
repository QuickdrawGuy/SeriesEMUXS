use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use windows::core::Interface;

mod FindLoaderDir;
pub use self::FindLoaderDir::*;
mod LoadOps;
use self::LoadOps::*;
