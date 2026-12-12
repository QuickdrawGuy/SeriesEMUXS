use crate::ShaderIr::Fx::FxMap;

pub mod Opt;
mod Pairs;

mod PredOps;
pub(crate) use self::PredOps::*;
mod TyOps;
mod Analyze;
use self::Analyze::*;
mod WriterMethods;
