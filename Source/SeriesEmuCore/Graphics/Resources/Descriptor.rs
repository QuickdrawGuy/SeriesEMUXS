#![allow(clippy::not_unsafe_ptr_arg_deref)]

use crate::Graphics::ComObjects::{
    self, DESCRIPTOR_HEAP, E_INVALIDARG, HRESULT, Iid, Object, Table, This, guid,
};
use crate::Graphics::Resource::{Memory, PAGEABLE_IIDS};

pub(crate) mod Host;
pub(crate) mod Stage;

thread_local! {

    static SHAPE_NUMBERS: std::cell::RefCell<Vec<Option<(Shape, u32)>>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
mod Tests;

mod HeapMethods;
pub use self::HeapMethods::*;
mod ViewsMethods;
pub(crate) use self::ViewsMethods::*;
mod CopyOps;
pub(crate) use self::CopyOps::*;
