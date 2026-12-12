#![allow(non_snake_case)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]
#![allow(clippy::too_many_arguments)]

use std::ffi::{CStr, c_char, c_void};
use std::net::{IpAddr, SocketAddr};
use std::sync::Mutex;

use windows_sys::Win32::Foundation::SetLastError;

use crate::Runtime::Modules::Files::host;
use crate::Runtime::{HleExport, HleModule, hle_export};

mod ConnectExOps;
pub use self::ConnectExOps::*;
mod ModuleOps;
pub use self::ModuleOps::*;
