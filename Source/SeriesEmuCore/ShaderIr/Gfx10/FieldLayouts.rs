use super::{Encoding, Instruction};


mod FieldsDefs;
pub use self::FieldsDefs::*;
mod InstructionMethods;
pub(in crate::ShaderIr::Gfx10) use self::InstructionMethods::*;
mod ImageAddrDwords;
use self::ImageAddrDwords::*;
