#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Foundation::LUID;
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_FEATURE_PRESENT_ALLOW_TEARING,
    DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE, DXGI_PRESENT, DXGI_PRESENT_ALLOW_TEARING, IDXGIAdapter1,
    IDXGIFactory1, IDXGIFactory2, IDXGIFactory5, IDXGIFactory6, IDXGISwapChain3,
};
use windows::core::{Interface, PCWSTR, w};

use crate::Graphics::ComObjects::{
    self, ADAPTER, DXGI_DEVICE, E_INVALIDARG, FACTORY, HRESULT, Iid, MORE_DATA, NOT_FOUND, OUTPUT,
    Object, S_OK, Table, This, guid,
};

pub mod Focus;

#[cfg(test)]
mod Tests;

mod VramTierMethods;
pub use self::VramTierMethods::*;
mod RankedHardwareAdapters;
pub use self::RankedHardwareAdapters::*;
