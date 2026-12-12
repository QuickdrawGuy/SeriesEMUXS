use std::collections::{BTreeMap, HashMap, HashSet};

use super::UserData;
use super::Bitcode::{Attr, Bin, Cast, Rmw, Term, V, Pred};
use super::ContainerFormat::SigElement;
use super::Shader::{Shader, Flags};
use crate::ShaderIr::ShaderError;
use crate::ShaderIr::Fx::{FxMap, FxSet};
use crate::ShaderIr::Gfx10::{Dpp, Fields, NULL, Operand};
use crate::ShaderIr::Io::{Barycentric, Export, Input, Interp, Io, Target};
use crate::ShaderIr::IrCore::{EXEC, Exit, Inst, Program, Reg, Value};
use crate::ShaderIr::Native::{
    HwStage, NativeProgram, ResourceType, RootType, StageIo, Usage, UsedResource,
};
use crate::ShaderIr::Resource::{Address, CODE, MEMORY, Resources, Role, Site, Source};
use crate::ShaderIr::Structure::{Atom, Bool, LaneExit, Reordered, Structured};

mod Halves;

pub(super) mod Intersect;

pub(super) mod RayQuery;

thread_local! {

    static LIVE_QUADS: std::cell::Cell<[u32; 2]> = const { std::cell::Cell::new([0; 2]) };
}

thread_local! {

    static MASK_OPS_ON_NUMBERS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
thread_local! {

    pub(super) static TEST_HOST_MIN_WAVE: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
}

thread_local! {

    static NEEDS: std::cell::RefCell<Vec<usize>> = const { std::cell::RefCell::new(Vec::new()) };

    static CONSOLE_BRANCHES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };

    static LOCAL_WAVES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };

    static LOCAL_ANY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };

    static MADE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };

    static OWN_BARRIERS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

thread_local! {

    static MEASURED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

thread_local! {

    static LANE_PAIRS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };

    static QUAD_MASK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
thread_local! {

    pub(super) static TEST_HOST_WAVE: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
mod Tests;

mod ReadersMethods;
pub(crate) use self::ReadersMethods::*;
mod LowerDefs;
pub(in crate::ShaderIr::Emit) use self::LowerDefs::*;
mod ScalarMade;
pub(in crate::ShaderIr::Emit) use self::ScalarMade::*;
mod WaveLocal;
pub(in crate::ShaderIr::Emit) use self::WaveLocal::*;
mod LdsLeftOut;
pub use self::LdsLeftOut::*;
mod LdsBarrierPhasesSafe;
#[cfg(test)]
pub(in crate::ShaderIr::Emit) use self::LdsBarrierPhasesSafe::*;
use self::Instructions::PackedLayoutOps;
pub use self::PackedLayoutOps::*;
mod DefBlockOf;
mod RunOps;
mod GoneSite;
mod FirstThreadInit;
mod LdsFloatPick;
mod DescriptorPhi;
mod ScrubColorExport;
mod CountIteration;
mod FillPhis;
use self::FillPhis::*;

mod Instructions;
