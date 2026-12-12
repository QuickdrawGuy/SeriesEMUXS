use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::Instant;

use crate::Execution::CallHook::{self, Regs};
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

thread_local! {

    static MAP_CAM_CALLS: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

mod RaycastMapDragWorldDelta;
pub use self::RaycastMapDragWorldDelta::*;
mod MapCamReturned;
pub use self::MapCamReturned::*;
mod TestsOps;
