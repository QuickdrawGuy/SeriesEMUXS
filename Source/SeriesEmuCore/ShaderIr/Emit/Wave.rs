use std::collections::HashMap;

use crate::ShaderIr::Gfx10::{Dpp, Fields, NULL, Operand};
use crate::ShaderIr::IrCore::{EXEC, Inst, Program, Reg, Value};

mod Sections;
pub(crate) use self::Sections::*;
mod Simulate;
use self::Simulate::*;
mod PerLane;
use self::PerLane::*;
