use std::ffi::c_void;
use std::fmt::Write as _;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::{GUID, HRESULT, IUnknown, Interface};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub(crate) enum Pool {
    Streamed = 0,
    Textures,
    Copies,
    FedHeap,
    Geometry,
    RayTracing,
    Bind,
    FrameGen,
    Sharpen,
    Upload,
    ReadBack,
    Diagnostics,
    AliasPool,
}

pub(crate) const POOLS: [Pool; 13] = [
    Pool::Streamed,
    Pool::Textures,
    Pool::Copies,
    Pool::FedHeap,
    Pool::Geometry,
    Pool::RayTracing,
    Pool::Bind,
    Pool::FrameGen,
    Pool::Sharpen,
    Pool::Upload,
    Pool::ReadBack,
    Pool::Diagnostics,
    Pool::AliasPool,
];
const N: usize = POOLS.len();

impl Pool {
    pub(crate) fn name(self) -> &'static str {
        let (key, fallback) = match self {
            Pool::Streamed => ("pool.streamed", "streamed textures"),
            Pool::Textures => ("pool.textures", "texture objects"),
            Pool::Copies => ("pool.copies", "title memory copies"),
            Pool::FedHeap => ("pool.fed_heap", "fed graphics heap"),
            Pool::Geometry => ("pool.geometry", "geometry pieces"),
            Pool::RayTracing => ("pool.ray_tracing", "ray tracing"),
            Pool::Bind => ("pool.bind", "bind scratch, tables"),
            Pool::FrameGen => ("pool.frame_gen", "frame generation"),
            Pool::Sharpen => ("pool.sharpen", "sharpening"),
            Pool::Upload => ("pool.upload", "upload, staging"),
            Pool::ReadBack => ("pool.read_back", "read-backs"),
            Pool::Diagnostics => ("pool.diagnostics", "diagnostics"),
            Pool::AliasPool => ("pool.alias_pool", "alias pool, shared"),
        };
        crate::System::I18n::lookup(key).unwrap_or(fallback)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub(crate) enum Place {
    Card = 0,
    Pc = 1,
}

#[inline(always)]
pub(crate) fn place_of(heap: &D3D12_HEAP_PROPERTIES) -> Place {
    match heap.Type {
        D3D12_HEAP_TYPE_DEFAULT | D3D12_HEAP_TYPE_GPU_UPLOAD => Place::Card,
        D3D12_HEAP_TYPE_CUSTOM if heap.MemoryPoolPreference == D3D12_MEMORY_POOL_L1 => Place::Card,
        _ => Place::Pc,
    }
}

static BYTES: [[AtomicU64; 2]; N] = [const { [const { AtomicU64::new(0) }; 2] }; N];
static HEAPS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static IN_HEAPS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static UNTAGGED: AtomicU64 = AtomicU64::new(0);

#[inline(always)]
fn add(pool: Pool, place: Place, bytes: u64) {
    BYTES[pool as usize][place as usize].fetch_add(bytes, Ordering::Relaxed);
}

#[inline(always)]
fn sub(pool: usize, place: usize, bytes: u64) {
    BYTES[pool][place].fetch_sub(bytes, Ordering::Relaxed);
}

#[inline]
pub(crate) fn committed(pool: Pool, heap: &D3D12_HEAP_PROPERTIES, resource: &ID3D12Resource) {
    // SAFETY: live D3D12 resource.
    let desc = unsafe { resource.GetDesc() };
    let bytes = if desc.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER {
        desc.Width.next_multiple_of(64 << 10)
    } else {
        let Some(host) = crate::Graphics::Host::host() else {
            return;
        };
        // SAFETY: live D3D12 device.
        unsafe { host.device.GetResourceAllocationInfo(0, &[desc]).SizeInBytes }
    };
    tag(resource, pool, place_of(heap), bytes);
}

#[inline]
pub(crate) fn heap(pool: Pool, heap: &ID3D12Heap) {
    // SAFETY: live D3D12 heap.
    let desc = unsafe { heap.GetDesc() };
    tag(heap, pool, place_of(&desc.Properties), desc.SizeInBytes);
}

#[inline(always)]
pub(crate) fn heap_of_pieces(place: Place, bytes: u64) {
    HEAPS[place as usize].fetch_add(bytes, Ordering::Relaxed);
}

#[inline(always)]
pub(crate) fn heap_of_pieces_gone(place: Place, bytes: u64) {
    HEAPS[place as usize].fetch_sub(bytes, Ordering::Relaxed);
}

#[inline(always)]
pub(crate) fn piece(pool: Pool, place: Place, bytes: u64) {
    add(pool, place, bytes);
    IN_HEAPS[place as usize].fetch_add(bytes, Ordering::Relaxed);
}

#[inline(always)]
pub(crate) fn piece_back(pool: Pool, place: Place, bytes: u64) {
    sub(pool as usize, place as usize, bytes);
    IN_HEAPS[place as usize].fetch_sub(bytes, Ordering::Relaxed);
}

#[cold]
#[inline(never)]
fn warn_untagged(e: windows::core::Error, pool: Pool, bytes: u64) {
    if UNTAGGED.fetch_add(1, Ordering::Relaxed) == 0 {
        tracing::warn!(
            error = %e,
            pool = pool.name(),
            bytes,
            "memory account: a host object takes no private data and is not counted (said once; counted)"
        );
    }
}

fn tag(object: &ID3D12Object, pool: Pool, place: Place, bytes: u64) {
    let tag = Box::into_raw(Box::new(Tag {
        methods: &METHODS,
        refs: AtomicU32::new(1),
        pool,
        place,
        bytes,
    }));
    // SAFETY: `Tag` begins with a valid `IUnknown`-compatible vtable pointer.
    let unknown = unsafe { IUnknown::from_raw(tag.cast()) };

    add(pool, place, bytes);
    // SAFETY: live D3D12 object; COM takes its own reference.
    if let Err(e) = unsafe { object.SetPrivateDataInterface(&KEY, &unknown) } {
        warn_untagged(e, pool, bytes);
    }
}

#[repr(C)]
struct Tag {
    methods: &'static Methods,
    refs: AtomicU32,
    pool: Pool,
    place: Place,
    bytes: u64,
}

#[repr(C)]
struct Methods {
    query: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

static METHODS: Methods = Methods {
    query: Tag::query,
    add_ref: Tag::add_ref,
    release: Tag::release,
};

const KEY: GUID = GUID::from_u128(0x2b7e_41c9_d305_4a86_b1f2_6c0e_93a5_d71b);

impl Tag {
    unsafe extern "system" fn query(
        this: *mut c_void,
        iid: *const GUID,
        out: *mut *mut c_void,
    ) -> HRESULT {
        if out.is_null() {
            return windows::Win32::Foundation::E_POINTER;
        }
        // SAFETY: `this` is a live `Tag` and `out` is verified non-null.
        unsafe {
            if !iid.is_null() && *iid == IUnknown::IID {
                Tag::add_ref(this);
                *out = this;
                return windows::Win32::Foundation::S_OK;
            }
            *out = std::ptr::null_mut();
        }
        windows::Win32::Foundation::E_NOINTERFACE
    }

    unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
        // SAFETY: `this` is a live `Tag`.
        unsafe { &*this.cast::<Tag>() }
            .refs
            .fetch_add(1, Ordering::Relaxed)
            + 1
    }

    unsafe extern "system" fn release(this: *mut c_void) -> u32 {
        // SAFETY: `this` is a live `Tag`.
        let left = unsafe { &*this.cast::<Tag>() }
            .refs
            .fetch_sub(1, Ordering::AcqRel)
            - 1;
        if left == 0 {
            // SAFETY: last reference; paired with `Box::into_raw` in `tag`.
            let tag = unsafe { Box::from_raw(this.cast::<Tag>()) };
            sub(tag.pool as usize, tag.place as usize, tag.bytes);
        }
        left
    }
}

pub(crate) struct Account {
    pub(crate) pools: [[u64; 2]; N],
    pub(crate) free: [u64; 2],
    pub(crate) streamed_free: u64,
}

impl Account {
    #[inline]
    pub(crate) fn total(&self, place: Place) -> u64 {
        self.pools.iter().map(|p| p[place as usize]).sum::<u64>() + self.free[place as usize]
    }

    pub(crate) fn largest(&self, place: Place) -> Vec<(Pool, u64)> {
        let mut pools: Vec<(Pool, u64)> = POOLS
            .iter()
            .filter_map(|&p| {
                let b = self.pools[p as usize][place as usize];
                (b > 0).then_some((p, b))
            })
            .collect();
        pools.sort_unstable_by_key(|&(_, b)| std::cmp::Reverse(b));
        pools
    }
}

pub(crate) fn now() -> Account {
    let mut pools = [[0u64; 2]; N];
    for (p, bytes) in pools.iter_mut().zip(&BYTES) {
        *p = [
            bytes[0].load(Ordering::Relaxed),
            bytes[1].load(Ordering::Relaxed),
        ];
    }
    let free_of = |i: usize| {
        HEAPS[i]
            .load(Ordering::Relaxed)
            .saturating_sub(IN_HEAPS[i].load(Ordering::Relaxed))
    };
    let mut free = [free_of(0), free_of(1)];
    let [heaps, taken] = crate::Graphics::TextureHeap::bytes().unwrap_or_default();
    let streamed_free = heaps.saturating_sub(taken);
    pools[Pool::Streamed as usize][Place::Card as usize] += taken;
    free[Place::Card as usize] += streamed_free;
    Account {
        pools,
        free,
        streamed_free,
    }
}

static TITLE_WC_HEAP: AtomicU64 = AtomicU64::new(0);

#[inline(always)]
pub fn title_wc_heap(allocator: usize) {
    TITLE_WC_HEAP.store(allocator as u64, Ordering::Relaxed);
}

#[inline]
fn title_wc_heap_use() -> Option<[u64; 3]> {
    let allocator = TITLE_WC_HEAP.load(Ordering::Relaxed) as usize;
    if allocator == 0 {
        return None;
    }
    // SAFETY: static allocator object in app image.
    Some([88, 48, 128].map(|at| unsafe { ((allocator + at) as *const u64).read_volatile() }))
}

const EVERY: Duration = Duration::from_secs(30);
const WARN_EVERY: Duration = Duration::from_secs(5);

static START: OnceLock<Instant> = OnceLock::new();
static WRITTEN: AtomicU64 = AtomicU64::new(0);
static WARNED: AtomicU64 = AtomicU64::new(0);
static OVER: AtomicBool = AtomicBool::new(false);

#[cold]
#[inline(never)]
fn warn_over_budget(own: [u64; 4], shared: [u64; 4]) {
    let mb = |b: u64| b >> 20;
    tracing::warn!(
        "video memory: the card's own memory in use {} of a budget of {} MB ({} MB past its budget; \
         shared in use {} of {} MB)",
        mb(own[1]),
        mb(own[0]),
        mb(own[1].saturating_sub(own[0])),
        mb(shared[1]),
        mb(shared[0]),
    );
}

pub(crate) fn second() {
    let start = *START.get_or_init(Instant::now);
    let now = start.elapsed().as_millis() as u64;
    let groups = crate::Graphics::Host::host().and_then(|h| h.video_memory_groups());
    let over = groups.is_some_and(|[own, _]| own[0] > 0 && own[1] > own[0]);
    let was_over = OVER.swap(over, Ordering::Relaxed);
    let passed = over && !was_over;
    if over {
        let last_warn = WARNED.load(Ordering::Relaxed);
        if passed
            || last_warn == 0
            || now.saturating_sub(last_warn) >= WARN_EVERY.as_millis() as u64
        {
            WARNED.store(now.max(1), Ordering::Relaxed);
            if let Some([own, shared]) = groups {
                warn_over_budget(own, shared);
            }
        }
    }
    if !tracing::enabled!(tracing::Level::DEBUG) {
        return;
    }
    if !passed && now < WRITTEN.load(Ordering::Relaxed) + EVERY.as_millis() as u64 {
        return;
    }
    WRITTEN.store(now, Ordering::Relaxed);
    line(groups, passed);
}

#[cold]
#[inline(never)]
fn line(groups: Option<[[u64; 4]; 2]>, passed: bool) {
    let mb = |b: u64| b >> 20;
    let a = now();
    let kept = crate::Graphics::Mips::kept_bytes();
    let format_list = |place: Place| {
        let largest = a.largest(place);
        let mut s = String::with_capacity(largest.len() * 32);
        for (idx, &(p, b)) in largest.iter().enumerate() {
            if idx != 0 {
                s.push_str(", ");
            }
            if p == Pool::Streamed {
                let _ = write!(s, "{} {} (kept mip textures {})", p.name(), mb(b), mb(kept));
            } else {
                let _ = write!(s, "{} {}", p.name(), mb(b));
            }
        }
        s
    };
    let card = a.total(Place::Card);
    let system = groups.map_or_else(
        || "the system reports no figures".to_owned(),
        |[own, shared]| {
            format!(
                "the system's count: the card's own memory in use {} of a budget of {}, the PC's shared with the card in \
                 use {} of {}; on the card and in no pool (the runtime's and the driver's, DLSS's, the swap chain, \
                 pipelines, descriptor heaps): {}",
                mb(own[1]),
                mb(own[0]),
                mb(shared[1]),
                mb(shared[0]),
                (own[1] as i64 - card as i64) / (1 << 20)
            )
        },
    );
    tracing::debug!(
        "runtime memory on the host device, MB{}: on the card {}: {}; free in runtime heaps there {} (of it in the \
         streamed textures' heaps {}); in the PC's memory {}: {}; free in runtime heaps there {}; {}{}{}{}",
        if passed {
            ", as the card's use passes its budget"
        } else {
            ""
        },
        mb(card),
        format_list(Place::Card),
        mb(a.free[0]),
        mb(a.streamed_free),
        mb(a.total(Place::Pc)),
        format_list(Place::Pc),
        mb(a.free[1]),
        system,
        match title_wc_heap_use() {
            Some([used, size, largest]) if size > 0 => format!(
                "; app write-combined heap: {} of {} handed out, its largest allocation {}{}",
                mb(used),
                mb(size),
                mb(largest),
                match crate::Graphics::Wcdemand::figures() {
                    Some((
                        [now, most, outside, refused],
                        [commits, commit_ms, decommits, decommit_ms],
                    )) => format!(
                        ", committed for it {} (at most {}), {outside} pages committed for an access outside an \
                         allocation, {refused} commits refused, {commits:.1} commits ({commit_ms:.3} ms) and \
                         {decommits:.1} decommits ({decommit_ms:.3} ms) a frame",
                        mb(now),
                        mb(most)
                    ),
                    None => ", committed whole".to_owned(),
                }
            ),
            _ => String::new(),
        },
        match UNTAGGED.load(Ordering::Relaxed) {
            0 => String::new(),
            n => format!("; {n} objects not counted (they took no private data)"),
        },
        crate::Graphics::CardMemory::line(&a, kept)
    );
}
