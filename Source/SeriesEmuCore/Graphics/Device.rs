#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::c_void;

use crate::Graphics::ComObjects::{
    self, E_INVALIDARG, E_NOINTERFACE, E_NOTIMPL, HRESULT, Iid, Object, S_FALSE, S_OK, Table, This,
    guid, guid_text,
};
use crate::Graphics::{
    Descriptor, Dxgi, Fence, Frame, List, Pipeline, Query, Queue, Resource, Root, Signature,
};

mod CheckFeatureSupportOps;
pub use self::CheckFeatureSupportOps::*;
mod CreateHostDevice;
pub use self::CreateHostDevice::*;
