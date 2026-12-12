use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

use crate::Graphics::Host::{HostList, host};
use crate::Graphics::Watch::PAGE;

thread_local! {

    static WIDE_BEHIND: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };

    static WIDE_SYNC_POOL: std::cell::RefCell<Vec<Arc<WideSync>>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

thread_local! {

    static KEPT_ANSWERS: std::cell::RefCell<(Vec<Kept>, usize)> = const { std::cell::RefCell::new((Vec::new(), 0)) };
}




#[cfg(test)]
mod Tests;

mod ShadowDefs;
pub(crate) use self::ShadowDefs::*;
mod FindPieces;
pub(crate) use self::FindPieces::*;
mod CommonPrefixAvx2;
pub(crate) use self::CommonPrefixAvx2::*;
mod GpuOps;
mod RelayCompared;
mod CutOps;
pub(crate) use self::CutOps::*;
mod OwnedUploadHeld;
pub(crate) use self::OwnedUploadHeld::*;
mod Lookup;
pub(crate) use self::Lookup::*;
