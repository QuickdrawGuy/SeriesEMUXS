use std::ffi::{OsStr, OsString};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering as AtomicOrdering};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::s;

use crate::Graphics::Host::{HostList, host};

#[cfg(test)]
mod Tests;

mod RtShadowHashesTable;
pub(crate) use self::RtShadowHashesTable::*;
mod AmbientFilter;
pub(crate) use self::AmbientFilter::*;
mod SourceTable;
use self::SourceTable::*;
mod GatherPass;
pub(crate) use self::GatherPass::*;
mod AmbientState;
pub(crate) use self::AmbientState::*;
mod AfterWith;
pub(crate) use self::AfterWith::*;
