use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use super::{
    A, B, DOWN, KeyState, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, PadState, RIGHT, RIGHT_SHOULDER,
    RIGHT_STICK, UP, VIEW, X, Y,
};

#[cfg(test)]
mod Tests;

mod ParseVk;
pub use self::ParseVk::*;
mod BuildBindings;
pub use self::BuildBindings::*;
mod HandleWindowMessage;
pub use self::HandleWindowMessage::*;
mod MnkPad;
pub(in crate::Runtime::Modules::GameInput) use self::MnkPad::*;
