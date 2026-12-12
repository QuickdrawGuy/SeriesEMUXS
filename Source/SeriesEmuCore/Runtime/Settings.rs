#![allow(dead_code)]
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::Title::Hooks::SettingsManager;
use crate::Title::Settings::{BLOCK_SIZE, Kind, SETTINGS, Setting, Target, When, size, size_of};

pub use Menu::{
    BACK, CONFIRM, DOWN, FIRST_PERSON, LEFT, NEXT_PAGE, PREV_PAGE, RIGHT, TOGGLE, UP, input,
    is_open,
};

pub mod SaveShare;

mod ExtrasTable;
pub(in crate::Runtime) use self::ExtrasTable::*;
mod LoadOps;
pub use self::LoadOps::*;
mod Asking;
pub use self::Asking::*;
