use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

use crate::Graphics::Host::{CopyClass, CopyUp};
use crate::Graphics::Shadow::Shadow;
use crate::Graphics::Staging::{Made, Piece, Staging, Want};

mod WrittenOps;
pub use self::WrittenOps::*;
mod MergePlan;
pub(crate) use self::MergePlan::*;
