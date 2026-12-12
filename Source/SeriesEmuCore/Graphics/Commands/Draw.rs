use std::sync::atomic::{AtomicU64, Ordering};

use crate::ShaderIr::{ResourceType, RootType, UsedResource};

use crate::Graphics::AskWhy::{Ask, Who};
use crate::Graphics::Descriptor::View;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
use windows::core::Interface;

use crate::Graphics::Host::HostList;
use crate::Graphics::ComObjects::This;
use crate::Graphics::Pipeline::Host::HostPipeline;
use crate::Graphics::TableFill::Described;

thread_local! {

    static STORES: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };


    static CAST_USE: std::cell::RefCell<CastUse> = const {
        std::cell::RefCell::new(CastUse {
            written: Vec::new(),
        })
    };
}

macro_rules! once {
    ($($arg:tt)*) => {{
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| tracing::warn!($($arg)*));
    }};
}

#[cfg(test)]
mod ReflectAmbientTests;

mod StateDefs;
pub(crate) use self::StateDefs::*;
mod TableConstants;
pub(crate) use self::TableConstants::*;
mod SentMethods;
pub(crate) use self::SentMethods::*;
mod ResetOps;
mod SetAgain;
mod BindOps;
mod HeapBuffers;
mod FindTableEntry;
mod AmbientWith;
mod StageLists;
mod Stand;
mod ListEntryInner;
mod StateMethods;
use self::StateMethods::*;
mod Readable;
pub(crate) use self::Readable::*;
