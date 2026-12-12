use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
use windows::core::s;

use crate::Graphics::Host::{HostList, host};
use crate::Graphics::ComObjects::This;

#[cfg(test)]
mod Tests;

mod SourceTable;
pub(crate) use self::SourceTable::*;
mod FastPassMethods;
pub(crate) use self::FastPassMethods::*;
