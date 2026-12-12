use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, CString};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
use windows::core::PCSTR;

use super::Shader;
use super::Host::GraphicsState;

#[cfg(test)]
mod Tests;

mod SaveOps;
pub(crate) use self::SaveOps::*;
mod ListedShadersMethods;
pub(crate) use self::ListedShadersMethods::*;
