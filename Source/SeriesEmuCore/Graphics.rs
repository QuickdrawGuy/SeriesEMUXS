use self::MemoryManagement::Allocators;
use self::Lighting::Ambient;
use self::Diagnostics::AskWhy;
use self::Commands::Barriers;
use self::MemoryManagement::BufferObjects;
pub use self::Lighting::Bvh;
use self::MemoryManagement::ByteViews;
pub use self::Diagnostics::Capture;
pub use self::MemoryManagement::CardMemory;
pub use self::MemoryManagement::CardZones;
pub mod ConsoleModel;
pub use self::Commands::CopyBack;
use self::MemoryManagement::CopyStream;
use self::Diagnostics::CpuCost;
pub use self::Resources::Descriptor;
pub mod Device;
pub use self::Presentation::Dlss;
pub use self::Presentation::DlssFrameGen;
use self::Commands::Draw;
pub use self::Presentation::Dxgi;
pub use self::Commands::Fence;
pub use self::Presentation::Ffx;
use self::Commands::FillClose;
use self::Presentation::Finals;
use self::Resources::FormatViews;
pub use self::Presentation::Frame;
pub use self::Presentation::FrameWaits;
pub use self::Presentation::Fsr;
use self::Presentation::FsrFrameGen;
use self::Commands::Halves;
pub use self::Presentation::Hdr;
pub use self::MemoryManagement::HeapFeed;
use self::MemoryManagement::Heaps;
mod Host;
use self::MemoryManagement::HostMemory;
pub(crate) use self::Presentation::Hudless;
use self::Commands::Indirect;
pub use self::Commands::List;
use self::Commands::Made;
use self::MemoryManagement::Memory;

pub use self::Resources::Mips;
use self::Presentation::Mvfg;
pub use self::Presentation::NvApi;
pub mod ComObjects;
use self::Commands::OneMaker;
pub use self::Presentation::Overlay;
use self::MemoryManagement::OwnedSlab;
pub use self::MemoryManagement::Pager;

pub use self::Resources::Pieces;
pub use self::Pipelines::Pipeline;
use self::Diagnostics::Pix;
pub use self::Commands::Planes;
use self::MemoryManagement::PoolHeap;
use self::Commands::Primitive;
pub use self::Commands::Query;
pub use self::Commands::Queue;
use self::Commands::Queues;
use self::Pipelines::ReflectFast;
pub use self::Presentation::Reflex;
use self::Commands::RenderFast;
pub use self::MemoryManagement::Regions;
use self::MemoryManagement::Residency;
pub use self::Resources::Resource;
pub use self::Pipelines::Root;
pub use self::Pipelines::RootSize;
use self::Lighting::RayTracing;
use self::MemoryManagement::SafeCopy;
use self::Resources::Sampler;
pub use self::Pipelines::ShaderCache;
pub use self::Pipelines::ShaderReplace;
use self::Lighting::Shadow;
pub use self::Presentation::Sharpen;

use self::Presentation::Shows;
pub use self::Pipelines::Signature;

pub use self::MemoryManagement::SlotFree;
use self::MemoryManagement::Sparse;
use self::MemoryManagement::Staging;
use self::Commands::Stall;
pub use self::MemoryManagement::Streamed;
pub(crate) use self::Commands::SubmitZones;
pub use self::Commands::TableFill;

pub use self::Resources::TextureEvents;
use self::MemoryManagement::TextureHeap;
use self::Resources::Texture;
use self::Resources::TitleViews;
pub(crate) use self::MemoryManagement::Uma;
use self::Commands::VmCalls;
use self::Diagnostics::Watch;
pub use self::MemoryManagement::Wcdemand;
pub use self::MemoryManagement::Wcheap;

pub use Host::{alt_enter, on_every_report, on_failure, on_frame_thread, on_report};
pub use HostMemory::title_wc_heap;
pub use TitleViews::title_memory_view;

pub fn mapping_call<T>(unmap: bool, f: impl FnOnce() -> T) -> T {
    let _zone = if unmap {
        crate::Profiling::zone!("title memory: unmap a view")
    } else {
        crate::Profiling::zone!("title memory: map a view")
    };
    VmCalls::timed(f, |_| {
        if unmap {
            VmCalls::Vm::Unmap
        } else {
            VmCalls::Vm::Map
        }
    })
}

#[derive(Clone, Copy)]
pub enum MappingCall {
    Split,
}

pub fn mapping_call_of<T>(
    kind: MappingCall,
    f: impl FnOnce() -> T,
    ok: impl FnOnce(&T) -> bool,
) -> T {
    let _zone = match kind {
        MappingCall::Split => crate::Profiling::zone!("title memory: split a placeholder"),
    };
    VmCalls::timed(f, |r| match kind {
        MappingCall::Split if ok(r) => VmCalls::Vm::Split,
        MappingCall::Split => VmCalls::Vm::SplitFailed,
    })
}

pub fn mapping_note(what: usize, n: u64) {
    let _ = (what, n);
}

#[derive(Clone, Copy)]
pub enum MappingOrigin {
    Scatter,

    Title { at: usize, image: usize },
}

pub fn mapping_change(origin: MappingOrigin, map: bool, pages: u64) {
    let _ = (origin, map, pages);
}
pub use Watch::{
    ViewShort, kernel_write_begins, kernel_wrote, title_memory_reading, title_memory_remapped,
    title_memory_remapping, title_memory_view_again, title_memory_view_call, title_memory_view_cut,
    title_memory_view_short,
};

mod MemoryManagement;
mod Presentation;
mod Commands;
mod Pipelines;
mod Resources;
mod Lighting;
mod Diagnostics;
