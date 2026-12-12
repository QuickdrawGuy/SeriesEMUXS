use crate::ShaderIr::ShaderError;
use crate::ShaderIr::Fx::{FxMap, FxSet};
use crate::ShaderIr::Gfx10::{self, Fields, Flow, Instruction, Operand};

thread_local! {

    static GONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

thread_local! {

    static STALL_GUARD_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
mod Tests;

mod Unspill;
pub use self::Unspill::*;
mod SitePairs;
pub(crate) use self::SitePairs::*;
mod WithoutSkips;
pub(crate) use self::WithoutSkips::*;
mod SplitIrreducible;
pub(crate) use self::SplitIrreducible::*;
mod EffectsOps;
use self::EffectsOps::*;
