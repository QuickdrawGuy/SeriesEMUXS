use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::core::Interface;
use windows_sys::Win32::System::Memory as mem;

const K64: u64 = 64 << 10;

/// Coherent (write-combined, CPU-visible) memory cap, in MB.
const COHERENT_CAP_MB: u64 = 512;
/// Most dedicated UMA windows at once.
const MAX_DEDICATED_WINDOWS: u64 = 16;
/// Size of one dedicated heap window, in MB.
const DEDICATED_HEAP_WINDOW_MB: u64 = 258;

#[inline(always)]
pub(crate) const fn coherent_cap_bytes() -> u64 {
    COHERENT_CAP_MB << 20
}

#[inline(always)]
pub(crate) const fn max_dedicated_windows() -> u64 {
    MAX_DEDICATED_WINDOWS
}

#[inline(always)]
pub(crate) const fn dedicated_heap_window_mb() -> u64 {
    DEDICATED_HEAP_WINDOW_MB
}

static SHARED_BYTES: AtomicU64 = AtomicU64::new(0);
static DEDICATED_WINDOWS: AtomicU64 = AtomicU64::new(0);
static DEDICATED_BYTES: AtomicU64 = AtomicU64::new(0);
static DEVICE13_UNSUPPORTED: AtomicBool = AtomicBool::new(false);
static LOGGED_INIT: AtomicBool = AtomicBool::new(false);

#[inline]
pub(crate) fn stats() -> (u64, u64)
{
    let windows = DEDICATED_WINDOWS.load(Ordering::Relaxed);
    let bytes = DEDICATED_BYTES.load(Ordering::Relaxed) + SHARED_BYTES.load(Ordering::Relaxed);
    (windows, bytes)
}

pub(crate) struct UmaPlaced {
    pub(crate) buffer: ID3D12Resource,
    pub(crate) heap: ID3D12Heap,
    pub(crate) gpu: u64,
    pub(crate) aligned_bytes: u64,
    pub(crate) dedicated: bool,
}

fn private_whole(at: usize, len: usize) -> bool {
    if len == 0 {
        return false;
    }
    let Some(end) = at.checked_add(len) else {
        return false;
    };
    let mut cur = at;
    let mut first_protect = 0u32;
    while cur < end {
        // SAFETY: plain POD struct zero-initialized for Win32 VirtualQuery.
        let mut info: mem::MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: valid MEMORY_BASIC_INFORMATION pointer and size.
        let got = unsafe {
            mem::VirtualQuery(
                cur as *const c_void,
                &mut info,
                size_of::<mem::MEMORY_BASIC_INFORMATION>(),
            )
        };
        if got == 0
            || info.RegionSize == 0
            || info.State != mem::MEM_COMMIT
            || info.Type != mem::MEM_PRIVATE
        {
            return false;
        }
        let prot = info.Protect;
        if prot == 0 || prot == mem::PAGE_NOACCESS || (prot & mem::PAGE_GUARD) != 0 {
            return false;
        }
        if first_protect == 0 {
            first_protect = prot;
        } else if prot != first_protect {
            return false;
        }
        let next = (info.BaseAddress as usize).saturating_add(info.RegionSize);
        if next <= cur {
            return false;
        }
        cur = next;
    }
    true
}

#[inline(always)]
const fn fits_dedicated_heap_window(bytes: u64) -> bool {
    let target_mb = dedicated_heap_window_mb();
    if target_mb == 0 {
        return false;
    }
    let mb = bytes >> 20;
    mb >= target_mb.saturating_sub(16) && mb <= target_mb + 4
}

/// Title memory placed in our own coherent heaps: the card reads it where it is, and the
/// copies to the card are left out.
#[inline(always)]
const fn enabled() -> bool {
    true
}

#[inline]
fn try_reserve_shared(bytes: u64, cap: u64) -> bool {
    if cap == 0 || bytes > cap {
        return false;
    }
    if SHARED_BYTES.load(Ordering::Relaxed).saturating_add(bytes) > cap {
        return false;
    }
    SHARED_BYTES
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |cur| {
            let next = cur.checked_add(bytes)?;
            (next <= cap).then_some(next)
        })
        .is_ok()
}

#[inline]
fn try_reserve_dedicated(bytes: u64, max_windows: u64) -> bool {
    if max_windows == 0 || !fits_dedicated_heap_window(bytes) {
        return false;
    }
    if DEDICATED_WINDOWS.load(Ordering::Relaxed) >= max_windows {
        return false;
    }
    if DEDICATED_WINDOWS
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |cur| {
            (cur < max_windows).then_some(cur + 1)
        })
        .is_err()
    {
        return false;
    }
    DEDICATED_BYTES.fetch_add(bytes, Ordering::Relaxed);
    true
}

#[cold]
#[inline(never)]
fn log_init(shared_cap: u64, max_ded: u64, bytes: u64, dedicated: bool) {
    tracing::info!(
        coherent_mb = shared_cap >> 20,
        uma_windows = max_ded,
        coherent_heap_window_mb = dedicated_heap_window_mb(),
        first_bytes = bytes,
        dedicated,
        "uma: zero-copy driver heap active (OpenExistingHeapFromAddress1)"
    );
}

pub(crate) fn place_window(
    device: &ID3D12Device,
    start: u64,
    len: u64,
) -> Option<UmaPlaced> {
    if !enabled() || len == 0 || DEVICE13_UNSUPPORTED.load(Ordering::Relaxed) {
        return None;
    }

    let shared_cap = coherent_cap_bytes();
    let max_ded = max_dedicated_windows();
    if shared_cap == 0 && max_ded == 0 {
        return None;
    }

    let at = start & !(K64 - 1);
    let end = start.checked_add(len)?.checked_next_multiple_of(K64)?;
    let bytes = end - at;

    // Fast pre-check before touching Win32 VirtualQuery.
    let can_shared = shared_cap > 0
        && bytes <= shared_cap
        && SHARED_BYTES.load(Ordering::Relaxed).saturating_add(bytes) <= shared_cap;
    let can_dedicated = max_ded > 0
        && fits_dedicated_heap_window(bytes)
        && DEDICATED_WINDOWS.load(Ordering::Relaxed) < max_ded;
    if !can_shared && !can_dedicated {
        return None;
    }

    if !private_whole(at as usize, bytes as usize) {
        return None;
    }

    let dedicated = if try_reserve_shared(bytes, shared_cap) {
        false
    } else if try_reserve_dedicated(bytes, max_ded) {
        true
    } else {
        return None;
    };

    let Ok(dev13) = device.cast::<ID3D12Device13>() else {
        DEVICE13_UNSUPPORTED.store(true, Ordering::Relaxed);
        release(bytes, dedicated);
        return None;
    };

    // SAFETY: `at..at+bytes` is verified MEM_COMMIT + MEM_PRIVATE + 64 KiB aligned.
    let heap: ID3D12Heap = match unsafe {
        dev13.OpenExistingHeapFromAddress1(at as *const c_void, bytes as usize)
    } {
        Ok(h) => h,
        Err(_) => {
            release(bytes, dedicated);
            return None;
        }
    };

    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Alignment: 0,
        Width: bytes,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_UNKNOWN,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS
            | D3D12_RESOURCE_FLAG_ALLOW_CROSS_ADAPTER,
    };

    let mut buffer: Option<ID3D12Resource> = None;
    // SAFETY: placing a cross-adapter UAV buffer at offset 0 of the opened L0 heap.
    let placed = unsafe {
        device.CreatePlacedResource(
            &heap,
            0,
            &desc,
            D3D12_RESOURCE_STATE_COMMON,
            None,
            &mut buffer,
        )
    };
    let Some(buffer) = placed.ok().and(buffer) else {
        release(bytes, dedicated);
        return None;
    };

    // SAFETY: live D3D12 buffer.
    let gpu = unsafe { buffer.GetGPUVirtualAddress() } + (start - at);

    if !LOGGED_INIT.load(Ordering::Relaxed) && !LOGGED_INIT.swap(true, Ordering::Relaxed) {
        log_init(shared_cap, max_ded, bytes, dedicated);
    }

    Some(UmaPlaced {
        buffer,
        heap,
        gpu,
        aligned_bytes: bytes,
        dedicated,
    })
}

#[inline]
pub(crate) fn release(aligned_bytes: u64, dedicated: bool) {
    if dedicated {
        DEDICATED_WINDOWS.fetch_sub(1, Ordering::Relaxed);
        DEDICATED_BYTES.fetch_sub(aligned_bytes, Ordering::Relaxed);
    } else {
        SHARED_BYTES.fetch_sub(aligned_bytes, Ordering::Relaxed);
    }
}