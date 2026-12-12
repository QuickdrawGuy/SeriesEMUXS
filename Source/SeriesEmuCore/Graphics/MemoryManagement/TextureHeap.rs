use std::ffi::c_void;
use std::sync::OnceLock;

use windows::Win32::Graphics::Direct3D12::{
    D3D12_RESOURCE_DESC, D3D12_RESOURCE_STATES, ID3D12Resource,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter, IDXGIFactory4,
};
use windows::core::{HRESULT, Interface};

unsafe extern "C" {
    fn semu_d3d12ma_create(
        device: *mut c_void,
        adapter: *mut c_void,
        block: u64,
        heaps: *mut *mut c_void,
    ) -> HRESULT;
    fn semu_d3d12ma_texture(
        heaps: *mut c_void,
        device: *mut c_void,
        desc: *const D3D12_RESOURCE_DESC,
        state: i32,
        grow: i32,
        texture: *mut *mut c_void,
        bytes: *mut u64,
        how: *mut u32,
        saved: *mut u64,
    ) -> HRESULT;
    fn semu_d3d12ma_bytes(heaps: *mut c_void, all: *mut u64, taken: *mut u64);
    fn semu_d3d12ma_blocks(heaps: *mut c_void, count: *mut u64, bytes: *mut u64);
}

pub(crate) const BLOCK: u64 = 16 << 20;

struct Allocator(*mut c_void);
// SAFETY: D3D12MA allocator is internally thread-safe.
unsafe impl Send for Allocator {}
// SAFETY: as above.
unsafe impl Sync for Allocator {}

static ALLOCATOR: OnceLock<Option<Allocator>> = OnceLock::new();

#[cold]
#[inline(never)]
fn init_allocator(host: &crate::Graphics::Host::Host) -> Option<Allocator> {
    // SAFETY: live device and standard DXGI/D3D12MA creation calls.
    let made = unsafe {
        (|| -> windows::core::Result<Allocator> {
            let adapter: IDXGIAdapter =
                CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0))?
                    .EnumAdapterByLuid(host.device.GetAdapterLuid())?;
            let mut allocator = std::ptr::null_mut();
            semu_d3d12ma_create(
                host.device.as_raw(),
                adapter.as_raw(),
                BLOCK,
                &mut allocator,
            )
            .ok()?;
            Ok(Allocator(allocator))
        })()
    };
    match made {
        Ok(allocator) => {
            tracing::info!(
                "placed textures: host textures cut from D3D12 Memory Allocator's heaps of {} MB in the \
                 layer's pools, a heap made while the card's budget allows",
                BLOCK >> 20
            );
            Some(allocator)
        }
        Err(e) => {
            tracing::error!(
                error = %e,
                "placed textures: no allocator for their host textures: none is made"
            );
            None
        }
    }
}

#[inline(always)]
fn allocator(host: &crate::Graphics::Host::Host) -> Option<&'static Allocator> {
    ALLOCATOR.get_or_init(|| init_allocator(host)).as_ref()
}

#[cold]
#[inline(never)]
fn log_texture_failed(hr: HRESULT, bytes: u64) {
    static SAID: std::sync::Once = std::sync::Once::new();
    if !SAID.is_completed() {
        SAID.call_once(|| {
            tracing::error!(
                error = %windows::core::Error::from(hr),
                bytes,
                "placed textures: a host texture could not be placed in a heap: none is made (said once)"
            );
        });
    }
}

#[track_caller]
#[inline]
pub(crate) fn texture(
    host: &crate::Graphics::Host::Host,
    desc: *const D3D12_RESOURCE_DESC,
    state: D3D12_RESOURCE_STATES,
) -> Option<ID3D12Resource> {
    let allocator = allocator(host)?;
    let mut texture = std::ptr::null_mut();
    let (mut bytes, mut how, mut saved) = (0u64, 0u32, 0u64);
    let grow = crate::Graphics::CardMemory::may_grow(BLOCK);
    // SAFETY: live allocator, live device, valid `D3D12_RESOURCE_DESC` pointer.
    let made = unsafe {
        semu_d3d12ma_texture(
            allocator.0,
            host.device.as_raw(),
            desc,
            state.0,
            grow.into(),
            &mut texture,
            &mut bytes,
            &mut how,
            &mut saved,
        )
    };
    if made.is_err() || texture.is_null() {
        log_texture_failed(made, bytes);
        return None;
    }
    match how & 3 {
        1 => crate::Graphics::CardMemory::add(crate::Graphics::CardMemory::PAST_TARGET, 1),
        2 => crate::Graphics::CardMemory::add(crate::Graphics::CardMemory::OWN_HEAP, 1),
        _ => {}
    }
    crate::Graphics::CardMemory::add(crate::Graphics::CardMemory::PLACED, 1);
    if (how & 4) != 0 {
        crate::Graphics::CardMemory::add(crate::Graphics::CardMemory::PLACED_SMALL, 1);
        crate::Graphics::CardMemory::add(crate::Graphics::CardMemory::PLACED_SMALL_SAVED, saved);
    }
    crate::Graphics::Made::at("texture placed in a heap", bytes);
    // SAFETY: newly created COM reference owned by caller.
    Some(unsafe { ID3D12Resource::from_raw(texture) })
}

#[inline]
pub(crate) fn bytes() -> Option<[u64; 2]> {
    let allocator = ALLOCATOR.get()?.as_ref()?;
    let (mut heaps, mut taken) = (0u64, 0u64);
    // SAFETY: live process-lifetime allocator and valid out pointers.
    unsafe { semu_d3d12ma_bytes(allocator.0, &mut heaps, &mut taken) };
    Some([heaps, taken])
}

#[inline]
pub(crate) fn blocks() -> Option<[u64; 3]> {
    let allocator = ALLOCATOR.get()?.as_ref()?;
    let (mut count, mut pooled, mut all, mut taken) = (0u64, 0u64, 0u64, 0u64);
    // SAFETY: live process-lifetime allocator and valid out pointers.
    unsafe {
        semu_d3d12ma_blocks(allocator.0, &mut count, &mut pooled);
        semu_d3d12ma_bytes(allocator.0, &mut all, &mut taken);
    }
    Some([count, pooled, all])
}
