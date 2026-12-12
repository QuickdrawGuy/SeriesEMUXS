use std::hash::{Hash, Hasher};

use super::{
    Attr, Bin, Cast, Const, Func, MdDef, Module, Op, Term, Ty, TypeDef, V, for_each_operand, Pred,
    successors,
};
use crate::ShaderIr::Emit::Shader::{ROOT_CBV_SPACE, SLOT_SHIFTS, SLOT_STRIDES, SLOT_TABLES};
use crate::ShaderIr::Fx::{Fx, FxMap};

#[cfg(test)]
thread_local! {
    static TEST_LICM_CBUF: std::cell::Cell<Option<u32>> =
        const { std::cell::Cell::new(None) };
}

#[cfg(test)]
mod Tests;

mod InstTableMethods;
pub use self::InstTableMethods::*;
mod Optimise;
mod StoresToBuffers;
mod Licm;
