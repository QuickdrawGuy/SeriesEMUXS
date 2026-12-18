mod Alike;
mod Bitcode;
pub(crate) mod ByHash;
pub use ByHash::{code_key, rules_for};
mod ContainerFormat;
mod Counted;
#[cfg(feature = "host")]
pub mod Host;
mod Lower;
mod Made;
mod OwnBits;
#[cfg(all(test, windows))]
mod RayqueryTests;
mod Rect;
mod Sampler;
mod Shader;
pub mod Sites;
#[cfg(test)]
mod StructuralTests;
mod Threading;
pub mod Validator;
mod Wave;

use crate::ShaderIr::Dxbc::{Container, FourCC};
use crate::ShaderIr::Native::{HwStage, NativeProgram, RootType};
use crate::ShaderIr::{ShaderError, Io, IrCore, Resource, Structure};

pub use Lower::{
    host_is_amd, host_uses_wave32, set_host_amd, set_host_max_wave, set_wave_lane_count_min,
    wave_lane_count_min,
};
pub use Rect::rect_list_gs;
pub use Sampler::StaticSampler;
pub use Shader::{
    BYTES_IN_HEAP, CONSTANTS_IN_HEAP, CONSTANTS_REACH, MEMORY_FAULTS, MEMORY_PAGES, ROOT_CBV_SPACE,
    SAMPLER_SPACE, SLOT_FAULTS, SLOT_MEMORY, SLOT_SHIFTS, SLOT_STRIDES, SLOT_STRIDES_COUNT,
    SLOT_TABLES, USER_DATA_SPACE, USER_GROUP_BASE, USER_MEMORY_BASE, USER_QUAD_MASK,
    USER_VIEW_ADDRESS, USER_VIEW_BIAS, heap_view_slot, set_view_heap_limit, set_view_title_limit,
    view_heap_limit, view_title_limit,
};
pub use Shader::{LOOP_REPORT_ENTRIES, loop_report_read, loop_report_slot};

#[cfg(test)]
thread_local! {

    pub(crate) static TEST_SAMPLE_ROUNDING_AMD: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };

    pub(crate) static TEST_HW_RT: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };

    pub(crate) static TEST_HW_RT_LIFT: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };

    pub(crate) static TEST_NAN_SCRUB: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

thread_local! {

    static HW_RT_LIFT_OVERRIDE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

thread_local! {

    static FELL_BACK: std::cell::Cell<Option<ShaderError>> = const { std::cell::Cell::new(None) };
}

mod QuadMaskPs;
pub use self::QuadMaskPs::*;
mod EmitForms;
use self::EmitForms::*;
mod EmitProgram;
use self::EmitProgram::*;
