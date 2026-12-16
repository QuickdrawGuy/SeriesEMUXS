use super::*;

impl PlacedFootprint {
    pub(crate) fn bytes(&self) -> Option<u64> {
        let (element, block) = element(self.format)?;
        let lines = u64::from(self.height).div_ceil(block) * u64::from(self.depth);
        let last = u64::from(self.width).div_ceil(block) * element;
        Some(u64::from(self.row_pitch) * lines.saturating_sub(1) + last)
    }

    pub(crate) fn host_rows(&self) -> Option<(PlacedFootprint, [u64; 4])> {
        let (element, block) = element(self.format)?;
        let lines = (u64::from(self.height).div_ceil(block) * u64::from(self.depth)).max(1);
        let row = u64::from(self.width).div_ceil(block) * element;
        let pitch = row.max(1).next_multiple_of(256);
        let host = PlacedFootprint {
            offset: 0,
            row_pitch: u32::try_from(pitch).ok()?,
            ..*self
        };
        Some((host, [pitch * lines, row, lines, u64::from(self.row_pitch)]))
    }
}

const _: () = assert!(size_of::<PlacedFootprint>() == 32);

pub(in crate::Graphics::Resources::Resource) const NO_FOOTPRINT: PlacedFootprint = PlacedFootprint {
    offset: u64::MAX,
    format: 0,
    width: 0,
    height: 0,
    depth: 0,
    row_pitch: 0,
};

pub(in crate::Graphics::Resources::Resource) fn subresource(desc: &ResourceDesc, index: u32) -> Option<(PlacedFootprint, u32, u64)> {
    const PITCH: u64 = 256;
    if desc.dimension == BUFFER {
        let footprint = PlacedFootprint {
            offset: 0,
            format: 0,
            width: u32::try_from(desc.width).ok()?,
            height: 1,
            depth: 1,
            row_pitch: u32::try_from(desc.width.next_multiple_of(PITCH)).ok()?,
        };
        return (index == 0).then_some((footprint, 1, desc.width));
    }
    let mips = mip_count(desc);
    let slices = if desc.dimension == TEXTURE_3D {
        1
    } else {
        u32::from(desc.depth_or_array_size).max(1)
    };
    let (mip, slice) = (index % mips, index / mips);
    if slice >= slices {
        return None;
    }
    let (element, block) = element(desc.format)?;
    let width = (desc.width >> mip).max(1).next_multiple_of(block);
    let height = (u64::from(desc.height) >> mip)
        .max(1)
        .next_multiple_of(block);
    let depth = if desc.dimension == TEXTURE_3D {
        (u32::from(desc.depth_or_array_size) >> mip).max(1)
    } else {
        1
    };
    let row_size = width / block * element;
    let footprint = PlacedFootprint {
        offset: 0,
        format: desc.format,
        width: u32::try_from(width).ok()?,
        height: u32::try_from(height).ok()?,
        depth,
        row_pitch: u32::try_from(row_size.next_multiple_of(PITCH)).ok()?,
    };
    Some((footprint, u32::try_from(height / block).ok()?, row_size))
}

pub(crate) extern "system" fn copyable_footprints(
    _: This,
    desc: *const ResourceDesc,
    first: u32,
    count: u32,
    base: u64,
    layouts: *mut PlacedFootprint,
    rows: *mut u32,
    row_sizes: *mut u64,
    total: *mut u64,
) {
    const PLACEMENT: u64 = 512;
    // SAFETY: the title passes a description (null is tolerated).
    let desc = unsafe { desc.as_ref() };
    let mut end = base;
    let mut known = desc.is_some();
    for i in 0..count {
        let one = desc.and_then(|d| subresource(d, first + i));
        let (layout, row_count, row_size) = match one {
            Some((mut footprint, row_count, row_size)) => {
                footprint.offset = end.next_multiple_of(PLACEMENT);
                let pitch = u64::from(footprint.row_pitch);
                let lines = u64::from(row_count) * u64::from(footprint.depth);
                end = footprint.offset + pitch * lines.saturating_sub(1) + row_size;
                (footprint, row_count, row_size)
            }
            None => {
                known = false;
                (NO_FOOTPRINT, u32::MAX, u64::MAX)
            }
        };
        let i = i as usize;
        // SAFETY: each output is null or holds `count` entries.
        unsafe {
            if !layouts.is_null() {
                layouts.add(i).write(layout);
            }
            if !rows.is_null() {
                rows.add(i).write(row_count);
            }
            if !row_sizes.is_null() {
                row_sizes.add(i).write(row_size);
            }
        }
    }
    if !known {
        tracing::warn!(?desc, "no footprint for this resource");
    }
    if !total.is_null() {
        // SAFETY: checked non-null.
        unsafe { total.write(if known { end - base } else { u64::MAX }) };
    }
}

pub(crate) extern "system" fn allocation_info(
    out: *mut AllocationInfo,
    _: This,
    _visible: u32,
    count: u32,
    descs: *const ResourceDesc,
) -> *mut AllocationInfo {
    let descs = if descs.is_null() {
        &[][..]
    } else {
        // SAFETY: the title passes `count` descriptions.
        unsafe { std::slice::from_raw_parts(descs, count as usize) }
    };
    // SAFETY: the caller passes room for the value.
    unsafe { out.write(place(descs.iter(), |_, _| ())) };
    out
}

#[repr(C)]
pub(crate) struct ResourceDesc1 {
    pub(in crate::Graphics::Resources::Resource) desc: ResourceDesc,
    pub(in crate::Graphics::Resources::Resource) mip_region: [u32; 3],
}

const _: () = assert!(size_of::<ResourceDesc1>() == 72);

#[repr(C)]
pub(crate) struct AllocationInfo1 {
    pub(in crate::Graphics::Resources::Resource) offset: u64,
    pub(in crate::Graphics::Resources::Resource) alignment: u64,
    pub(in crate::Graphics::Resources::Resource) size: u64,
}

pub(crate) extern "system" fn allocation_info2(
    out: *mut AllocationInfo,
    _: This,
    _visible: u32,
    count: u32,
    descs: *const ResourceDesc1,
    each: *mut AllocationInfo1,
) -> *mut AllocationInfo {
    let descs = if descs.is_null() {
        &[][..]
    } else {
        // SAFETY: the title passes `count` descriptions.
        unsafe { std::slice::from_raw_parts(descs, count as usize) }
    };
    let total = place(descs.iter().map(|d| &d.desc), |i, info| {
        if !each.is_null() {
            // SAFETY: the title passes room for `count` entries.
            unsafe { each.add(i).write(info) };
        }
    });
    // SAFETY: the caller passes room for the value.
    unsafe { out.write(total) };
    out
}

pub(in crate::Graphics::Resources::Resource) fn place<'a>(
    descs: impl Iterator<Item = &'a ResourceDesc>,
    mut each: impl FnMut(usize, AllocationInfo1),
) -> AllocationInfo {
    let mut total = AllocationInfo {
        size: 0,
        alignment: KIB_64,
    };
    for (i, desc) in descs.enumerate() {
        let Some(one) = footprint(desc) else {
            tracing::warn!(?desc, "no size for this resource");
            each(
                i,
                AllocationInfo1 {
                    offset: u64::MAX,
                    alignment: 0,
                    size: u64::MAX,
                },
            );
            return AllocationInfo {
                size: u64::MAX,
                alignment: 0,
            };
        };
        tracing::trace!(?desc, ?one, "allocation info");
        let offset = total.size.next_multiple_of(one.alignment);
        each(
            i,
            AllocationInfo1 {
                offset,
                alignment: one.alignment,
                size: one.size,
            },
        );
        total.size = offset + one.size;
        total.alignment = total.alignment.max(one.alignment);
    }
    total
}

pub(crate) struct Memory {
    pub(in crate::Graphics::Resources::Resource) ptr: NonNull<u8>,
    pub(in crate::Graphics::Resources::Resource) layout: Layout,

    pub(in crate::Graphics::Resources::Resource) attributes: Option<u64>,
}

pub type AllocRoutine = extern "system" fn(usize, u64) -> *mut c_void;

pub type FreeRoutine = extern "system" fn(*mut c_void, u64);

pub(in crate::Graphics::Resources::Resource) static ALLOCATOR: std::sync::OnceLock<(AllocRoutine, FreeRoutine)> = std::sync::OnceLock::new();

pub fn use_allocator(alloc: AllocRoutine, free: FreeRoutine) {
    let _ = ALLOCATOR.set((alloc, free));
}

pub(in crate::Graphics::Resources::Resource) fn resource_attributes(info: AllocationInfo, heap_kind: u32) -> u64 {
    const GRAPHICS_ALLOCATOR: u64 = 128 << 16;
    const DEFAULT_HEAP: u32 = 1;
    let pages: u64 = if info.size >= 2 << 20 { 2 } else { 1 };
    let memory: u64 = if heap_kind == DEFAULT_HEAP { 1 } else { 3 };
    let alignment = u64::from(info.alignment.max(1).trailing_zeros());
    GRAPHICS_ALLOCATOR | pages << 14 | alignment << 24 | memory << 29
}

impl Memory {
    pub(in crate::Graphics::Resources::Resource) fn for_resource(info: AllocationInfo, heap_kind: u32) -> Result<Memory, HRESULT> {
        let Some(&(alloc, _)) = ALLOCATOR.get() else {
            return Memory::new(info);
        };
        let layout = Layout::from_size_align(info.size as usize, info.alignment as usize)
            .map_err(|_| E_INVALIDARG)?;
        let attributes = resource_attributes(info, heap_kind);
        let ptr =
            NonNull::new(alloc(layout.size(), attributes).cast::<u8>()).ok_or(E_OUTOFMEMORY)?;
        // SAFETY: the allocator handed out `size` bytes.
        unsafe { ptr.as_ptr().write_bytes(0, layout.size()) };
        Ok(Memory {
            ptr,
            layout,
            attributes: Some(attributes),
        })
    }

    pub(crate) fn zeroed(size: u64, alignment: u64) -> Result<Memory, HRESULT> {
        Memory::new(AllocationInfo { size, alignment })
    }

    pub(crate) fn address(&self) -> u64 {
        self.ptr.as_ptr() as u64
    }

    pub(in crate::Graphics::Resources::Resource) fn new(info: AllocationInfo) -> Result<Memory, HRESULT> {
        let layout = usize::try_from(info.size)
            .ok()
            .zip(usize::try_from(info.alignment).ok())
            .filter(|&(size, _)| size > 0)
            .and_then(|(size, align)| Layout::from_size_align(size, align).ok())
            .ok_or(E_INVALIDARG)?;
        // SAFETY: the size is non-zero.
        let ptr = NonNull::new(unsafe { alloc_zeroed(layout) }).ok_or(E_OUTOFMEMORY)?;

        if info.size >= 32 << 20 {
            tracing::debug!(mb = info.size >> 20, at = ?ptr, "memory for the title from our allocator (a heap or a descriptor heap)");
        }
        Ok(Memory {
            ptr,
            layout,
            attributes: None,
        })
    }
}

impl Drop for Memory {
    fn drop(&mut self) {
        match (self.attributes, ALLOCATOR.get()) {
            (Some(attributes), Some(&(_, free))) => free(self.ptr.as_ptr().cast(), attributes),
            // SAFETY: allocated in `new` with this layout.
            _ => unsafe { dealloc(self.ptr.as_ptr(), self.layout) },
        }
    }
}

#[repr(C)]
pub(in crate::Graphics::Resources::Resource) struct Heap {
    pub(in crate::Graphics::Resources::Resource) object: Object,
    pub(in crate::Graphics::Resources::Resource) desc: HeapDesc,
    pub(in crate::Graphics::Resources::Resource) memory: Memory,
}

pub(crate) extern "system" fn create_heap(
    _: This,
    desc: *const HeapDesc,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    // SAFETY: the title passes a description (null is tolerated).
    let Some(&desc) = (unsafe { desc.as_ref() }) else {
        return E_INVALIDARG;
    };
    tracing::debug!(
        size = desc.size,
        kind = desc.properties.kind,
        flags = format_args!("{:#x}", desc.flags),
        "heaps: the title makes one"
    );
    if desc.alignment != 0 && !desc.alignment.is_power_of_two() {
        return E_INVALIDARG;
    }
    let info = AllocationInfo {
        size: desc.size,
        alignment: desc.alignment.max(KIB_64),
    };
    let memory = match Memory::new(info) {
        Ok(memory) => memory,
        Err(hr) => return hr,
    };
    let heap = Box::new(Heap {
        object: Object::new(&HEAP_FUNCTIONS),
        desc,
        memory,
    });
    ComObjects::hand_out(HEAP, heap, iid, &HEAP_IIDS, out)
}

pub(in crate::Graphics::Resources::Resource) extern "system" fn heap_query(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    ComObjects::answer(HEAP, iid, ComObjects::is(iid, &HEAP_IIDS).then_some(this), out)
}

pub(in crate::Graphics::Resources::Resource) extern "system" fn heap_release(this: This) -> u32 {
    ComObjects::release_boxed::<Heap>(this)
}

pub(in crate::Graphics::Resources::Resource) extern "system" fn heap_desc(this: This, out: *mut HeapDesc) {
    if !out.is_null() {
        // SAFETY: `this` is a heap; the title passes room for a description.
        unsafe { out.write((*this.cast::<Heap>()).desc) };
    }
}

pub(in crate::Graphics::Resources::Resource) enum Backing {
    Committed(Memory),
    Placed { heap: This, offset: u64 },

    Address(*mut u8),

    Handle(u64),
}

impl Drop for Backing {
    fn drop(&mut self) {
        if let Backing::Placed { heap, .. } = *self {
            heap_release(heap);
        }
    }
}

#[repr(C)]
pub(in crate::Graphics::Resources::Resource) struct Resource {
    pub(in crate::Graphics::Resources::Resource) object: Object,
    pub(in crate::Graphics::Resources::Resource) desc: ResourceDesc,
    pub(in crate::Graphics::Resources::Resource) heap: HeapProperties,
    pub(in crate::Graphics::Resources::Resource) heap_flags: u32,
    pub(in crate::Graphics::Resources::Resource) backing: Backing,

    pub(in crate::Graphics::Resources::Resource) host: Hosted,
}

pub(crate) struct HostTexture {
    pub(crate) texture: windows::Win32::Graphics::Direct3D12::ID3D12Resource,

    pub(in crate::Graphics::Resources::Resource) layouts: std::sync::Mutex<Layouts>,

    pub(in crate::Graphics::Resources::Resource) shape: [u32; 3],

    pub(crate) bytes: u64,

    pub(in crate::Graphics::Resources::Resource) flags: u32,

    #[allow(dead_code)]
    pub(in crate::Graphics::Resources::Resource) filled: bool,

    pub(in crate::Graphics::Resources::Resource) fed: std::sync::atomic::AtomicBool,


    pub(in crate::Graphics::Resources::Resource) casts: Box<[u32]>,

    pub(in crate::Graphics::Resources::Resource) cast_viewed: std::sync::atomic::AtomicBool,

    pub(in crate::Graphics::Resources::Resource) rest: Option<u32>,
}

pub(in crate::Graphics::Resources::Resource) struct Layouts {
    pub(in crate::Graphics::Resources::Resource) all: u32,
    pub(in crate::Graphics::Resources::Resource) each: Vec<u32>,
}

pub(crate) type Made = (std::sync::Arc<HostTexture>, Option<std::sync::Arc<Twin>>);

pub(in crate::Graphics::Resources::Resource) struct Hosted {
    pub(in crate::Graphics::Resources::Resource) fast: std::sync::OnceLock<Made>,

    pub(in crate::Graphics::Resources::Resource) made: std::sync::Mutex<Option<Made>>,

    pub(in crate::Graphics::Resources::Resource) layout: u32,
    pub(in crate::Graphics::Resources::Resource) clear: Option<[u32; 5]>,

    pub(in crate::Graphics::Resources::Resource) refused: std::sync::atomic::AtomicBool,

    pub(in crate::Graphics::Resources::Resource) placed: std::sync::atomic::AtomicBool,

    pub(in crate::Graphics::Resources::Resource) evented: std::sync::atomic::AtomicBool,

    pub(in crate::Graphics::Resources::Resource) host_written: std::sync::atomic::AtomicBool,

    pub(in crate::Graphics::Resources::Resource) locked: std::sync::atomic::AtomicBool,

    pub(in crate::Graphics::Resources::Resource) casts: Box<[u32]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Creation {
    Address,

    Committed,

    Heap,

    PlacedView,
}

impl Creation {
    pub(crate) fn index(self) -> usize {
        self as usize
    }

}

pub(crate) fn creation(this: This) -> Creation {
    let r = resource(this);
    match r.backing {
        Backing::Committed(_) => Creation::Committed,
        Backing::Placed { .. } => Creation::Heap,
        Backing::Address(_) if r.host.placed.load(std::sync::atomic::Ordering::Relaxed) => {
            Creation::PlacedView
        }

        Backing::Address(_) | Backing::Handle(_) => Creation::Address,
    }
}

pub(crate) fn evented(this: This) -> bool {
    !this.is_null()
        && resource(this)
            .host
            .evented
            .load(std::sync::atomic::Ordering::Relaxed)
}

pub(crate) fn addressed(this: This) -> bool {
    !this.is_null()
        && matches!(resource(this).backing, Backing::Address(_))
        && creation(this) == Creation::Address
}

pub(in crate::Graphics::Resources::Resource) fn evented_from_creation(this: This, kind: Creation) {
    use std::sync::atomic::Ordering::Relaxed;
    if this.is_null() {
        return;
    }
    let r = resource(this);
    if r.desc.dimension == BUFFER {
        return;
    }
    crate::Graphics::TextureEvents::object_created(this, kind);
    if !fills(&r.desc) {
        return;
    }
    r.host.evented.store(true, Relaxed);
    if kind != Creation::Address {
        return;
    }
    let address = r.data() as u64;
    let size = footprint(&r.desc).map_or(0, |f| f.size);
    let placed: Vec<usize> = PLACED_TEXTURES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .range((address, [0; 14])..=(address, [u32::MAX; 14]))
        .map(|(_, &p)| p)
        .collect();
    for p in placed {
        let p = p as This;
        if !within(p, size) {
            continue;
        }
        resource(p).host.evented.store(true, Relaxed);
        if let Some(host) = host_copy_made(p) {
            crate::Graphics::TextureEvents::object_made(p, &host);
        }
    }
}

pub(in crate::Graphics::Resources::Resource) fn within(placed: This, size: u64) -> bool {
    footprint(&resource(placed).desc).is_some_and(|f| f.size <= size)
}

pub(crate) static COPIES_MADE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub(in crate::Graphics::Resources::Resource) static TEXTURES: std::sync::Mutex<std::collections::BTreeSet<usize>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());

pub(in crate::Graphics::Resources::Resource) fn textures() -> std::sync::MutexGuard<'static, std::collections::BTreeSet<usize>> {
    TEXTURES.lock().unwrap_or_else(|e| e.into_inner())
}

pub(in crate::Graphics::Resources::Resource) static TARGETS_AT: std::sync::Mutex<std::collections::BTreeMap<u64, usize>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());
