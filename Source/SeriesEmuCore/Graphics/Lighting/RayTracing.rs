use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::ID3DBlob;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::{Interface, PCSTR, s};

use crate::Graphics::AskWhy::{Ask, Who};
use crate::Graphics::Host::{HostList, host, transition};
use crate::Graphics::Sparse::{Class, Span, Sparse};

thread_local! {

    static COPIES: std::cell::RefCell<Vec<(Arc<crate::Graphics::Shadow::Shadow>, u64, u64)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

mod MakeReady;
pub(crate) use self::MakeReady::*;
mod LiveOps;
pub(crate) use self::LiveOps::*;
mod HeapStructures;
pub(crate) use self::HeapStructures::*;
mod CopiedOps;
pub(crate) use self::CopiedOps::*;
mod GeometryOps;
pub(crate) use self::GeometryOps::*;
mod RecordJobs;
use self::RecordJobs::*;
mod GiveSizes;
use self::GiveSizes::*;
mod CopyTable;
use self::CopyTable::*;
