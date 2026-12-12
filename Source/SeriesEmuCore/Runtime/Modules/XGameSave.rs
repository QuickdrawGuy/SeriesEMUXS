#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::{CString, c_char, c_void};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use super::XAsync::{self, AsyncBlock, E_INVALIDARG};
use super::XGameRuntime::{
    Guid, HRESULT, Interface, Methods, Object, S_OK, add_ref, missing, put, text,
};
use super::{Storage, XUser};
use crate::Runtime::Runtime;

#[cfg(test)]
mod Tests;

mod CurrentOps;
pub use self::CurrentOps::*;
mod UpdateMethods;
pub use self::UpdateMethods::*;
mod VtableTable;
use self::VtableTable::*;
