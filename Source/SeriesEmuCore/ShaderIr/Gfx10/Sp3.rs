use std::fmt::{self, Display, Write};

use super::FieldLayouts::{Cache, Dpp, Fields, NULL, Operand, Valu};
use super::{Encoding, Instruction};

mod Operands;
mod ValuOps;
use self::ValuOps::*;
