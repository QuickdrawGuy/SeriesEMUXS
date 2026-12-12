use super::*;

pub fn translate_as_host(null_slot: u32) {
    crate::ShaderIr::Emit::set_view_heap_limit(null_slot);
    crate::ShaderIr::Emit::set_view_title_limit(Host::title_end(null_slot.saturating_add(1)));
}

pub(in crate::Graphics::Resources::Descriptor) const HEAP_IIDS: [Iid; 4] = [
    guid(
        0x8efb471d,
        0x616c,
        0x4f49,
        [0x90, 0xf7, 0x12, 0x7b, 0xb7, 0x63, 0xfa, 0x51],
    ),
    PAGEABLE_IIDS[0],
    PAGEABLE_IIDS[1],
    PAGEABLE_IIDS[2],
];

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub(crate) struct HeapDesc {
    pub(in crate::Graphics::Resources::Descriptor) kind: u32,
    pub(in crate::Graphics::Resources::Descriptor) count: u32,
    pub(in crate::Graphics::Resources::Descriptor) flags: u32,
    pub(in crate::Graphics::Resources::Descriptor) nodes: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub(in crate::Graphics::Resources::Descriptor) struct Placement {
    pub(in crate::Graphics::Resources::Descriptor) address: u64,
    pub(in crate::Graphics::Resources::Descriptor) size: u64,
}

#[repr(C)]
pub(crate) struct Heap {
    pub(in crate::Graphics::Resources::Descriptor) object: Object,
    pub(in crate::Graphics::Resources::Descriptor) desc: HeapDesc,
    pub(crate) start: u64,
    pub(in crate::Graphics::Resources::Descriptor) memory: Option<Memory>,
    pub(in crate::Graphics::Resources::Descriptor) host: std::sync::OnceLock<Option<Host::HostHeap>>,
    pub(in crate::Graphics::Resources::Descriptor) pending: std::sync::Mutex<Vec<u32>>,
}

#[inline(always)]
pub(crate) fn heap<'a>(this: This) -> &'a Heap {
    // SAFETY: invoked exclusively on live `Heap` COM pointers.
    unsafe { &*this.cast::<Heap>() }
}

impl Heap {
    #[inline(always)]
    pub(crate) fn samplers(&self) -> bool {
        self.desc.kind == SAMPLERS
    }

    #[inline(always)]
    pub(crate) fn host(&self) -> Option<&Host::HostHeap> {
        if let Some(h) = self.host.get() {
            return h.as_ref();
        }
        self.init_host()
    }

    #[cold]
    #[inline(never)]
    fn init_host(&self) -> Option<&Host::HostHeap> {
        if (self.desc.flags & SHADER_VISIBLE) == 0
            || !matches!(self.desc.kind, VIEWS_KIND | SAMPLERS)
        {
            return None;
        }
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        let host = self
            .host
            .get_or_init(|| {
                let shift = increment_shift(self.desc.kind)?;
                let h = Host::HostHeap::new(self.samplers(), self.desc.count)?;
                for i in pending.drain(..) {
                    h.mirror(i, self.start + (u64::from(i) << shift), false);
                }
                pending.shrink_to_fit();
                Some(h)
            })
            .as_ref();
        host
    }

    #[inline(always)]
    pub(crate) fn handle(&self, index: u32) -> Option<u64> {
        let shift = increment_shift(self.desc.kind)?;
        (index < self.desc.count).then(|| self.start + (u64::from(index) << shift))
    }

    #[inline(always)]
    pub(crate) fn index(&self, handle: u64) -> Option<u32> {
        let shift = increment_shift(self.desc.kind)?;
        let at = handle.checked_sub(self.start)?;
        let index = at >> shift;
        (index < u64::from(self.desc.count)).then_some(index as u32)
    }

    #[inline(always)]
    pub(crate) fn end(&self) -> u64 {
        increment_shift(self.desc.kind).map_or(self.start, |shift| {
            self.start + (u64::from(self.desc.count) << shift)
        })
    }
}

pub(in crate::Graphics::Resources::Descriptor) const VIEWS_KIND: u32 = 0;

pub(in crate::Graphics::Resources::Descriptor) const SAMPLERS: u32 = 1;

pub(in crate::Graphics::Resources::Descriptor) const SHADER_VISIBLE: u32 = 1;

pub(in crate::Graphics::Resources::Descriptor) static SHADER_HEAPS: std::sync::RwLock<
    Vec<(u64, u64, usize)>,
> = std::sync::RwLock::new(Vec::new());

pub(in crate::Graphics::Resources::Descriptor) static SHADER_HEAPS_READ: std::sync::atomic::AtomicPtr<
    Vec<(u64, u64, usize)>,
> = std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

pub(in crate::Graphics::Resources::Descriptor) fn shader_heaps_change(
    f: impl FnOnce(&mut Vec<(u64, u64, usize)>),
) {
    let mut heaps = SHADER_HEAPS.write().unwrap_or_else(|e| e.into_inner());
    f(&mut heaps);
    let read = Box::leak(Box::new(heaps.clone()));
    SHADER_HEAPS_READ.store(read, std::sync::atomic::Ordering::Release);
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor) fn shader_slot<'a>(
    handle: u64,
) -> Option<(&'a Heap, u32)> {
    // SAFETY: null, or a leaked heap table published with `Release` ordering.
    let heaps = unsafe {
        SHADER_HEAPS_READ
            .load(std::sync::atomic::Ordering::Acquire)
            .as_ref()
    }?;
    for &(start, end, at) in heaps {
        if handle >= start && handle < end {
            // SAFETY: registered heaps remain live while the title references them.
            let heap = unsafe { &*(at as *const Heap) };
            return Some((heap, heap.index(handle)?));
        }
    }
    None
}

pub(in crate::Graphics::Resources::Descriptor) enum ShaderRange<'a> {
    None,
    Single(&'a Heap, u32),
    Multiple,
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor) fn shader_heap_range<'a>(
    start: u64,
    end: u64,
) -> ShaderRange<'a> {
    // SAFETY: null, or a leaked heap table published with `Release` ordering.
    let Some(heaps) = (unsafe {
        SHADER_HEAPS_READ
            .load(std::sync::atomic::Ordering::Acquire)
            .as_ref()
    }) else {
        return ShaderRange::None;
    };
    let mut found: Option<(&'a Heap, u32)> = None;
    for &(h_start, h_end, at) in heaps {
        if h_start < end && start < h_end {
            if start >= h_start && end <= h_end && found.is_none() {
                // SAFETY: registered heaps remain live while the title references them.
                let heap = unsafe { &*(at as *const Heap) };
                if let Some(base) = heap.index(start) {
                    found = Some((heap, base));
                    continue;
                }
            }
            return ShaderRange::Multiple;
        }
    }
    match found {
        Some((heap, base)) => ShaderRange::Single(heap, base),
        None => ShaderRange::None,
    }
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor) fn mirror_write_range(
    heap: &Heap,
    base: u32,
    dst: u64,
    count: u32,
    step: u64,
) {
    if let Some(host) = heap.host.get() {
        if let Some(host) = host {
            let mut handle = dst;
            for i in 0..count {
                host.mirror_by(base + i, handle, Host::By::Write);
                handle += step;
            }
        }
        return;
    }
    mirror_write_range_pending(heap, base, dst, count, step);
}

#[cold]
#[inline(never)]
fn mirror_write_range_pending(heap: &Heap, base: u32, dst: u64, count: u32, step: u64) {
    let mut pending = heap.pending.lock().unwrap_or_else(|e| e.into_inner());
    match heap.host.get() {
        None => pending.extend(base..base + count),
        Some(host) => {
            drop(pending);
            if let Some(host) = host {
                let mut handle = dst;
                for i in 0..count {
                    host.mirror_by(base + i, handle, Host::By::Write);
                    handle += step;
                }
            }
        }
    }
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor) fn mirror(handle: u64, by: Host::By) {
    let Some((heap, index)) = shader_slot(handle) else {
        return;
    };
    if let Some(host) = heap.host.get() {
        if let Some(host) = host {
            host.mirror_by(index, handle, by);
        }
        return;
    }
    mirror_pending(heap, index, handle, by);
}

#[cold]
#[inline(never)]
fn mirror_pending(heap: &Heap, index: u32, handle: u64, by: Host::By) {
    let mut pending = heap.pending.lock().unwrap_or_else(|e| e.into_inner());
    match heap.host.get() {
        None => pending.push(index),
        Some(host) => {
            drop(pending);
            if let Some(host) = host {
                host.mirror_by(index, handle, by);
            }
        }
    }
}

#[inline]
pub(crate) fn mirror_now(handle: u64) {
    let _ = crate::Graphics::TextureEvents::take_filled_remake(handle);
    remake_now(handle, Host::By::Drain);
}

#[inline]
pub fn view_slot_freeing(handle: u64) {
    crate::Graphics::TextureEvents::slot_freed(handle);
}

#[inline]
pub fn view_slot_freed(handle: u64) {
    if let Some((heap, index)) = shader_slot(handle)
        && let Some(Some(host)) = heap.host.get()
    {
        host.buffer_slot_freed(index);
    }
}

#[inline]
pub(crate) fn view_slot_returning(handle: u64) {
    if let Some((heap, index)) = shader_slot(handle)
        && let Some(Some(host)) = heap.host.get()
        && host.keeps(index)
    {
        let _ = crate::Graphics::TextureEvents::take_filled_remake(handle);
        host.mirror_by(index, handle, Host::By::Drain);
    }
}

#[inline]
pub(crate) fn remake(handle: u64, by: Host::By) {
    if matches!(by, Host::By::Drain)
        && crate::Graphics::TextureEvents::take_mip_creation_mirror(handle)
    {
        mirror(handle, Host::By::Drain);
        return;
    }
    remake_now(handle, by);
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor) fn remake_now(handle: u64, by: Host::By) {
    let Some((heap, index)) = shader_slot(handle) else {
        return;
    };
    if let Some(host) = heap.host.get() {
        if let Some(host) = host {
            host.remake(index, handle, by);
        }
        return;
    }
    remake_pending(heap, index, handle, by);
}

#[cold]
#[inline(never)]
fn remake_pending(heap: &Heap, index: u32, handle: u64, by: Host::By) {
    let mut pending = heap.pending.lock().unwrap_or_else(|e| e.into_inner());
    match heap.host.get() {
        None => pending.push(index),
        Some(host) => {
            drop(pending);
            if let Some(host) = host {
                host.remake(index, handle, by);
            }
        }
    }
}

#[inline]
pub(crate) fn structure_view_at(handle: u64) -> Option<u64> {
    shader_slot(handle)?;
    view(handle).as_ref().and_then(structure_address)
}

#[inline(always)]
pub(crate) fn structure_address(view: &View) -> Option<u64> {
    match view {
        View::Shader(_, Some(d)) if d[1] == 11 => Some(u64::from(d[4]) | (u64::from(d[5]) << 32)),
        _ => None,
    }
}

#[inline]
pub(crate) fn unmake_shown(
    handle: u64,
    texture: &windows::Win32::Graphics::Direct3D12::ID3D12Resource,
) -> bool {
    let Some((heap, index)) = shader_slot(handle) else {
        return false;
    };
    match heap.host.get() {
        Some(Some(host)) => host.unmake_shown(index, handle, texture),
        _ => false,
    }
}

pub(crate) fn release_dynamic(heap: usize, first: u32, n: u32) {
    let heaps = SHADER_HEAPS.read().unwrap_or_else(|e| e.into_inner());
    if heaps.iter().any(|&(_, _, h)| h == heap)
        // SAFETY: `SHADER_HEAPS` read guard prevents concurrent `Heap::drop`.
        && let Some(Some(host)) = unsafe { &*(heap as *const Heap) }.host.get()
    {
        host.release(first, n);
    }
}

impl Drop for Heap {
    fn drop(&mut self) {
        let at = std::ptr::from_ref::<Heap>(self) as usize;
        shader_heaps_change(|heaps| heaps.retain(|&(_, _, h)| h != at));
        if let Some(Some(host)) = self.host.get() {
            crate::Graphics::Draw::forget_heap(host);
            crate::Graphics::Memory::forget_heap(host);
        }
    }
}

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor) const fn increment_shift(kind: u32) -> Option<u32> {
    match kind {
        0 => Some(5),
        1 => Some(4),
        2 | 3 => Some(7),
        _ => None,
    }
}

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor) const fn increment(kind: u32) -> Option<u32> {
    match kind {
        0 => Some(32),
        1 => Some(16),
        2 | 3 => Some(128),
        _ => None,
    }
}

pub(crate) extern "system" fn increment_size(_: This, kind: u32) -> u32 {
    increment(kind).unwrap_or(0)
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct RtvRecord {
    pub(in crate::Graphics::Resources::Descriptor) tag: u32,
    pub(in crate::Graphics::Resources::Descriptor) described: u32,
    pub(crate) resource: This,
    pub(in crate::Graphics::Resources::Descriptor) desc: [u32; 6],
}

// SAFETY: plain integer fields and an opaque guest resource address never dereferenced across threads.
unsafe impl Send for RtvRecord {}

pub(in crate::Graphics::Resources::Descriptor) const RTV_TAG: u32 = u32::from_le_bytes(*b"vRTV");

const _: () = assert!(size_of::<RtvRecord>() <= 112);

impl RtvRecord {
    #[inline]
    pub(crate) fn desc(
        &self,
    ) -> Option<windows::Win32::Graphics::Direct3D12::D3D12_RENDER_TARGET_VIEW_DESC> {
        const TEXTURE_2D: u32 = 4;
        self.host_desc(TEXTURE_2D)
    }

    #[inline]
    pub(crate) fn depth_desc(
        &self,
    ) -> Option<windows::Win32::Graphics::Direct3D12::D3D12_DEPTH_STENCIL_VIEW_DESC> {
        const TEXTURE_2D: u32 = 3;
        self.host_desc(TEXTURE_2D)
    }

    #[inline]
    pub(in crate::Graphics::Resources::Descriptor) fn host_desc<T>(
        &self,
        dimension: u32,
    ) -> Option<T> {
        const { assert!(size_of::<T>() <= size_of::<[u32; 6]>()) };
        let mut words = if self.described != 0 {
            self.desc
        } else {
            [
                crate::Graphics::Resource::view_format(self.resource)?,
                dimension,
                0,
                0,
                0,
                0,
            ]
        };

        words[0] = crate::Graphics::Resource::target_format(crate::Graphics::Resource::pc_format(
            words[0],
        ));
        // SAFETY: `T` is verified at compile time to fit within the 24-byte `words` layout.
        Some(unsafe { (&raw const words).cast::<T>().read_unaligned() })
    }
}

#[inline(always)]
fn write_target_record(tag: u32, resource: This, desc: *const [u32; 6], handle: u64) {
    if handle == 0 {
        return;
    }
    // SAFETY: caller provides a valid 6-dword description pointer or null.
    let described = unsafe { desc.as_ref() };
    let record = RtvRecord {
        tag,
        described: u32::from(described.is_some()),
        resource,
        desc: described.copied().unwrap_or_default(),
    };
    // SAFETY: `handle` addresses a descriptor slot of at least 112 bytes.
    unsafe { (handle as *mut RtvRecord).write_unaligned(record) };
}

pub(crate) extern "system" fn create_rtv(
    _: This,
    resource: This,
    desc: *const [u32; 6],
    handle: u64,
) {
    write_target_record(RTV_TAG, resource, desc, handle);
}

pub(crate) extern "system" fn create_dsv(
    _: This,
    resource: This,
    desc: *const [u32; 6],
    handle: u64,
) {
    write_target_record(DSV_TAG, resource, desc, handle);
}

pub(in crate::Graphics::Resources::Descriptor) const DSV_TAG: u32 = u32::from_le_bytes(*b"vDSV");

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum View {
    Constant(u64, u32),
    Shader(usize, Option<[u32; 10]>),
    Unordered(usize, usize, Option<[u32; 10]>),
    Sampler([u32; 13]),
    ConsoleSampler([u32; 27]),
    Placed(bool, [u32; 14], [u32; 16]),
}

impl View {
    #[inline]
    pub(crate) fn is_buffer(&self) -> bool {
        const BUFFER: u32 = 1;
        match self {
            View::Placed(unordered, resource, _) => *unordered || resource[0] == BUFFER,
            View::Constant(..) => true,
            View::Shader(r, _) | View::Unordered(r, _, _) => {
                crate::Graphics::Resource::buffer_bytes(*r as This).is_some()
            }
            View::Sampler(_) | View::ConsoleSampler(_) => false,
        }
    }
}

pub(in crate::Graphics::Resources::Descriptor) struct Views {
    pub(in crate::Graphics::Resources::Descriptor) list: Vec<(View, u32)>,
    pub(in crate::Graphics::Resources::Descriptor) index: std::collections::BTreeMap<View, u32>,
    pub(in crate::Graphics::Resources::Descriptor) by_resource:
        std::collections::BTreeMap<usize, Vec<u32>>,
    pub(in crate::Graphics::Resources::Descriptor) free: Vec<u32>,
    pub(in crate::Graphics::Resources::Descriptor) shapes: usize,
}

pub(in crate::Graphics::Resources::Descriptor) static VIEWS: std::sync::Mutex<Views> =
    std::sync::Mutex::new(Views {
        list: Vec::new(),
        index: std::collections::BTreeMap::new(),
        by_resource: std::collections::BTreeMap::new(),
        free: Vec::new(),
        shapes: 0,
    });

pub(in crate::Graphics::Resources::Descriptor) const VIEW_TAG: u32 = u32::from_le_bytes(*b"vVIE");

pub(in crate::Graphics::Resources::Descriptor) const KIND_SHIFT: u32 = 30;

pub(in crate::Graphics::Resources::Descriptor) const GENERATIONS: u32 = (1 << KIND_SHIFT) - 1;

pub(in crate::Graphics::Resources::Descriptor) const CONSTANT: u32 = 1;

pub(in crate::Graphics::Resources::Descriptor) const PLACED: u32 = 2;

pub(in crate::Graphics::Resources::Descriptor) const MIP: u32 = 3;

pub(in crate::Graphics::Resources::Descriptor) const CONSTANT_ADDRESS_BITS: u32 = 47;

pub(in crate::Graphics::Resources::Descriptor) const PLACED_ADDRESS_BITS: u32 = 40;

pub(in crate::Graphics::Resources::Descriptor) const SHAPES: usize =
    1 << (62 - PLACED_ADDRESS_BITS);

pub(in crate::Graphics::Resources::Descriptor) type Shape = (bool, [u32; 14], [u32; 10]);

pub(in crate::Graphics::Resources::Descriptor) const SHAPE_PAGE: usize = 1 << 10;
const SHAPE_PAGE_SHIFT: u32 = SHAPE_PAGE.trailing_zeros();

pub(in crate::Graphics::Resources::Descriptor) static SHAPE_PAGES: [std::sync::OnceLock<
    Box<[std::sync::OnceLock<Shape>]>,
>; SHAPES / SHAPE_PAGE] = [const { std::sync::OnceLock::new() }; SHAPES / SHAPE_PAGE];

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor) fn shape_at(n: usize) -> Option<&'static Shape> {
    SHAPE_PAGES
        .get(n >> SHAPE_PAGE_SHIFT)?
        .get()?
        .get(n & (SHAPE_PAGE - 1))?
        .get()
}

pub(in crate::Graphics::Resources::Descriptor) static SHAPE_INDEX: [std::sync::atomic::AtomicU32;
    SHAPES * 2] = [const { std::sync::atomic::AtomicU32::new(0) }; SHAPES * 2];

#[inline]
pub(in crate::Graphics::Resources::Descriptor) fn shape_hash(shape: &Shape) -> u64 {
    let mut h = u64::from(shape.0);
    for &word in &shape.1 {
        h = (h ^ u64::from(word)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        h ^= h >> 29;
    }
    for &word in &shape.2 {
        h = (h ^ u64::from(word)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        h ^= h >> 29;
    }
    h
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor) fn shape_indexed(
    shape: &Shape,
    h: u64,
) -> Result<u32, usize> {
    const TABLE_LEN: usize = SHAPES * 2;
    const TABLE_MASK: usize = TABLE_LEN - 1;
    const _: () = assert!(TABLE_LEN.is_power_of_two());

    let mut at = (h >> (64 - TABLE_LEN.trailing_zeros())) as usize;
    loop {
        match SHAPE_INDEX[at].load(std::sync::atomic::Ordering::Acquire) {
            0 => return Err(at),
            n if shape_at(n as usize - 1) == Some(shape) => return Ok(n - 1),
            _ => at = (at + 1) & TABLE_MASK,
        }
    }
}

pub(in crate::Graphics::Resources::Descriptor) const SHAPE_NUMBERS_KEPT: usize = 1 << 12;

#[cold]
#[inline(never)]
fn shape_number_slow(shape: Shape, h: u64, slot: usize) -> Option<u32> {
    let n = match shape_indexed(&shape, h) {
        Ok(n) => n,
        Err(_) => VIEWS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .shape(shape, h)?,
    };
    SHAPE_NUMBERS.with_borrow_mut(|kept| {
        if kept.is_empty() {
            kept.resize(SHAPE_NUMBERS_KEPT, None);
        }
        kept[slot] = Some((shape, n));
    });
    Some(n)
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor) fn shape_number(shape: Shape) -> Option<u32> {
    const _: () = assert!(SHAPE_NUMBERS_KEPT.is_power_of_two());
    let h = shape_hash(&shape);
    let slot = (h as usize) & (SHAPE_NUMBERS_KEPT - 1);
    let known = SHAPE_NUMBERS.with_borrow(|kept| match kept.get(slot) {
        Some(Some((cached, n))) if *cached == shape => Some(*n),
        _ => None,
    });
    if known.is_some() {
        return known;
    }
    shape_number_slow(shape, h, slot)
}

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor) const fn kind_words(
    kind: u32,
    payload: u64,
) -> [u32; 2] {
    [
        payload as u32,
        (kind << KIND_SHIFT) | (payload >> 32) as u32,
    ]
}

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor) const fn payload(i: u32, generation: u32) -> u64 {
    (((generation & GENERATIONS) as u64) << 32) | i as u64
}

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor) fn constant_words(
    address: u64,
    size: u32,
) -> Option<[u32; 2]> {
    if (address >> CONSTANT_ADDRESS_BITS) != 0 {
        return None;
    }
    let code = if size < (1 << 14) {
        u64::from(size)
    } else if (size & 0xff) == 0 && (size >> 8) < (1 << 14) {
        (1 << 14) | u64::from(size >> 8)
    } else {
        return None;
    };
    Some(kind_words(
        CONSTANT,
        (code << CONSTANT_ADDRESS_BITS) | address,
    ))
}

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor) fn constant_of(i: u32, generation: u32) -> View {
    let payload = payload(i, generation);
    let code = (payload >> CONSTANT_ADDRESS_BITS) as u32;
    let size = if (code >> 14) == 0 {
        code
    } else {
        (code & 0x3fff) << 8
    };
    View::Constant(payload & ((1 << CONSTANT_ADDRESS_BITS) - 1), size)
}

const _: () = {
    use windows::Win32::Graphics::Direct3D12::{
        D3D12_SHADER_RESOURCE_VIEW_DESC, D3D12_UNORDERED_ACCESS_VIEW_DESC,
    };
    assert!(std::mem::size_of::<D3D12_SHADER_RESOURCE_VIEW_DESC>() == 40);
    assert!(std::mem::offset_of!(D3D12_SHADER_RESOURCE_VIEW_DESC, Shader4ComponentMapping) == 8);
    assert!(std::mem::offset_of!(D3D12_SHADER_RESOURCE_VIEW_DESC, Anonymous) == 16);
    assert!(std::mem::size_of::<D3D12_UNORDERED_ACCESS_VIEW_DESC>() == 40);
    assert!(std::mem::offset_of!(D3D12_UNORDERED_ACCESS_VIEW_DESC, ViewDimension) == 4);
    assert!(std::mem::offset_of!(D3D12_UNORDERED_ACCESS_VIEW_DESC, Anonymous) == 8);
};
