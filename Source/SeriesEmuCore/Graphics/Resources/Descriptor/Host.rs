use std::sync::Mutex;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::{VIEW_TAG, View, view_at};
use crate::Graphics::Host::host;

macro_rules! once {
    ($($arg:tt)*) => {{
        static ONCE: std::sync::Once = std::sync::Once::new();
        if !ONCE.is_completed() {
            #[cold]
            #[inline(never)]
            fn emit(once: &'static std::sync::Once, f: impl FnOnce()) {
                once.call_once(f);
            }
            emit(&ONCE, || tracing::warn!($($arg)*));
        }
    }};
}

#[cfg(test)]
mod Tests;

mod HostHeapMethods;
pub(crate) use self::HostHeapMethods::*;
mod DynamicOps;
mod MakeFrom;
pub(crate) use self::MakeFrom::*;
mod BufferSrvOn;
pub(crate) use self::BufferSrvOn::*;
mod MakeOps;
pub(crate) use self::MakeOps::*;
mod MakeAllNeutralsInner;
pub(crate) use self::MakeAllNeutralsInner::*;
mod ReleaseDynamicBatch;
use self::ReleaseDynamicBatch::*;
