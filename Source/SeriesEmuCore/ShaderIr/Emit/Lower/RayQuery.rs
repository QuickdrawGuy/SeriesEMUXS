use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use super::super::Shader::RqOp;
use super::super::Sites::{RTAS_VIEWS, SLOT_RTAS, USER_RTAS, USER_RTAS_HEAP};
use super::{Bin, Fields, Inst, Lower, Operand, Parts, Reg, Site, Stop, Term, V, Val, Why, Pred};
use crate::ShaderIr::IrCore::{EXEC, Program, Value};
use crate::ShaderIr::Native::{HwStage, RootType};
use crate::ShaderIr::Structure::{Atom, Bool, LaneExit};

#[cfg(test)]
thread_local! {

    #[allow(dead_code)]
    pub(in crate::ShaderIr::Emit) static TEST_MIN_T: std::cell::RefCell<Vec<Vec<bool>>> =
        const { std::cell::RefCell::new(Vec::new()) };
}


mod CallbackDefs;
pub(in crate::ShaderIr::Emit::Lower) use self::CallbackDefs::*;
mod IrIndexMethods;
use self::IrIndexMethods::*;
mod Analyze;
pub(in crate::ShaderIr::Emit::Lower) use self::Analyze::*;
mod AnalyzeBvh32Structure;
use self::AnalyzeBvh32Structure::*;
mod TraceTlasFromShr;
use self::TraceTlasFromShr::*;
mod FindInstanceBlockInfoBvh32;
use self::FindInstanceBlockInfoBvh32::*;
mod ExtractCullOpacityFromBfi60;
use self::ExtractCullOpacityFromBfi60::*;
mod FindTriangleHitInfo;
use self::FindTriangleHitInfo::*;
mod ExtractCallbackRegion;
use self::ExtractCallbackRegion::*;
mod ClassifyLiveOuts;
use self::ClassifyLiveOuts::*;
mod FindAttrLoads;
use self::FindAttrLoads::*;
mod FindMergedAttrLoads;
use self::FindMergedAttrLoads::*;
mod ClassifyTriVertexLoads;
use self::ClassifyTriVertexLoads::*;
mod MatchBlasTriAddr;
use self::MatchBlasTriAddr::*;
mod EmitRayQuery;
mod EmitRqAttrWords;
use self::EmitRqAttrWords::*;
