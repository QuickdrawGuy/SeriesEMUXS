use std::sync::atomic::{AtomicBool, Ordering};

use super::{
    A, B, DOWN, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, PadState, RIGHT, RIGHT_SHOULDER,
    RIGHT_STICK, UP, VIEW, X, Y,
};

#[cfg(windows)]
pub(super) use Host::{hid_paths, pads, rumble, stop_rumble_and_wait};

#[cfg(windows)]
mod Host;

#[cfg(test)]
mod Tests;

mod InstallHook;
pub(in crate::Runtime::Modules::GameInput) use self::InstallHook::*;
mod CaptureOps;
pub(in crate::Runtime::Modules::GameInput) use self::CaptureOps::*;
