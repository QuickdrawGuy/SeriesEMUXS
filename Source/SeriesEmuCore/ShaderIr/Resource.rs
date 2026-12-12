use crate::ShaderIr::ShaderError;
use crate::ShaderIr::Gfx10::{Fields, NULL, Operand};
use crate::ShaderIr::IrCore::{EXEC, Exit, Inst, Program, Reg, Value};
use crate::ShaderIr::Native::{HwStage, RootParam, RootType};
use crate::ShaderIr::Structure::{Bool, LaneExit, Meets, Structured};

#[cfg(test)]
thread_local! {
    static TEST_MOVREL_WATERFALL: std::cell::Cell<Option<bool>> =
        const { std::cell::Cell::new(None) };
}

#[cfg(test)]
mod Tests;

mod Track;
pub use self::Track::*;
mod New;
mod AddressOps;
mod FirstLaneOffset;
mod LaneCopies;
pub(crate) use self::LaneCopies::*;
