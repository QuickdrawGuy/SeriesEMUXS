#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::alloc::{Layout, alloc_zeroed, dealloc};
use std::ffi::c_void;
use std::ptr::NonNull;

use crate::Codecs::Texture;

use crate::Graphics::ComObjects::{
    self, E_INVALIDARG, E_OUTOFMEMORY, HEAP, HRESULT, Iid, Object, RESOURCE, S_OK, Table, This,
    guid,
};

mod TwinTexture;
pub(crate) use self::TwinTexture::*;
mod CopyableFootprints;
pub use self::CopyableFootprints::*;
mod HostTextureMethods;
pub(crate) use self::HostTextureMethods::*;
mod HostTextureOps;
pub(crate) use self::HostTextureOps::*;
mod CreateAtAddress;
pub(crate) use self::CreateAtAddress::*;
mod TestsOps;
pub(crate) use self::TestsOps::*;
