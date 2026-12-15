use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows::core::{GUID, HRESULT, IUnknown, Interface};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;

const HEAP: u64 = 128 << 20;
const PC_HEAP_SMALL_RAM: u64 = 16 << 20;
const CARD_HEAP_SMALL_VRAM: u64 = 16 << 20;
const MOST_GROWTH: u64 = 2;
const GROW_WITHIN_US: u64 = 1_000_000;
const SHRINK_AFTER_US: u64 = 5_000_000;
const SMALL_VRAM_THRESHOLD: u64 = 9216 << 20;
const LOW_AVAIL_RAM: u64 = 6 << 30;
const SPARE_IDLE: Duration = Duration::from_secs(5);
const SPARE_IDLE_6GB: Duration = Duration::from_secs(3);
const SPARE_IDLE_4GB: Duration = Duration::from_secs(2);

#[inline]
fn spare_idle_for_host() -> Duration
{
    match crate::Graphics::CardMemory::figures()
    {
        Some(f) if f.budget > 0 && f.budget <= (4608 << 20) => SPARE_IDLE_4GB,
        Some(f) if f.budget > 0 && f.budget <= (6656 << 20) => SPARE_IDLE_6GB,
        _ => SPARE_IDLE,
    }
}
const MOST: u64 = 32 << 20;
const STEP: u64 = 64 << 10;

#[inline]
fn max_growth_for_host() -> u64 {
    let budget = crate::Graphics::CardMemory::figures().map_or(0, |f| f.budget);
    if budget > 0 && budget <= (4608 << 20) {
        /*4 GB VRAM tier: keep slabs fixed at 16 MB (no 32 MB doubling) to prevent VRAM jumps.*/
        return 0;
    }
    let small_vram = budget > 0 && budget <= (12 << 30);
    let small_ram = crate::Graphics::Pipeline::host_memory_status()
        .is_some_and(|(total, _, _)| total > 0 && total <= (24 << 30));
    if small_vram || small_ram {
        1
    } else {
        MOST_GROWTH
    }
}

#[inline]
fn is_small_vram_card() -> bool
{
    if let Some(f) = crate::Graphics::CardMemory::figures()
        && f.budget > 0
    {
        return f.budget < SMALL_VRAM_THRESHOLD;
    }
    /*During early boot before CardMemory::figures() is sampled, check DXGI dedicated VRAM so 8 GB cards don't allocate 128 MB slabs on launch.*/
    crate::Graphics::Dxgi::primary_gpu_summary()
        .is_some_and(|(_, dedicated_bytes, _)| dedicated_bytes > 0 && dedicated_bytes < SMALL_VRAM_THRESHOLD)
}

#[inline]
fn heap_size_for(kind: Kind, len: u64) -> u64 {
    let base = if kind != Kind::Card {
        PC_HEAP_SMALL_RAM
    } else if is_small_vram_card()
    {
        CARD_HEAP_SMALL_VRAM
    } else {
        return HEAP.max(len);
    };
    grown(kind, base).max(len)
}

fn grown(kind: Kind, base: u64) -> u64 {
    static LAST_US: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
    static STEP: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
    let k = kind as usize;
    let now = crate::Graphics::Host::now_us().max(1);
    let last = LAST_US[k].swap(now, Ordering::Relaxed);
    let since = now.saturating_sub(last);
    let max_growth = max_growth_for_host();
    let step = if last == 0 || since >= SHRINK_AFTER_US {
        0
    } else if since < GROW_WITHIN_US {
        (STEP[k].load(Ordering::Relaxed) + 1).min(max_growth)
    } else {
        STEP[k].load(Ordering::Relaxed).min(max_growth)
    };
    STEP[k].store(step, Ordering::Relaxed);
    base << step
}

#[inline]
fn low_physical_ram() -> bool {
    static LAST_US: AtomicU64 = AtomicU64::new(0);
    static LOW: AtomicBool = AtomicBool::new(false);
    let now = crate::Graphics::Host::now_us();
    let prev = LAST_US.load(Ordering::Relaxed);
    if (prev == 0 || now.saturating_sub(prev) >= 1_000_000)
        && LAST_US
            .compare_exchange(prev, now.max(1), Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
    {
        let low = crate::Graphics::Host::available_physical_ram()
            .is_some_and(|avail| avail < LOW_AVAIL_RAM);
        LOW.store(low, Ordering::Relaxed);
        return low;
    }
    LOW.load(Ordering::Relaxed)
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub(crate) enum Kind {
    Card = 0,
    Upload = 1,
    ReadBack = 2,
    Shared = 3,
}

impl Kind {
    #[inline(always)]
    const fn place(self) -> crate::Graphics::HostMemory::Place {
        if matches!(self, Kind::Card) {
            crate::Graphics::HostMemory::Place::Card
        } else {
            crate::Graphics::HostMemory::Place::Pc
        }
    }
}

struct Heap {
    heap: ID3D12Heap,
    size: u64,
    free: BTreeMap<u64, u64>,
    free_bytes: u64,
    empty_since: Option<Instant>,
}

impl Heap {
    #[inline(always)]
    fn empty(&self) -> bool {
        self.free_bytes == self.size
    }
}

#[derive(Default)]
struct Pool {
    heaps: Vec<Option<Heap>>,
    refused: bool,
}
// SAFETY: D3D12 heaps are free-threaded.
unsafe impl Send for Pool {}

// Optimization 1: Cache-line padded independent mutexes for each Kind!
// Previously, all 4 kinds contended on a single global Mutex. Now, Card, Upload,
// ReadBack, and Shared have isolated locks and independent cache lines, eliminating
// lock contention across different memory types during heavy parallel streaming.
#[repr(align(64))]
struct AlignedPool(Mutex<Pool>);

static POOLS: [AlignedPool; 4] = [
    AlignedPool(Mutex::new(Pool { heaps: Vec::new(), refused: false })),
    AlignedPool(Mutex::new(Pool { heaps: Vec::new(), refused: false })),
    AlignedPool(Mutex::new(Pool { heaps: Vec::new(), refused: false })),
    AlignedPool(Mutex::new(Pool { heaps: Vec::new(), refused: false })),
];

static COUNT: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

#[inline(always)]
fn pool(kind: usize) -> std::sync::MutexGuard<'static, Pool> {
    POOLS[kind].0.lock().unwrap_or_else(|e| e.into_inner())
}

#[track_caller]
fn take(device: &ID3D12Device, kind: Kind, len: u64) -> Option<(ID3D12Heap, usize, u64)> {
    let k = kind as usize;
    {
        let mut pool = pool(k);
        let mut best: Option<(u64, usize, u64, u64)> = None;
        for (i, slot) in pool.heaps.iter().enumerate() {
            let Some(h) = slot.as_ref() else { continue };
            if h.free_bytes < len {
                continue;
            }
            if best.is_some_and(|(best_free, ..)| h.free_bytes >= best_free) {
                continue;
            }
            // Note: Iterating BTreeMap can be slightly slow if heavily fragmented, 
            // but D3D12 placed buffers typically have few free blocks due to coalescing.
            if let Some((&at, &n)) = h.free.iter().find(|&(_, &n)| n >= len) {
                best = Some((h.free_bytes, i, at, n));
            }
        }
        if let Some((_, i, at, n)) = best
            && let Some(h) = pool.heaps[i].as_mut()
        {
            h.free.remove(&at);
            if n > len {
                h.free.insert(at + len, n - len);
            }
            h.free_bytes -= len;
            h.empty_since = None;
            return Some((h.heap.clone(), i, at));
        }
        if pool.refused {
            return None;
        }
    }

    // Optimization 2: Isolate ReadyMutex from Pools. Only lock the single kind's slot.
    let ready_heap = {
        let mut ready_slot = ready(k);
        match ready_slot.take() {
            Some((heap, size)) if size >= len => Some((heap, size)),
            other => {
                *ready_slot = other;
                None
            }
        }
    };

    let (heap, heap_size) = match ready_heap {
        Some(found) => {
            COUNT_AHEAD_TAKEN.fetch_add(1, Ordering::Relaxed);
            found
        }
        None => {
            let size = heap_size_for(kind, len);
            let Some(heap) = make_heap(device, kind, size) else {
                let mut pool = pool(k);
                if !pool.refused {
                    pool.refused = true;
                    tracing::warn!(
                        kind = k,
                        "no heap for placed buffers: buffers of this kind are committed from now on"
                    );
                }
                return None;
            };
            (heap, size)
        }
    };

    make_ahead(device, kind);

    let mut free = BTreeMap::new();
    if heap_size > len {
        free.insert(len, heap_size - len);
    }
    let made = Heap {
        heap: heap.clone(),
        size: heap_size,
        free,
        free_bytes: heap_size - len,
        empty_since: None,
    };

    let mut pool = pool(k);
    let number = match pool.heaps.iter().position(Option::is_none) {
        Some(i) => {
            pool.heaps[i] = Some(made);
            i
        }
        None => {
            pool.heaps.push(Some(made));
            pool.heaps.len() - 1
        }
    };
    Some((heap, number, 0))
}

fn make_heap(device: &ID3D12Device, kind: Kind, size: u64) -> Option<ID3D12Heap> {
    let desc = D3D12_HEAP_DESC {
        SizeInBytes: size,
        Properties: match kind {
            Kind::Card => D3D12_HEAP_PROPERTIES {
                Type: D3D12_HEAP_TYPE_DEFAULT,
                ..Default::default()
            },
            Kind::Upload => D3D12_HEAP_PROPERTIES {
                Type: D3D12_HEAP_TYPE_UPLOAD,
                ..Default::default()
            },
            Kind::ReadBack => D3D12_HEAP_PROPERTIES {
                Type: D3D12_HEAP_TYPE_READBACK,
                ..Default::default()
            },
            Kind::Shared => D3D12_HEAP_PROPERTIES {
                Type: D3D12_HEAP_TYPE_CUSTOM,
                CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_WRITE_BACK,
                MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
                ..Default::default()
            },
        },
        Alignment: 0,
        Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS,
    };
    let mut heap: Option<ID3D12Heap> = None;
    let made = unsafe { device.CreateHeap(&desc, &mut heap) };
    let heap = made.ok().and(heap)?;
    crate::Graphics::Made::at("heap of placed buffers", size);
    crate::System::DebugMode::record_heap_alloc(size);
    crate::Graphics::HostMemory::heap_of_pieces(kind.place(), size);
    crate::Graphics::Residency::set_heap(
        device,
        &heap,
        if kind == Kind::Card {
            crate::Graphics::Residency::Priority::Critical
        } else {
            crate::Graphics::Residency::Priority::Low
        },
    );
    crate::Graphics::Host::name(&heap, || "a heap of placed buffers".into());
    Some(heap)
}

#[repr(align(64))]
struct AlignedReady(Mutex<Option<(ID3D12Heap, u64)>>);

static READY: [AlignedReady; 4] = [
    AlignedReady(Mutex::new(None)),
    AlignedReady(Mutex::new(None)),
    AlignedReady(Mutex::new(None)),
    AlignedReady(Mutex::new(None)),
];
static MAKING_AHEAD: [AtomicBool; 4] = [const { AtomicBool::new(false) }; 4];
static COUNT_AHEAD_TAKEN: AtomicU64 = AtomicU64::new(0);

#[inline(always)]
fn ready(kind: usize) -> std::sync::MutexGuard<'static, Option<(ID3D12Heap, u64)>> {
    READY[kind].0.lock().unwrap_or_else(|e| e.into_inner())
}

fn make_ahead(device: &ID3D12Device, kind: Kind) {
    use std::sync::mpsc::{channel, Sender};
    use std::sync::OnceLock;
    let k = kind as usize;
    if ready(k).is_some() {
        return;
    }
    let short = if kind == Kind::Card {
        crate::Graphics::CardMemory::figures().is_some_and(|f| f.used > f.target())
    } else {
        low_physical_ram()
    };
    if short || MAKING_AHEAD[k].swap(true, Ordering::AcqRel) {
        return;
    }
    static TO: OnceLock<Option<Mutex<Sender<(ID3D12Device, Kind)>>>> = OnceLock::new();
    let to = TO.get_or_init(|| {
        let (tx, rx) = channel::<(ID3D12Device, Kind)>();
        std::thread::Builder::new()
            .name("heap ahead".into())
            .spawn(move || {
                for (device, kind) in rx {
                    let size = heap_size_for(kind, 0);
                    if let Some(heap) = make_heap(&device, kind, size) {
                        let k_idx = kind as usize;
                        let mut slot = ready(k_idx);
                        if slot.is_none() {
                            *slot = Some((heap, size));
                        } else {
                            drop(slot);
                            crate::Graphics::HostMemory::heap_of_pieces_gone(kind.place(), size);
                            drop_later(heap);
                        }
                    }
                    MAKING_AHEAD[kind as usize].store(false, Ordering::Release);
                }
            })
            .ok()
            .map(|_| Mutex::new(tx))
    });
    let sent = to
        .as_ref()
        .is_some_and(|tx| tx.lock().unwrap_or_else(|e| e.into_inner()).send((device.clone(), kind)).is_ok());
    if !sent {
        MAKING_AHEAD[k].store(false, Ordering::Release);
    }
}

#[inline]
fn give(kind: usize, heap: usize, at: u64, len: u64) {
    put_back(kind, heap, at, len);
    COUNT[1].fetch_add(1, Ordering::Relaxed);
}

fn put_back(kind: usize, heap: usize, mut at: u64, mut len: u64) {
    // Optimization 3: Avoid checking timestamps/sweeping across all pools simultaneously.
    // Sweep is now per-kind, keeping the lock held for the minimum possible duration.
    let do_sweep = {
        static LAST_SWEEP_US: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
        let now_us = crate::Graphics::Host::now_us();
        let prev = LAST_SWEEP_US[kind].load(Ordering::Relaxed);
        (prev == 0 || now_us.saturating_sub(prev) >= 2_000_000)
            && LAST_SWEEP_US[kind]
                .compare_exchange(prev, now_us.max(1), Ordering::Relaxed, Ordering::Relaxed)
                .is_ok()
    };

    let mut released: Vec<Heap> = Vec::new();
    let mut dropped_ready: Option<(ID3D12Heap, u64)> = None;
    {
        let mut pool = pool(kind);
        let mut now: Option<Instant> = None;
        let mut low_ram: Option<bool> = None;

        let became_empty = if let Some(Some(h)) = pool.heaps.get_mut(heap) {
            h.free_bytes += len;
            if let Some((&before, &n)) = h.free.range(..at).next_back()
                && before + n == at
            {
                h.free.remove(&before);
                at = before;
                len += n;
            }
            if let Some(n) = h.free.remove(&(at + len)) {
                len += n;
            }
            h.free.insert(at, len);
            if h.empty() {
                h.empty_since = Some(*now.get_or_insert_with(Instant::now));
                true
            } else {
                false
            }
        } else {
            false
        };

        let mut drop_ahead = false;
        let vram_figs = if kind == Kind::Card as usize {
            crate::Graphics::CardMemory::figures()
        } else {
            None
        };
        let vram_critical = vram_figs.is_some_and(|f| {
            f.budget > 0 && f.used > f.budget.saturating_sub(384 << 20)
        });
        let vram_over_target = vram_figs.is_some_and(|f| f.used > f.target());
        let pc_pressure =
            kind != Kind::Card as usize && *low_ram.get_or_insert_with(low_physical_ram);
        /*Keep up to 4 warm spare heaps (2 when over target, 0 only when critically near DXGI budget) so transient RT/upload/staging slabs are reused instead of triggering 16+ CreateHeap calls per frame.*/
        let max_spares: usize = if vram_critical || pc_pressure {
            0
        } else if vram_over_target {
            2
        } else {
            4
        };
        if became_empty {
            let empty_count = pool
                .heaps
                .iter()
                .filter(|slot| slot.as_ref().is_some_and(Heap::empty))
                .count();
            if vram_critical || pc_pressure {
                drop_ahead = true;
            }
            if empty_count > max_spares
                && let Some(h) = pool.heaps[heap].take()
            {
                released.push(h);
            }
        }

        if do_sweep {
            let now = *now.get_or_insert_with(Instant::now);
            let low_ram = *low_ram.get_or_insert_with(low_physical_ram);
            let pc_under_pressure = kind != Kind::Card as usize && low_ram;
            if pc_under_pressure || vram_critical {
                drop_ahead = true;
            }
            let sweep_keep = if pc_under_pressure || vram_critical {
                0usize
            } else {
                max_spares
            };
            let mut spares_kept = 0usize;
            let spare_idle = spare_idle_for_host();
            for slot in &mut pool.heaps {
                let empty = slot.as_ref().is_some_and(Heap::empty);
                if !empty {
                    continue;
                }
                let idle_expired = slot.as_ref().is_some_and(|h| {
                    h.empty_since
                        .is_some_and(|t| now.saturating_duration_since(t) >= spare_idle)
                });
                if !pc_under_pressure && !vram_critical && spares_kept < sweep_keep && !idle_expired {
                    spares_kept += 1;
                    continue;
                }
                if let Some(h) = slot.take() {
                    released.push(h);
                }
            }
        }
        drop(pool);
        if drop_ahead {
            dropped_ready = ready(kind).take();
        }
    }

    let place = if kind == Kind::Card as usize {
        crate::Graphics::HostMemory::Place::Card
    } else {
        crate::Graphics::HostMemory::Place::Pc
    };

    if let Some((heap, size)) = dropped_ready {
        crate::Graphics::HostMemory::heap_of_pieces_gone(place, size);
        COUNT[3].fetch_add(1, Ordering::Relaxed);
        drop_later(heap);
    }

    for h in released {
        crate::Graphics::HostMemory::heap_of_pieces_gone(place, h.size);
        COUNT[3].fetch_add(1, Ordering::Relaxed);
        drop_later(h.heap);
    }
}

fn drop_later(heap: ID3D12Heap) {
    use std::sync::mpsc::{channel, Sender};
    use std::sync::OnceLock;
    static TO: OnceLock<Option<Mutex<Sender<ID3D12Heap>>>> = OnceLock::new();
    let to = TO.get_or_init(|| {
        let (tx, rx) = channel::<ID3D12Heap>();
        std::thread::Builder::new()
            .name("heap release".into())
            .spawn(move || {
                for heap in rx {
                    drop(heap);
                }
            })
            .ok()
            .map(|_| Mutex::new(tx))
    });
    match to {
        Some(tx) => {
            let sent = tx.lock().unwrap_or_else(|e| e.into_inner()).send(heap);
            if let Err(back) = sent {
                drop(back.0);
            }
        }
        None => drop(heap),
    }
}

#[repr(C)]
struct Piece {
    methods: &'static Methods,
    refs: AtomicU32,
    pool: crate::Graphics::HostMemory::Pool,
    kind: Kind,
    heap: usize,
    at: u64,
    len: u64,
}

#[repr(C)]
struct Methods {
    query: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

static METHODS: Methods = Methods {
    query: Piece::query,
    add_ref: Piece::add_ref,
    release: Piece::release,
};

const KEY: GUID = GUID::from_u128(0x8f3a_2c51_6d0b_4e7a_9c14_5b2e_71d8_a6f3);

impl Piece {
    unsafe extern "system" fn query(
        this: *mut c_void,
        iid: *const GUID,
        out: *mut *mut c_void,
    ) -> HRESULT {
        if out.is_null() {
            return windows::Win32::Foundation::E_POINTER;
        }
        unsafe {
            if !iid.is_null() && *iid == IUnknown::IID {
                Piece::add_ref(this);
                *out = this;
                return windows::Win32::Foundation::S_OK;
            }
            *out = std::ptr::null_mut();
        }
        windows::Win32::Foundation::E_NOINTERFACE
    }

    unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
        unsafe { &*this.cast::<Piece>() }
            .refs
            .fetch_add(1, Ordering::Relaxed)
            + 1
    }

    unsafe extern "system" fn release(this: *mut c_void) -> u32 {
        let left = unsafe { &*this.cast::<Piece>() }
            .refs
            .fetch_sub(1, Ordering::AcqRel)
            - 1;
        if left == 0 {
            let piece = unsafe { Box::from_raw(this.cast::<Piece>()) };
            crate::Graphics::HostMemory::piece_back(piece.pool, piece.kind.place(), piece.len);
            give(piece.kind as usize, piece.heap, piece.at, piece.len);
        }
        left
    }
}

#[cold]
#[inline(never)]
fn warn_placed_buffer_failed(err: Option<windows::core::Error>, size: u64, kind: usize) {
    static SAID: std::sync::Once = std::sync::Once::new();
    if !SAID.is_completed() {
        SAID.call_once(|| {
            tracing::warn!(
                error = ?err,
                size,
                kind,
                "a buffer could not be placed in a heap of ours: committed instead (said once)"
            );
        });
    }
}

#[track_caller]
pub(crate) fn buffer(
    device: &ID3D12Device,
    kind: Kind,
    pool_mem: crate::Graphics::HostMemory::Pool,
    size: u64,
    state: D3D12_RESOURCE_STATES,
    flags: D3D12_RESOURCE_FLAGS,
) -> Option<ID3D12Resource> {
    let width = size.max(1);
    let len = width.next_multiple_of(STEP);
    if len > MOST {
        return None;
    }
    let (heap, number, at) = take(device, kind, len)?;
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: width,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: flags,
        ..Default::default()
    };
    let mut made: Option<ID3D12Resource> = None;
    let placed = unsafe { device.CreatePlacedResource(&heap, at, &desc, state, None, &mut made) };
    let Some(buffer) = placed.as_ref().ok().and(made) else {
        give(kind as usize, number, at, len);
        warn_placed_buffer_failed(placed.err(), size, kind as usize);
        return None;
    };
    let piece = Box::into_raw(Box::new(Piece {
        methods: &METHODS,
        refs: AtomicU32::new(1),
        pool: pool_mem,
        kind,
        heap: number,
        at,
        len,
    }));
    let unknown = unsafe { IUnknown::from_raw(piece.cast()) };
    if unsafe { buffer.SetPrivateDataInterface(&KEY, &unknown) }.is_err() {
        std::mem::forget(unknown);
        COUNT[2].fetch_add(1, Ordering::Relaxed);
    }

    crate::Graphics::HostMemory::piece(pool_mem, kind.place(), len);
    COUNT[0].fetch_add(1, Ordering::Relaxed);
    Some(buffer)
}

pub(crate) struct Tiles {
    heap: ID3D12Heap,
    number: usize,
    at: u64,
    len: u64,
    kind: Kind,
    pool: crate::Graphics::HostMemory::Pool,
}

// SAFETY: D3D12 heaps are free-threaded.
unsafe impl Send for Tiles {}
// SAFETY: as above.
unsafe impl Sync for Tiles {}

impl Tiles {
    #[inline(always)]
    pub(crate) fn heap(&self) -> &ID3D12Heap {
        &self.heap
    }

    #[inline(always)]
    pub(crate) fn at(&self) -> u64 {
        self.at
    }
}

impl Drop for Tiles {
    #[inline]
    fn drop(&mut self) {
        crate::Graphics::HostMemory::piece_back(self.pool, self.kind.place(), self.len);
        put_back(self.kind as usize, self.number, self.at, self.len);
    }
}

pub(crate) fn tiles(
    device: &ID3D12Device,
    kind: Kind,
    pool_mem: crate::Graphics::HostMemory::Pool,
    len: u64,
) -> Option<Tiles> {
    if len == 0 || (len & (STEP - 1)) != 0 || len > MOST {
        return None;
    }
    let (heap, number, at) = take(device, kind, len)?;
    crate::Graphics::HostMemory::piece(pool_mem, kind.place(), len);
    Some(Tiles {
        heap,
        number,
        at,
        len,
        kind,
        pool: pool_mem,
    })
}

pub(crate) fn counts() -> [u64; 5] {
    let mut heaps = 0;
    for k in 0..4 {
        heaps += pool(k).heaps.iter().flatten().count() as u64;
    }
    [
        COUNT[0].load(Ordering::Relaxed),
        COUNT[1].load(Ordering::Relaxed),
        COUNT[2].load(Ordering::Relaxed),
        heaps,
        COUNT[3].load(Ordering::Relaxed),
    ]
}