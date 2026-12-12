use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::core::{GUID, HRESULT, IUnknown, Interface};

const HEAP: u64 = 128 << 20;
// Heaps start small and grow while new ones are being made in quick succession (streaming
// while driving or turning), so there are fewer driver calls then and no bigger heaps
// held while little is asked for. See [`grown`].
const PC_HEAP_SMALL_RAM: u64 = 16 << 20;
const CARD_HEAP_SMALL_VRAM: u64 = 16 << 20;
/// Most doublings of a small heap: 16 MB up to 64 MB.
const MOST_GROWTH: u64 = 2;
/// Heaps made closer together than this grow the next one.
const GROW_WITHIN_US: u64 = 1_000_000;
/// After this long without a new heap the size is back to the base.
const SHRINK_AFTER_US: u64 = 5_000_000;
const SMALL_VRAM_THRESHOLD: u64 = 7680 << 20;
const LOW_AVAIL_RAM: u64 = 6 << 30;
/// An empty heap is kept this long before it is given back (one per kind is kept
/// for good unless memory is short), so streaming does not make and drop heaps in turn.
const SPARE_IDLE: Duration = Duration::from_secs(20);
const MOST: u64 = 32 << 20;
const STEP: u64 = 64 << 10;

#[inline]
fn heap_size_for(kind: Kind, len: u64) -> u64 {
    let base = if kind != Kind::Card {
        PC_HEAP_SMALL_RAM
    } else if crate::Graphics::CardMemory::figures()
        .is_some_and(|f| f.budget > 0 && f.budget < SMALL_VRAM_THRESHOLD)
    {
        CARD_HEAP_SMALL_VRAM
    } else {
        return HEAP.max(len);
    };
    grown(kind, base).max(len)
}

/// `base` doubled once for each heap of this kind made within [`GROW_WITHIN_US`] of the
/// last, up to [`MOST_GROWTH`] times; back to `base` after [`SHRINK_AFTER_US`] without one.
/// Called once per heap made.
fn grown(kind: Kind, base: u64) -> u64 {
    static LAST_US: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
    static STEP: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
    let k = kind as usize;
    let now = crate::Graphics::Host::now_us().max(1);
    let last = LAST_US[k].swap(now, Ordering::Relaxed);
    let since = now.saturating_sub(last);
    let step = if last == 0 || since >= SHRINK_AFTER_US {
        0
    } else if since < GROW_WITHIN_US {
        (STEP[k].load(Ordering::Relaxed) + 1).min(MOST_GROWTH)
    } else {
        STEP[k].load(Ordering::Relaxed)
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

static POOLS: Mutex<[Pool; 4]> = Mutex::new([
    Pool {
        heaps: Vec::new(),
        refused: false,
    },
    Pool {
        heaps: Vec::new(),
        refused: false,
    },
    Pool {
        heaps: Vec::new(),
        refused: false,
    },
    Pool {
        heaps: Vec::new(),
        refused: false,
    },
]);

static COUNT: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

#[inline(always)]
fn pools() -> std::sync::MutexGuard<'static, [Pool; 4]> {
    POOLS.lock().unwrap_or_else(|e| e.into_inner())
}

#[track_caller]
fn take(device: &ID3D12Device, kind: Kind, len: u64) -> Option<(ID3D12Heap, usize, u64)> {
    {
        let mut pools = pools();
        let pool = &mut pools[kind as usize];
        let mut best: Option<(u64, usize, u64, u64)> = None;
        for (i, slot) in pool.heaps.iter().enumerate() {
            let Some(h) = slot.as_ref() else { continue };
            if h.free_bytes < len {
                continue;
            }
            if best.is_some_and(|(best_free, ..)| h.free_bytes >= best_free) {
                continue;
            }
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

    // A heap made ahead (cleared on the ahead thread) when one is ready and large enough;
    // else one made here.
    let ready = {
        let mut ready = ready();
        match ready[kind as usize].take() {
            Some((heap, size)) if size >= len => Some((heap, size)),
            other => {
                ready[kind as usize] = other;
                None
            }
        }
    };
    let (heap, heap_size) = match ready {
        Some(found) => {
            COUNT_AHEAD_TAKEN.fetch_add(1, Ordering::Relaxed);
            found
        }
        None => {
            let size = heap_size_for(kind, len);
            let Some(heap) = make_heap(device, kind, size) else {
                let mut pools = pools();
                let pool = &mut pools[kind as usize];
                if !pool.refused {
                    pool.refused = true;
                    tracing::warn!(
                        kind = kind as usize,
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
    let mut pools = pools();
    let pool = &mut pools[kind as usize];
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

/// Makes (and the driver clears) a heap of placed buffers of `size` bytes.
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
    // SAFETY: valid heap description on live device.
    let made = unsafe { device.CreateHeap(&desc, &mut heap) };
    let heap = made.ok().and(heap)?;
    crate::Graphics::Made::at("heap of placed buffers", size);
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

/// One heap of each kind made ahead of need, with its size.
static READY: Mutex<[Option<(ID3D12Heap, u64)>; 4]> = Mutex::new([None, None, None, None]);
/// A heap of this kind is being made ahead.
static MAKING_AHEAD: [AtomicBool; 4] = [const { AtomicBool::new(false) }; 4];
/// Heaps taken ready-made.
static COUNT_AHEAD_TAKEN: AtomicU64 = AtomicU64::new(0);

#[inline(always)]
fn ready() -> std::sync::MutexGuard<'static, [Option<(ID3D12Heap, u64)>; 4]> {
    READY.lock().unwrap_or_else(|e| e.into_inner())
}

/// Has the next heap of this kind made on the ahead thread, so the thread that needs it
/// takes it ready (made and cleared) instead of waiting on the driver. Not while memory is
/// short: then heaps are made only when needed.
fn make_ahead(device: &ID3D12Device, kind: Kind) {
    use std::sync::OnceLock;
    use std::sync::mpsc::{Sender, channel};
    let k = kind as usize;
    if ready()[k].is_some() {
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
                        let mut ready = ready();
                        let slot = &mut ready[kind as usize];
                        if slot.is_none() {
                            *slot = Some((heap, size));
                        } else {
                            drop(ready);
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
    let do_sweep = {
        static LAST_SWEEP_US: AtomicU64 = AtomicU64::new(0);
        let now_us = crate::Graphics::Host::now_us();
        let prev = LAST_SWEEP_US.load(Ordering::Relaxed);
        (prev == 0 || now_us.saturating_sub(prev) >= 2_000_000)
            && LAST_SWEEP_US
                .compare_exchange(prev, now_us.max(1), Ordering::Relaxed, Ordering::Relaxed)
                .is_ok()
    };

    let released: Vec<(usize, Heap)> = {
        let mut pools = pools();
        let mut out = Vec::new();
        let mut now: Option<Instant> = None;
        let mut low_ram: Option<bool> = None;

        {
            let pool = &mut pools[kind];
            let became_empty = if let Some(Some(h)) = pool.heaps.get_mut(heap) {
                h.free_bytes += len;
                if let Some((&before, &n)) = h.free.range(..at).next_back()
                    && before + n == at
                {
                    h.free.remove(&before);
                    at = before;
                    len += n;
                }
                if let Some(&n) = h.free.get(&(at + len)) {
                    h.free.remove(&(at + len));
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

            if became_empty {
                let other_empty = pool
                    .heaps
                    .iter()
                    .enumerate()
                    .any(|(i, slot)| i != heap && slot.as_ref().is_some_and(Heap::empty));
                let vram_over_target = kind == Kind::Card as usize
                    && crate::Graphics::CardMemory::figures().is_some_and(|f| f.used > f.target());
                let release_now = other_empty
                    || vram_over_target
                    || (kind != Kind::Card as usize && *low_ram.get_or_insert_with(low_physical_ram));
                if release_now && let Some(h) = pool.heaps[heap].take() {
                    out.push((kind, h));
                }
            }
        }

        if do_sweep {
            let now = *now.get_or_insert_with(Instant::now);
            let low_ram = *low_ram.get_or_insert_with(low_physical_ram);
            for (k, pool) in pools.iter_mut().enumerate() {
                let pc_under_pressure = k != Kind::Card as usize && low_ram;
                let card_over_target = k == Kind::Card as usize
                    && crate::Graphics::CardMemory::figures().is_some_and(|f| f.used > f.target());
                let mut spare_kept = pc_under_pressure || card_over_target;
                for slot in &mut pool.heaps {
                    let empty = slot.as_ref().is_some_and(Heap::empty);
                    if empty && !spare_kept {
                        spare_kept = true;
                        continue;
                    }
                    let should_release = slot.as_ref().is_some_and(|h| {
                        h.empty()
                            && (pc_under_pressure
                                || card_over_target
                                || h.empty_since.is_some_and(|t| {
                                    now.saturating_duration_since(t) >= SPARE_IDLE
                                }))
                    });
                    if should_release && let Some(h) = slot.take() {
                        out.push((k, h));
                    }
                }
            }
        }
        out
    };

    for (k, h) in released {
        let place = if k == Kind::Card as usize {
            crate::Graphics::HostMemory::Place::Card
        } else {
            crate::Graphics::HostMemory::Place::Pc
        };
        crate::Graphics::HostMemory::heap_of_pieces_gone(place, h.size);
        COUNT[3].fetch_add(1, Ordering::Relaxed);
        drop_later(h.heap);
    }
}

/// Gives a heap back to the driver on a thread of its own: freeing it is a kernel call
/// that should not hold the thread that freed the last buffer in it.
fn drop_later(heap: ID3D12Heap) {
    use std::sync::OnceLock;
    use std::sync::mpsc::{Sender, channel};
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
        // SAFETY: `this` is a live `Piece` and `out` is verified non-null.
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
        // SAFETY: `this` is a live `Piece`.
        unsafe { &*this.cast::<Piece>() }
            .refs
            .fetch_add(1, Ordering::Relaxed)
            + 1
    }

    unsafe extern "system" fn release(this: *mut c_void) -> u32 {
        // SAFETY: `this` is a live `Piece`.
        let left = unsafe { &*this.cast::<Piece>() }
            .refs
            .fetch_sub(1, Ordering::AcqRel)
            - 1;
        if left == 0 {
            // SAFETY: last reference; paired with `Box::into_raw` in `buffer`.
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
    pool: crate::Graphics::HostMemory::Pool,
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
    // SAFETY: live heap and disjoint offset range `[at, at + len)`.
    let placed = unsafe { device.CreatePlacedResource(&heap, at, &desc, state, None, &mut made) };
    let Some(buffer) = placed.as_ref().ok().and(made) else {
        give(kind as usize, number, at, len);
        warn_placed_buffer_failed(placed.err(), size, kind as usize);
        return None;
    };
    let piece = Box::into_raw(Box::new(Piece {
        methods: &METHODS,
        refs: AtomicU32::new(1),
        pool,
        kind,
        heap: number,
        at,
        len,
    }));
    // SAFETY: `Piece` begins with a valid `IUnknown`-compatible vtable pointer.
    let unknown = unsafe { IUnknown::from_raw(piece.cast()) };
    // SAFETY: live D3D12 buffer; COM takes its own reference.
    if unsafe { buffer.SetPrivateDataInterface(&KEY, &unknown) }.is_err() {
        std::mem::forget(unknown);
        COUNT[2].fetch_add(1, Ordering::Relaxed);
    }

    crate::Graphics::HostMemory::piece(pool, kind.place(), len);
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
    pool: crate::Graphics::HostMemory::Pool,
    len: u64,
) -> Option<Tiles> {
    if len == 0 || (len & (STEP - 1)) != 0 || len > MOST {
        return None;
    }
    let (heap, number, at) = take(device, kind, len)?;
    crate::Graphics::HostMemory::piece(pool, kind.place(), len);
    Some(Tiles {
        heap,
        number,
        at,
        len,
        kind,
        pool,
    })
}

pub(crate) fn counts() -> [u64; 5] {
    let heaps = pools()
        .iter()
        .map(|p| p.heaps.iter().flatten().count() as u64)
        .sum();
    [
        COUNT[0].load(Ordering::Relaxed),
        COUNT[1].load(Ordering::Relaxed),
        COUNT[2].load(Ordering::Relaxed),
        heaps,
        COUNT[3].load(Ordering::Relaxed),
    ]
}
