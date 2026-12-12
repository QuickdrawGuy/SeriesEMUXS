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

pub(crate) fn coherent_cap_bytes() -> u64 {
    COHERENT_CAP_MB << 20
}

pub(crate) fn max_dedicated_windows() -> u64 {
    MAX_DEDICATED_WINDOWS
}

pub(crate) fn dedicated_heap_window_mb() -> u64 {
    DEDICATED_HEAP_WINDOW_MB
}

static SHARED_BYTES: AtomicU64 = AtomicU64::new(0);
static DEDICATED_WINDOWS: AtomicU64 = AtomicU64::new(0);
static DEDICATED_BYTES: AtomicU64 = AtomicU64::new(0);
static DEVICE13_UNSUPPORTED: AtomicBool = AtomicBool::new(false);
static LOGGED_INIT: AtomicBool = AtomicBool::new(false);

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
    let end = match at.checked_add(len) {
        Some(e) => e,
        None => return false,
    };
    let mut cur = at;
    let mut first_protect: Option<u32> = None;
    while cur < end {
        let mut info: mem::MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: valid MEMORY_BASIC_INFORMATION buffer queried by Win32 VirtualQuery.
        let got = unsafe {
            mem::VirtualQuery(
                cur as *const c_void,
                &mut info,
                size_of::<mem::MEMORY_BASIC_INFORMATION>(),
            )
        };
        if got == 0 || info.RegionSize == 0 {
            return false;
        }
        if info.State != mem::MEM_COMMIT || info.Type != mem::MEM_PRIVATE {
            return false;
        }
        let prot = info.Protect & !0x100;
        if prot == 0 || prot == mem::PAGE_NOACCESS || (info.Protect & mem::PAGE_GUARD) != 0 {
            return false;
        }
        match first_protect {
            None => first_protect = Some(info.Protect),
            Some(p) if p != info.Protect => return false,
            _ => {}
        }
        let next = (info.BaseAddress as usize).saturating_add(info.RegionSize);
        if next <= cur {
            return false;
        }
        cur = next;
    }
    true
}

fn fits_dedicated_heap_window(bytes: u64) -> bool {
    let target_mb = dedicated_heap_window_mb();
    if target_mb == 0 {
        return false;
    }
    let mb = bytes >> 20;
    // Allow dedicated UMA window only for the large ~258 MB coherent heap class
    // (within [target_mb - 16, target_mb + 4] MiB) so multi-GB heaps are never pinned.
    mb >= target_mb.saturating_sub(16) && mb <= target_mb + 4
}


/// Whether title memory is placed in our own coherent heaps (uma=1`).
fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = Err::<String, std::env::VarError>(std::env::VarError::NotPresent).is_ok_and(|v| v.trim() == "1");
        if on {
            tracing::info!("uma: placing title memory in our own coherent heaps");
        }
        on
    })
}
pub(crate) fn place_window(
    device: &ID3D12Device,
    start: u64,
    len: u64,
) -> Option<UmaPlaced> {
    if !enabled() {
        return None;
    }

    if DEVICE13_UNSUPPORTED.load(Ordering::Relaxed) || len == 0 {
        return None;
    }
    let shared_cap = coherent_cap_bytes();
    let max_ded = max_dedicated_windows();
    if shared_cap == 0 && max_ded == 0 {
        return None;
    }

    let at = start & !(K64 - 1);
    let bytes = (start.checked_add(len)?).next_multiple_of(K64) - at;
    if !private_whole(at as usize, bytes as usize) {
        return None;
    }

    // Decide whether this window uses the 512 MB shared coherent pool
    // or a dedicated UMA window (only for the 258 MB coherent heap that doesn't fit).
    let mut dedicated = false;
    if shared_cap > 0 && bytes <= shared_cap {
        let prev = SHARED_BYTES.fetch_add(bytes, Ordering::Relaxed);
        if prev + bytes > shared_cap {
            SHARED_BYTES.fetch_sub(bytes, Ordering::Relaxed);
            if max_ded > 0 && fits_dedicated_heap_window(bytes) {
                let w = DEDICATED_WINDOWS.fetch_add(1, Ordering::Relaxed);
                if w >= max_ded {
                    DEDICATED_WINDOWS.fetch_sub(1, Ordering::Relaxed);
                    return None;
                }
                DEDICATED_BYTES.fetch_add(bytes, Ordering::Relaxed);
                dedicated = true;
            } else {
                return None;
            }
        }
    } else if max_ded > 0 && fits_dedicated_heap_window(bytes) {
        let w = DEDICATED_WINDOWS.fetch_add(1, Ordering::Relaxed);
        if w >= max_ded {
            DEDICATED_WINDOWS.fetch_sub(1, Ordering::Relaxed);
            return None;
        }
        DEDICATED_BYTES.fetch_add(bytes, Ordering::Relaxed);
        dedicated = true;
    } else {
        return None;
    }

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

    if !LOGGED_INIT.swap(true, Ordering::Relaxed) {
        tracing::info!(
            coherent_mb = shared_cap >> 20,
            uma_windows = max_ded,
            coherent_heap_window_mb = dedicated_heap_window_mb(),
            first_bytes = bytes,
            dedicated,
            "uma: zero-copy driver heap active (OpenExistingHeapFromAddress1)"
        );
    }

    Some(UmaPlaced {
        buffer,
        heap,
        gpu,
        aligned_bytes: bytes,
        dedicated,
    })
}

pub(crate) fn release(aligned_bytes: u64, dedicated: bool) {
    if dedicated {
        DEDICATED_WINDOWS.fetch_sub(1, Ordering::Relaxed);
        DEDICATED_BYTES.fetch_sub(aligned_bytes, Ordering::Relaxed);
    } else {
        SHARED_BYTES.fetch_sub(aligned_bytes, Ordering::Relaxed);
    }
}
