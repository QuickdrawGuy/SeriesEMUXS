use std::collections::HashSet;

use crate::ShaderIr::ShaderError;
use crate::ShaderIr::Fx::{FxMap as Map, FxSet as Set};
use crate::ShaderIr::Gfx10::{Fields, NULL, Operand};
use crate::ShaderIr::IrCore::{EXEC, Exit, Inst, Program, Reg, VCC, Value};

thread_local! {

    static LIVE_QUADS: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

mod BoolsMethods;
pub use self::BoolsMethods::*;
mod LanesDefs;
pub use self::LanesDefs::*;
mod New;
mod JoinOps;
use self::JoinOps::*;
