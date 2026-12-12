#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::sync::atomic::Ordering;

use crate::Graphics::ComObjects::{
    self, E_INVALIDARG, HRESULT, Iid, Object, QUEUE, S_OK, Table, This, guid,
};
use crate::Graphics::Resource::PAGEABLE_IIDS;

thread_local! {
    static ON_WORKER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

mod SubmitCut;
pub(crate) use self::SubmitCut::*;
mod DrainHeld;
pub use self::DrainHeld::*;
mod PresentNowOps;
use self::PresentNowOps::*;