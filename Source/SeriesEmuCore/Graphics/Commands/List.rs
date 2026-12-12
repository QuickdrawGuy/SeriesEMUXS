#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::mem::offset_of;

use crate::Graphics::ComObjects::{
    self, ALLOCATOR, E_INVALIDARG, HRESULT, Iid, LIST, Object, S_OK, Table, This, guid,
};
use crate::Graphics::Queue::Written;
use crate::Graphics::Resource::PAGEABLE_IIDS;

mod State;

#[cfg(test)]
mod Tests;

mod DetachParts;
pub(crate) use self::DetachParts::*;
mod CopyOwned;
pub(crate) use self::CopyOwned::*;
mod CopyResourceOps;
pub(crate) use self::CopyResourceOps::*;
mod CopyTextureRegionOps;
pub(crate) use self::CopyTextureRegionOps::*;
mod MethodsTable;
pub(crate) use self::MethodsTable::*;
mod ListTable;
use self::ListTable::*;
