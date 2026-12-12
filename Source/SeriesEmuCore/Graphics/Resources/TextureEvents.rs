use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;

use crate::Graphics::Descriptor::View;

thread_local! {
    static READ: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
thread_local! {
    static FAIL_NEXT_UPLOAD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

thread_local! {

    static UNLOCKING: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

#[allow(dead_code)]
mod At;
use At::*;

#[cfg(test)]
mod Tests;

mod HostedMethods;
pub(crate) use self::HostedMethods::*;
mod ReadLate;
use self::ReadLate::*;
mod PlacedOps;
pub(crate) use self::PlacedOps::*;
mod HoldOps;
pub use self::HoldOps::*;
mod ObjectUnmapped;
pub use self::ObjectUnmapped::*;
mod FeedMade;
pub use self::FeedMade::*;
mod CheckOn;
pub(crate) use self::CheckOn::*;
