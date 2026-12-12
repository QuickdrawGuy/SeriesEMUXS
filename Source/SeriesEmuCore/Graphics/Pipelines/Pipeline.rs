#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::collections::HashMap;
use std::mem::offset_of;
use std::sync::{Arc, OnceLock};

use crate::Graphics::ComObjects::{self, E_INVALIDARG, HRESULT, Iid, Object, PIPELINE, Table, This, guid};
use crate::Graphics::Resource::PAGEABLE_IIDS;

mod Blobs;
mod Created;
pub(crate) mod Host;
mod Make;

pub(crate) use Make::host_memory_status;

pub use Blobs::count_blobs_in_cache;
pub use Make::{PreloadOptions, PreloadReport, preload};

mod ShaderMethods;
pub(crate) use self::ShaderMethods::*;
mod CreateStream;
pub use self::CreateStream::*;
