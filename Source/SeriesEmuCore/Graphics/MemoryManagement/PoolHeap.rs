use std::collections::{BTreeMap, HashMap};
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Once, RwLock, RwLockReadGuard, RwLockWriteGuard};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_FEATURE_D3D12_OPTIONS, D3D12_FEATURE_DATA_D3D12_OPTIONS, D3D12_HEAP_DESC,
    D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS, D3D12_HEAP_FLAG_ALLOW_ONLY_NON_RT_DS_TEXTURES,
    D3D12_HEAP_FLAG_ALLOW_ONLY_RT_DS_TEXTURES, D3D12_HEAP_FLAG_NONE, D3D12_HEAP_FLAGS,
    D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE_DEFAULT, D3D12_MIP_REGION, D3D12_RESOURCE_DESC,
    D3D12_RESOURCE_DESC1, D3D12_RESOURCE_DIMENSION_BUFFER, D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL,
    D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
    D3D12_RESOURCE_HEAP_TIER_2, D3D12_TEXTURE_LAYOUT_ROW_MAJOR, ID3D12Device12, ID3D12Heap,
    ID3D12Resource,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_SAMPLE_DESC};
use windows::core::{GUID, Interface};

const PAGE: usize = 64 << 10;

/// Fast non-cryptographic hasher for integer/handle keys.
#[derive(Default)]
struct FastHasher(u64);

impl Hasher for FastHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = self.0.wrapping_mul(0x517cc1b727220a95).wrapping_add(b as u64);
        }
    }

    #[inline]
    fn write_u64(&mut self, val: u64) {
        self.0 = (self.0 ^ val).wrapping_mul(0x517cc1b727220a95);
    }

    #[inline]
    fn write_usize(&mut self, val: usize) {
        self.write_u64(val as u64);
    }
}

type FastHashMap<K, V> = HashMap<K, V, BuildHasherDefault<FastHasher>>;

struct Member {
    object: usize,
    end: usize,
    desc: D3D12_RESOURCE_DESC,
    casts: Box<[u32]>,
    /// The member has its place in a layout's heap, which it holds for as long as it
    /// lives: a later layout of its range leaves it out ([`lay_out`]).
    placed: AtomicBool,
}

struct Place {
    heap: usize,
    offset: u64,
    desc: D3D12_RESOURCE_DESC,
}

struct Layout {
    range: (usize, usize),
    placement: u64,
    heaps: Vec<ID3D12Heap>,
    places: FastHashMap<usize, Place>,
}

#[derive(Default)]
struct State {
    members: BTreeMap<usize, Member>,
    layouts: Vec<Layout>,
    refused: Vec<(usize, usize, u64)>,
}

// SAFETY: D3D12 COM objects (`ID3D12Heap`) are free-threaded; all structural
// mutations are serialized behind `STATE`'s write lock.
unsafe impl Send for State {}
unsafe impl Sync for State {}

static STATE: RwLock<Option<State>> = RwLock::new(None);
static MEMBER_COUNT: AtomicUsize = AtomicUsize::new(0);

#[inline]
fn read_state() -> RwLockReadGuard<'static, Option<State>> {
    STATE.read().unwrap_or_else(|e| e.into_inner())
}

#[inline]
fn write_state() -> RwLockWriteGuard<'static, Option<State>> {
    STATE.write().unwrap_or_else(|e| e.into_inner())
}

const LAID_OUT: usize = 0;
const PLACED_TEXTURES: usize = 1;
const PLACED_BUFFERS: usize = 2;
const LATE: usize = 3;
const UNLIKE: usize = 4;
const BUSY: usize = 5;
const NO_HEAP: usize = 6;
const REFUSED: usize = 7;
const COUNTS: usize = 8;

static COUNT: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];
static LAST: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

pub(crate) fn member(
    object: usize,
    address: usize,
    end: usize,
    desc: D3D12_RESOURCE_DESC,
    casts: Box<[u32]>,
) {
    if crate::Graphics::Regions::pool_range_of(address).is_none() {
        return;
    }
    let replaced = {
        let mut guard = write_state();
        let state = guard.get_or_insert_with(State::default);
        let prev = state.members.insert(
            address,
            Member {
                object,
                end,
                desc,
                casts,
                placed: AtomicBool::new(false),
            },
        );
        MEMBER_COUNT.store(state.members.len(), Ordering::Release);
        prev
    };
    drop(replaced);
}

pub(crate) fn gone(object: usize, address: usize) {
    if MEMBER_COUNT.load(Ordering::Acquire) == 0 {
        return;
    }
    {
        let guard = read_state();
        let Some(state) = guard.as_ref() else { return };
        if !state
            .members
            .get(&address)
            .is_some_and(|m| m.object == object)
        {
            return;
        }
    }
    let removed = {
        let mut guard = write_state();
        let Some(state) = guard.as_mut() else { return };
        if state
            .members
            .get(&address)
            .is_some_and(|m| m.object == object)
        {
            let prev = state.members.remove(&address);
            MEMBER_COUNT.store(state.members.len(), Ordering::Release);
            prev
        } else {
            None
        }
    };
    drop(removed);
}

#[inline]
pub(crate) fn texture(address: usize, desc: &D3D12_RESOURCE_DESC) -> Option<(ID3D12Heap, u64)> {
    let found = place(address, desc);
    if found.is_some() {
        COUNT[PLACED_TEXTURES].fetch_add(1, Ordering::Relaxed);
    }
    found
}

#[inline]
pub(crate) fn buffer(address: usize, size: u64) -> Option<(ID3D12Heap, u64)> {
    let found = place(address, &buffer_desc(size));
    if found.is_some() {
        COUNT[PLACED_BUFFERS].fetch_add(1, Ordering::Relaxed);
    }
    found
}

#[inline]
pub(crate) fn refused() {
    COUNT[REFUSED].fetch_add(1, Ordering::Relaxed);
}

pub(crate) fn heap_bytes() -> u64
{
    let state = read_state();
    let Some(s) = state.as_ref() else
    {
        return 0;
    };
    let mut total = 0u64;
    for layout in &s.layouts
    {
        for h in &layout.heaps
        {
            // SAFETY: live D3D12 heap; GetDesc is a plain read.
            total = total.saturating_add(unsafe { h.GetDesc() }.SizeInBytes);
        }
    }
    total
}

pub(crate) fn hold(resource: &ID3D12Resource, heap: &ID3D12Heap) -> bool {
    const KEY: GUID = GUID::from_u128(0x8e0b2f64_6c1d_4e57_9a33_51d0c7a4e2b9);
    // SAFETY: valid live COM objects; D3D12 retains a reference to `heap` on `resource`.
    match unsafe { resource.SetPrivateDataInterface(&KEY, heap) } {
        Ok(()) => true,
        Err(err) => {
            log_hold_failure(&err);
            false
        }
    }
}

#[cold]
#[inline(never)]
fn log_hold_failure(err: &windows::core::Error) {
    static WARNED: Once = Once::new();
    WARNED.call_once(|| {
        tracing::warn!(
            error = %err,
            "alias pool: failed to attach backing heap lifetime to placed resource (logged once)"
        );
    });
}

#[inline]
pub(crate) fn buffer_desc(size: u64) -> D3D12_RESOURCE_DESC {
    D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size.max(1),
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    }
}

#[inline]
fn same(a: &D3D12_RESOURCE_DESC, b: &D3D12_RESOURCE_DESC) -> bool {
    a.Dimension == b.Dimension
        && a.Width == b.Width
        && a.Height == b.Height
        && a.DepthOrArraySize == b.DepthOrArraySize
        && a.MipLevels == b.MipLevels
        && a.Format == b.Format
        && a.SampleDesc.Count == b.SampleDesc.Count
        && a.SampleDesc.Quality == b.SampleDesc.Quality
        && a.Flags == b.Flags
}

#[inline]
fn lookup_in_layout(
    layout: &Layout,
    address: usize,
    desc: &D3D12_RESOURCE_DESC,
) -> Option<(ID3D12Heap, u64)> {
    let Some(entry) = layout.places.get(&address) else {
        COUNT[LATE].fetch_add(1, Ordering::Relaxed);
        return None;
    };
    if !same(&entry.desc, desc) {
        COUNT[UNLIKE].fetch_add(1, Ordering::Relaxed);
        return None;
    }
    Some((layout.heaps[entry.heap].clone(), entry.offset))
}

fn place(address: usize, desc: &D3D12_RESOURCE_DESC) -> Option<(ID3D12Heap, u64)> {
    let range = crate::Graphics::Regions::pool_range_of(address)?;
    if !crate::Graphics::CardMemory::share_pool() {
        return None;
    }
    let placement = crate::Graphics::Regions::pool_placements();

    // Fast path: resolve against an existing layout under a shared read lock.
    {
        let guard = read_state();
        let state = guard.as_ref()?;
        if let Some(layout) = state
            .layouts
            .iter()
            .find(|l| l.range == range && l.placement == placement)
        {
            let found = lookup_in_layout(layout, address, desc);
            mark_placed(state, address, found.is_some());
            return found;
        }
    }

    // Slow path: prune obsolete layouts (releasing their heaps outside the lock)
    // and compute the layout for `(range, placement)`.
    let mut retired_layouts = Vec::new();
    let result = {
        let mut guard = write_state();
        let state = guard.as_mut()?;
        let layout_idx = if let Some(idx) = state
            .layouts
            .iter()
            .position(|l| l.range == range && l.placement == placement)
        {
            idx
        } else {
            let live = crate::Graphics::Regions::pool_ranges();
            let mut i = 0;
            while i < state.layouts.len() {
                if state.layouts[i].placement == placement
                    && live.contains(&state.layouts[i].range)
                {
                    i += 1;
                } else {
                    retired_layouts.push(state.layouts.swap_remove(i));
                }
            }
            state
                .refused
                .retain(|r| r.2 == placement && live.contains(&(r.0, r.1)));
            if state.refused.contains(&(range.0, range.1, placement)) {
                return None;
            }
            match lay_out(&state.members, range, placement) {
                Ok(layout) => {
                    state.layouts.push(layout);
                    state.layouts.len() - 1
                }
                Err(Why::Busy) => {
                    COUNT[BUSY].fetch_add(1, Ordering::Relaxed);
                    return None;
                }
                Err(Why::NoHeap) => {
                    COUNT[NO_HEAP].fetch_add(1, Ordering::Relaxed);
                    state.refused.push((range.0, range.1, placement));
                    return None;
                }
            }
        };
        let found = lookup_in_layout(&state.layouts[layout_idx], address, desc);
        mark_placed(state, address, found.is_some());
        found
    };
    drop(retired_layouts);
    result
}

/// Notes that the member at `address` took its place in a layout's heap.
#[inline]
fn mark_placed(state: &State, address: usize, found: bool) {
    if found && let Some(m) = state.members.get(&address) {
        m.placed.store(true, Ordering::Relaxed);
    }
}

enum Why {
    Busy,
    NoHeap,
}

#[inline]
fn kind(desc: &D3D12_RESOURCE_DESC) -> usize {
    if desc.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER {
        2
    } else if (desc.Flags
        & (D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET | D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL))
        .0
        != 0
    {
        0
    } else {
        1
    }
}

/// Caches D3D12 Tier-2 heap support per device pointer to avoid repeated driver queries.
#[inline]
fn supports_tier2_heaps(host: &crate::Graphics::Host::Host) -> bool {
    static CACHED_DEV: AtomicUsize = AtomicUsize::new(0);
    static CACHED_TIER2: AtomicBool = AtomicBool::new(false);

    let dev_ptr = host.device.as_raw() as usize;
    if dev_ptr != 0 && CACHED_DEV.load(Ordering::Acquire) == dev_ptr {
        return CACHED_TIER2.load(Ordering::Relaxed);
    }

    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS::default();
    // SAFETY: valid D3D12 feature query buffer and exact struct byte size.
    let tier2 = unsafe {
        host.device.CheckFeatureSupport(
            D3D12_FEATURE_D3D12_OPTIONS,
            (&raw mut options).cast(),
            size_of::<D3D12_FEATURE_DATA_D3D12_OPTIONS>() as u32,
        )
    }
    .is_ok()
        && options.ResourceHeapTier.0 >= D3D12_RESOURCE_HEAP_TIER_2.0;

    if dev_ptr != 0 {
        CACHED_TIER2.store(tier2, Ordering::Relaxed);
        CACHED_DEV.store(dev_ptr, Ordering::Release);
    }
    tier2
}

#[inline]
fn peer_limit(peers: &[(usize, u64)], target: usize) -> Option<u64> {
    if peers.len() <= 8 {
        peers
            .iter()
            .find(|&&(id, _)| id == target)
            .map(|&(_, lim)| lim)
    } else {
        peers
            .binary_search_by_key(&target, |&(id, _)| id)
            .ok()
            .map(|idx| peers[idx].1)
    }
}

fn lay_out(
    members: &BTreeMap<usize, Member>,
    range: (usize, usize),
    placement: u64,
) -> Result<Layout, Why> {
    let host = crate::Graphics::Host::host().ok_or(Why::NoHeap)?;
    let pages = crate::Graphics::Regions::pool_pages(range.0, range.1).ok_or(Why::Busy)?;
    let one_heap = supports_tier2_heaps(host);

    struct One {
        address: usize,
        desc: D3D12_RESOURCE_DESC,
        size: u64,
        alignment: u64,
        heap: usize,
        #[allow(dead_code)]
        mapped: u64,
    }

    /// Places every member, largest first, at the lowest aligned offset where it overlaps no
    /// member beyond its peer overlap limit.
    fn pack(
        ones: &[One],
        order: &[usize],
        peers: &[Vec<(usize, u64)>],
    ) -> ([Vec<(u64, u64, usize)>; 3], Vec<u64>) {
        let mut placed: [Vec<(u64, u64, usize)>; 3] = Default::default();
        let mut offsets = vec![0u64; ones.len()];

        for &i in order {
            let one = &ones[i];
            let there = &mut placed[one.heap];
            let my_peers = peers[i].as_slice();
            let size = one.size;
            let align = one.alignment;

            let mut at = 0u64;
            let chosen = loop {
                let at_end = at + size;
                let mut next_at = 0u64;
                let mut blocked = false;

                for &(from, to, j) in there.iter() {
                    if to <= at || from >= at_end {
                        continue;
                    }
                    if let Some(limit) = peer_limit(my_peers, j) {
                        let overlap = to.min(at_end) - from.max(at);
                        if overlap <= limit {
                            continue;
                        }
                        next_at = next_at.max(from.max(to.saturating_sub(limit)));
                    } else {
                        next_at = next_at.max(to);
                    }
                    blocked = true;
                }

                if !blocked {
                    break at;
                }
                at = next_at.max(at + 1).next_multiple_of(align);
            };

            offsets[i] = chosen;
            there.push((chosen, chosen + size, i));
        }
        (placed, offsets)
    }

    let mut ones: Vec<One> = Vec::new();
    let mut on_page: FastHashMap<[usize; 2], Vec<(usize, usize, usize)>> = FastHashMap::default();
    let mut device12: Option<Option<ID3D12Device12>> = None;
    let mut format_scratch: Vec<DXGI_FORMAT> = Vec::new();
    let mut page_cursor = 0usize;
    let mut range_member_count = 0usize;

    for (&address, m) in members.range(range.0..range.1) {
        range_member_count += 1;
        // A member already placed lives on in the older layout's heap, which it holds until
        // it is gone: room for it here would be card memory nobody ever uses (each new
        // placement of the title's pages laid the whole range out again, twice over).
        if m.placed.load(Ordering::Relaxed) {
            continue;
        }

        let base_page = address & !(PAGE - 1);
        page_cursor += pages[page_cursor..].partition_point(|p| p.0 < base_page);
        if pages.get(page_cursor).is_none_or(|p| p.0 >= m.end) {
            continue;
        }

        let (size, alignment) = if m.desc.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER {
            (m.desc.Width.next_multiple_of(PAGE as u64), PAGE as u64)
        } else {
            let mut query_desc = m.desc;
            query_desc.Alignment = safe_texture_alignment(&query_desc);
            // SAFETY: plain allocation query on a live D3D12 device.
            let info = unsafe { host.device.GetResourceAllocationInfo(0, &[query_desc]) };
            if info.SizeInBytes == u64::MAX || info.Alignment == 0 {
                continue;
            }
            let castable = if m.casts.is_empty() {
                None
            } else {
                let dev12 = device12
                    .get_or_insert_with(|| host.device.cast::<ID3D12Device12>().ok())
                    .as_ref();
                dev12.and_then(|d| castable_info(d, &m.desc, &m.casts, &mut format_scratch))
            };
            (
                info.SizeInBytes.max(castable.map_or(0, |c| c.0)),
                info.Alignment
                    .max(castable.map_or(0, |c| c.1))
                    .max(PAGE as u64),
            )
        };

        let idx = ones.len();
        let mut mapped = 0u64;
        for p in pages[page_cursor..].iter().take_while(|p| p.0 < m.end) {
            let from = address.max(p.0) - p.0;
            let to = m.end.min(p.0 + PAGE) - p.0;
            mapped += (to - from) as u64;
            on_page.entry(p.1).or_default().push((idx, from, to));
        }

        ones.push(One {
            address,
            desc: m.desc,
            size,
            alignment,
            heap: if one_heap { 0 } else { kind(&m.desc) },
            mapped,
        });
    }

    // Place largest allocations first (deterministic tie-break by address).
    let mut order: Vec<usize> = (0..ones.len()).collect();
    order.sort_unstable_by_key(|&i| (std::cmp::Reverse(ones[i].size), ones[i].address));

    let mut rank = vec![0usize; ones.len()];
    for (pos, &idx) in order.iter().enumerate() {
        rank[idx] = pos;
    }

    // Sparse pairwise overlap table: only records same-heap pairs that share at least one page.
    let mut pair_common: FastHashMap<(usize, usize), u64> = FastHashMap::default();
    for group in on_page.values() {
        if group.len() < 2 {
            continue;
        }
        for a in 0..group.len() {
            let (i, a0, a1) = group[a];
            let heap_i = ones[i].heap;
            for &(j, b0, b1) in &group[a + 1..] {
                if i == j || ones[j].heap != heap_i {
                    continue;
                }
                let key = if rank[i] > rank[j] { (i, j) } else { (j, i) };
                let overlap = a1.min(b1).saturating_sub(a0.max(b0)) as u64;
                *pair_common.entry(key).or_insert(0) += overlap;
            }
        }
    }
    drop(on_page);

    // Members that share a page of the title's memory overlap on the host by no more bytes
    // than they share in the title's memory, unless their bytes mean the same on both sides:
    // two buffers (plain bytes) or two textures of one shape (one host layout) overlap
    // freely. A full overlap of textures of other shapes wrote one over the part of the
    // other the title still used (coloured lines at edges and the water's edge, blotches in
    // reflections on paint, glass and floors); neighbours that only touch at a page edge
    // share no bytes and are placed side by side.
    let mut peers: Vec<Vec<(usize, u64)>> = vec![Vec::new(); ones.len()];
    for (&(later, earlier), &common) in &pair_common {
        let (a, b) = (&ones[later], &ones[earlier]);
        let buffers = a.desc.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER
            && b.desc.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER;
        let textures = a.desc.Dimension != D3D12_RESOURCE_DIMENSION_BUFFER
            && b.desc.Dimension != D3D12_RESOURCE_DIMENSION_BUFFER;
        let min_mapped = a.mapped.min(b.mapped);
        /*Allow plain buffers, identical descriptors, and majority-overlapping transient textures (>=50% of smaller resource, >=256 KB) to share the same pool heap; blocks small partial overlaps while keeping PoolHeap at ~647 MB instead of ~1.4 GB.*/
        let safe_alias =
            textures && common > 0 && common * 2 >= min_mapped && min_mapped >= (256 << 10);
        if buffers || same(&a.desc, &b.desc) || safe_alias {
            peers[later].push((earlier, u64::MAX));
            crate::System::DebugMode::record_pool_alias(true, false);
        } else {
            let rt_or_ds = textures
                && ((a.desc.Flags.0 | b.desc.Flags.0)
                    & (D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET.0
                        | D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL.0))
                    != 0;
            crate::System::DebugMode::record_pool_alias(false, rt_or_ds);
        }
    }
    for list in &mut peers {
        if list.len() > 8 {
            list.sort_unstable_by_key(|&(earlier, _)| earlier);
        }
    }

    let heaps_n = if one_heap { 1 } else { 3 };
    let (placed, offsets) = pack(&ones, &order, &peers);

    let flags: [D3D12_HEAP_FLAGS; 3] = if one_heap {
        [D3D12_HEAP_FLAG_NONE; 3]
    } else {
        [
            D3D12_HEAP_FLAG_ALLOW_ONLY_RT_DS_TEXTURES,
            D3D12_HEAP_FLAG_ALLOW_ONLY_NON_RT_DS_TEXTURES,
            D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS,
        ]
    };

    let mut heaps: Vec<ID3D12Heap> = Vec::with_capacity(heaps_n);
    let mut heap_remap = [usize::MAX; 3];
    let mut held = 0u64;

    for (n, there) in placed[..heaps_n].iter().enumerate() {
        if there.is_empty() {
            continue;
        }
        let top = there
            .iter()
            .map(|p| p.1)
            .max()
            .unwrap_or(0)
            .max(PAGE as u64)
            .next_multiple_of(PAGE as u64);
        let alignment = there
            .iter()
            .map(|p| ones[p.2].alignment)
            .max()
            .unwrap_or(PAGE as u64);
        let desc = D3D12_HEAP_DESC {
            SizeInBytes: top.next_multiple_of(alignment),
            Properties: D3D12_HEAP_PROPERTIES {
                Type: D3D12_HEAP_TYPE_DEFAULT,
                ..Default::default()
            },
            Alignment: alignment,
            Flags: flags[n],
        };
        let mut heap: Option<ID3D12Heap> = None;
        // SAFETY: plain heap creation on a live device.
        let made = unsafe { host.device.CreateHeap(&desc, &mut heap) };
        let Some(heap) = made.as_ref().ok().and(heap) else {
            tracing::warn!(
                error = ?made.err(),
                bytes = desc.SizeInBytes,
                "alias pool: heap allocation failed; falling back to dedicated resource memory"
            );
            return Err(Why::NoHeap);
        };
        crate::Graphics::HostMemory::heap(crate::Graphics::HostMemory::Pool::AliasPool, &heap);
        crate::Graphics::Host::name(&heap, || {
            format!(
                "the alias pool {:#x}+{:#x}, heap {n}",
                range.0,
                range.1 - range.0
            )
        });
        held += desc.SizeInBytes;
        heap_remap[n] = heaps.len();
        heaps.push(heap);
    }

    let own: u64 = ones.iter().map(|o| o.size).sum();
    COUNT[LAID_OUT].fetch_add(1, Ordering::Relaxed);
    LAST[0].store(ones.len() as u64, Ordering::Relaxed);
    LAST[1].store(own, Ordering::Relaxed);
    LAST[2].store(held, Ordering::Relaxed);
    tracing::debug!(
        "alias pool: {:#x}+{:#x} packed {} of {} members ({} MB dedicated -> {} MB across {} heap(s))",
        range.0,
        range.1 - range.0,
        ones.len(),
        range_member_count,
        own >> 20,
        held >> 20,
        heaps.len(),
    );

    let mut places = FastHashMap::with_capacity_and_hasher(ones.len(), Default::default());
    for (i, o) in ones.iter().enumerate() {
        places.insert(
            o.address,
            Place {
                heap: heap_remap[o.heap],
                offset: offsets[i],
                desc: o.desc,
            },
        );
    }

    Ok(Layout {
        range,
        placement,
        heaps,
        places,
    })
}

/*Clamp 4 KB small alignment to 0 (64 KB default) on textures whose top mip can exceed 64 KB (fixes D3D12 WARNING ID=1380).*/
#[inline]
fn safe_texture_alignment(desc: &D3D12_RESOURCE_DESC) -> u64
{
    if desc.Dimension != D3D12_RESOURCE_DIMENSION_BUFFER
        && desc.Alignment == 4096
        && (desc.SampleDesc.Count > 1
            || desc.DepthOrArraySize > 1
            || desc.Width > 256
            || desc.Height > 256
            || desc.Width.saturating_mul(u64::from(desc.Height)) > 128 * 128)
    {
        0
    }
    else
    {
        desc.Alignment
    }
}

fn castable_info(
    device: &ID3D12Device12,
    desc: &D3D12_RESOURCE_DESC,
    casts: &[u32],
    format_scratch: &mut Vec<DXGI_FORMAT>,
) -> Option<(u64, u64)> {
    let alignment = safe_texture_alignment(desc);
    let desc1 = D3D12_RESOURCE_DESC1 {
        Dimension: desc.Dimension,
        Alignment: alignment,
        Width: desc.Width,
        Height: desc.Height,
        DepthOrArraySize: desc.DepthOrArraySize,
        MipLevels: desc.MipLevels,
        Format: desc.Format,
        SampleDesc: desc.SampleDesc,
        Layout: desc.Layout,
        Flags: desc.Flags,
        SamplerFeedbackMipRegion: D3D12_MIP_REGION::default(),
    };
    format_scratch.clear();
    format_scratch.extend(casts.iter().map(|&f| DXGI_FORMAT(f as i32)));
    let (count, list) = (format_scratch.len() as u32, format_scratch.as_ptr());
    // SAFETY: one resource description paired with its `count`-element format slice.
    let info =
        unsafe { device.GetResourceAllocationInfo3(0, 1, &desc1, Some(&count), Some(&list), None) };
    (info.SizeInBytes != u64::MAX && info.Alignment != 0)
        .then_some((info.SizeInBytes, info.Alignment))
}