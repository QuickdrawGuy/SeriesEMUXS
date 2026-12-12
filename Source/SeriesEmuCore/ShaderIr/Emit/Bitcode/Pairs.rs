use super::{
    Attr, Bin, Inst, Module, Op, Rmw, Term, Ty, TypeDef, V, for_each_operand, map_operands, Pred,
    successors,
};
use crate::ShaderIr::Fx::{FxMap, FxSet};

mod Idoms;
use self::Idoms::*;
mod ModuleMethods;
mod PairingMethods;
