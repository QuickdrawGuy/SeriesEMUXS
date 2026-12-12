use std::collections::{HashMap, HashSet};

use super::Wave::{self, Op, Shape};
use crate::ShaderIr::Gfx10::{Fields, NULL, Operand};
use crate::ShaderIr::IrCore::{EXEC, Exit, Inst, Program, Reg, Value};
use crate::ShaderIr::Structure::{Atom, Bool, LaneExit, Structured};

mod New;
pub(in crate::ShaderIr::Emit) use self::New::*;
mod SiteOps;
pub(in crate::ShaderIr::Emit) use self::SiteOps::*;
