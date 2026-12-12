use std::ffi::c_void;

use crate::Graphics::Device;
use crate::Graphics::ComObjects::{HRESULT, Iid, Object};

use crate::Runtime::{HleExport, HleModule};

extern "system" fn create_device(
    adapter: *const c_void,
    parameters: *const u32,
    iid: *const Iid,
    out: *mut *const Object,
) -> HRESULT {
    crate::Graphics::Resource::use_allocator(super::XMem::XMemAlloc, super::XMem::XMemFree);
    crate::Graphics::on_failure(host_gpu_failed);
    Device::create(adapter, parameters, iid, out)
}

fn host_gpu_failed(what: &str) -> ! {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
    crate::Execution::log_crash(&format!("SeriesEmu: host GPU failure: {what}"));
    const DXGI_ERROR_DEVICE_REMOVED: u32 = 0x887A_0005;
    // SAFETY: ends our own process.
    unsafe { TerminateProcess(GetCurrentProcess(), DXGI_ERROR_DEVICE_REMOVED) };
    unreachable!("the process has ended")
}

pub fn use_shader_cache(dir: std::path::PathBuf) {
    crate::Graphics::Pipeline::use_pipeline_cache(dir.with_file_name("pipelines"));
    crate::Graphics::ShaderCache::use_shader_cache(dir);
}

pub use crate::Graphics::Pipeline::{
    PreloadOptions, PreloadReport, count_blobs_in_cache, holding_input,
    preload as preload_pipelines, save_pipeline_cache, stacks_at_stall, wait_until_all_made,
};

pub use crate::Graphics::ShaderReplace;

pub fn feed_watchdog_at(at: usize) {
    crate::Graphics::Pipeline::feed_watchdog_at(at);
}

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "d3d12x",
        dlls: &["d3d12_xs.dll"],
        exports: vec![
            HleExport {
                name: "D3D12ConfigureVirtualMemoryX",
                address: Device::configure_virtual_memory as *const () as usize,
            },
            HleExport {
                name: "D3D12XboxCreateDevice",
                address: create_device as *const () as usize,
            },
            HleExport {
                name: "D3D12SerializeRootSignature",
                address: crate::Graphics::Root::serialize as *const () as usize,
            },
            HleExport {
                name: "D3D12SerializeVersionedRootSignature",
                address: crate::Graphics::Root::serialize_versioned as *const () as usize,
            },
            HleExport {
                name: "D3D12CreateRootSignatureDeserializer",
                address: crate::Graphics::Root::create_deserializer as *const () as usize,
            },
            HleExport {
                name: "IID_ID3D12Device",
                address: (&raw const Device::IID) as usize,
            },
        ],
    }
}
