use std::ffi::{CStr, CString};
use std::sync::Arc;

use crate::ShaderIr::Emit::{ROOT_CBV_SPACE, SAMPLER_SPACE, USER_DATA_SPACE};
use windows::Win32::Graphics::Direct3D::ID3DBlob;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::PCSTR;

use super::{Shader, Translated};
use crate::Graphics::Host::host;

mod GraphicsStateMethods;
pub(crate) use self::GraphicsStateMethods::*;
mod RootForStages;
pub(crate) use self::RootForStages::*;
mod HostPipelineMethods;
use self::HostPipelineMethods::*;
mod MeshPipeline;
use self::MeshPipeline::*;
