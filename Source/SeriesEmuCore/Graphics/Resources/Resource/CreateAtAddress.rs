use super::*;

pub(crate) extern "system" fn create_at_address(
    this: This,
    address: u64,
    desc: *const ResourceDesc,
    layout: u32,
    clear: *const c_void,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    // SAFETY: the title passes a description (null is tolerated).
    let Some(&desc) = (unsafe { desc.as_ref() }) else {
        return E_INVALIDARG;
    };
    if address == 0 {
        return E_INVALIDARG;
    }
    if crate::Graphics::Mips::is_handle(address) {
        return at_handle(address, desc, layout, clear, iid, out);
    }

    if !this.is_null()
        && desc.dimension != BUFFER
        && crate::Graphics::Pager::in_arena(address as usize, 1)
    {
        // SAFETY: 56 bytes in the description's layout.
        let words = unsafe {
            std::ptr::from_ref(&desc)
                .cast::<[u32; 14]>()
                .read_unaligned()
        };
        crate::Graphics::Mips::arena_texture(address, false, &words);
    }
    tracing::trace!(
        address = format_args!("{address:#x}"),
        dimension = desc.dimension,
        width = desc.width,
        layout,
        "resource at an address"
    );
    const DEFAULT: HeapProperties = HeapProperties {
        kind: 1,
        cpu_pages: 0,
        pool: 0,
        creation_nodes: 1,
        visible_nodes: 1,
    };
    let made = hand_out_resource(
        desc,
        DEFAULT,
        0,
        Backing::Address(address as *mut u8),
        layout,
        clear,
        &[],
        iid,
        out,
    );

    if made == S_OK && !this.is_null() && !out.is_null() {
        // SAFETY: on success app out pointer holds the resource.
        let object = unsafe { out.read() } as usize;
        if desc.dimension == BUFFER {
            let size = desc.width.next_multiple_of(1 << 16);
            crate::Graphics::PoolHeap::member(
                object,
                address as usize,
                (address + desc.width) as usize,
                crate::Graphics::PoolHeap::buffer_desc(size),
                Box::default(),
            );
        } else if let Some(title) = footprint(&desc) {
            let d = host_desc(&desc);
            // SAFETY: the description has the host layout (as in

            let plain = unsafe {
                std::ptr::from_ref(&d)
                    .cast::<windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_DESC>()
                    .read()
            };

            let casts = if crate::Graphics::FormatViews::casting().is_some() {
                crate::Graphics::FormatViews::casts_for(d.format, d.flags, d.sample_count, &[])
            } else {
                Vec::new()
            };
            crate::Graphics::PoolHeap::member(
                object,
                address as usize,
                (address + title.size) as usize,
                plain,
                casts.into_boxed_slice(),
            );
        }
    }

    if made == S_OK && !this.is_null() && desc.dimension != BUFFER {
        // SAFETY: on success app out pointer holds the resource.
        let object = unsafe { out.read() } as usize;
        ADDRESSED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(address)
            .or_default()
            .push(object);
        object_changed(address);
        evented_from_creation(object as This, Creation::Address);
    }
    made
}

pub(in crate::Graphics::Resources::Resource) fn at_handle(
    handle: u64,
    desc: ResourceDesc,
    layout: u32,
    clear: *const c_void,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    // SAFETY: 56 bytes in the description's layout.
    let words = unsafe {
        std::ptr::from_ref(&desc)
            .cast::<[u32; 14]>()
            .read_unaligned()
    };
    let (texture, rest) = match crate::Graphics::Mips::object_asked(handle, &words, layout) {
        crate::Graphics::Mips::AtHandle::Mip => {
            if !out.is_null() {
                // SAFETY: app out pointer.
                unsafe { out.write(std::ptr::null()) };
            }
            return S_OK;
        }
        crate::Graphics::Mips::AtHandle::Refused => return E_OUTOFMEMORY,
        crate::Graphics::Mips::AtHandle::Loaded(texture, rest) => (texture, rest),
    };
    const COMMON: u32 = 0;
    const DEFAULT: HeapProperties = HeapProperties {
        kind: 1,
        cpu_pages: 0,
        pool: 0,
        creation_nodes: 1,
        visible_nodes: 1,
    };
    let mut resource = new_resource(
        desc,
        DEFAULT,
        0,
        Backing::Handle(handle),
        COMMON,
        clear,
        &[],
    );
    let host = std::sync::Arc::new(HostTexture::at_handle(texture, rest));
    *resource
        .host
        .made
        .get_mut()
        .unwrap_or_else(|e| e.into_inner()) = Some((host, None));
    resource
        .host
        .host_written
        .store(true, std::sync::atomic::Ordering::Relaxed);

    ComObjects::hand_out(RESOURCE, resource, iid, &RESOURCE_IIDS, out)
}

pub(in crate::Graphics::Resources::Resource) static ADDRESSED: std::sync::Mutex<std::collections::BTreeMap<u64, Vec<usize>>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

pub(crate) struct AtAddress {
    pub(crate) resource: This,

    pub(crate) placed: bool,
    pub(crate) desc: ResourceDesc,

    pub(crate) host: Option<std::sync::Arc<HostTexture>>,
}

pub(crate) fn textures_at(address: u64) -> Vec<AtAddress> {
    let at = |this: This, placed: bool| {
        let r = resource(this);
        let host = r
            .host
            .made
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|(h, _)| h.clone());
        AtAddress {
            resource: this,
            placed,
            desc: r.desc,
            host,
        }
    };

    let placed: Vec<usize> = PLACED_TEXTURES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .range((address, [0; 14])..=(address, [u32::MAX; 14]))
        .map(|(_, &r)| r)
        .collect();
    let mut found: Vec<AtAddress> = placed.into_iter().map(|r| at(r as This, true)).collect();

    let addressed = ADDRESSED.lock().unwrap_or_else(|e| e.into_inner());
    found.extend(
        addressed
            .get(&address)
            .into_iter()
            .flatten()
            .map(|&r| at(r as This, false)),
    );
    drop(addressed);
    found.retain(|t| fills(&t.desc));
    found
}

pub(crate) fn object_at(address: u64) -> Option<ObjectAt> {
    if TARGETS_AT
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains_key(&address)
    {
        return Some(ObjectAt::HostWritten);
    }
    ADDRESSED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains_key(&address)
        .then_some(ObjectAt::Created)
}

pub(in crate::Graphics::Resources::Resource) fn object_changed(address: u64) {
    crate::Graphics::Descriptor::Stage::changed(address, address + 1);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ObjectAt {
    HostWritten,

    Created,
}

pub(crate) fn placed_desc_from(desc: &[u32; 14], first: u32, mips: u32) -> [u32; 14] {
    // SAFETY: 56 bytes in the description's layout.
    let mut d = unsafe { desc.as_ptr().cast::<ResourceDesc>().read_unaligned() };
    d.width = (d.width >> first.min(63)).max(1);
    d.height = (d.height >> first.min(31)).max(1);
    d.mip_levels = mips.saturating_sub(first).clamp(1, u32::from(u16::MAX)) as u16;
    let mut out = [0u32; 14];
    // SAFETY: as above, into 56 bytes.
    unsafe { out.as_mut_ptr().cast::<ResourceDesc>().write_unaligned(d) };
    out
}

pub(crate) fn placed_layout(desc: &[u32; 14]) -> Option<Texture::Layout> {
    // SAFETY: 56 bytes in the description's layout.
    let d = unsafe { desc.as_ptr().cast::<ResourceDesc>().read_unaligned() };
    if d.dimension == BUFFER {
        return None;
    }
    let t = texture_layout(&d)?;
    Some(t.planes.first()?.layout.clone())
}

pub(crate) fn placed_host_desc(
    desc: &[u32; 14],
) -> Option<windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_DESC> {
    // SAFETY: 56 bytes in the description's layout.
    let d = unsafe { desc.as_ptr().cast::<ResourceDesc>().read_unaligned() };
    if d.dimension == BUFFER {
        return None;
    }
    let d = host_desc(&d);
    // SAFETY: the description has the host layout (checked size, same

    Some(unsafe {
        std::ptr::from_ref(&d)
            .cast::<windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_DESC>()
            .read()
    })
}

pub(crate) fn placed_host_texture(
    desc: &[u32; 14],
) -> Option<windows::Win32::Graphics::Direct3D12::ID3D12Resource> {
    const COPY_DEST: u32 = 0x400;
    // SAFETY: 56 bytes in the description's layout.
    let d = unsafe { desc.as_ptr().cast::<ResourceDesc>().read_unaligned() };
    host_texture(&d, COPY_DEST, std::ptr::null(), None, 0).map(|(t, _)| t)
}

pub(in crate::Graphics::Resources::Resource) static PLACED_TEXTURES: std::sync::Mutex<std::collections::BTreeMap<(u64, [u32; 14]), usize>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

pub(crate) fn placed_bytes(desc: &[u32; 14]) -> Option<u64> {
    // SAFETY: 56 bytes in the description's layout.
    let d = unsafe { desc.as_ptr().cast::<ResourceDesc>().read_unaligned() };
    if d.dimension == BUFFER {
        return None;
    }
    footprint(&d).map(|f| f.size)
}

pub(crate) fn placed_desc_key(desc: &[u32; 14]) -> [u32; 14] {
    let mut key = *desc;
    key[1] = 0;
    key[13] = 0;
    key
}

pub(crate) fn placed_bytes_from(desc: &[u32; 14], first: u32) -> Option<u64> {
    // SAFETY: 56 bytes in the description's layout.
    let d = unsafe { desc.as_ptr().cast::<ResourceDesc>().read_unaligned() };
    if first == 0 || d.dimension == BUFFER {
        return placed_bytes(desc);
    }
    let whole = placed_bytes(desc)?;
    let Some(t) = texture_layout(&d).filter(|t| t.planes.len() == 1) else {
        return Some(whole);
    };
    let bytes = t.planes[0].layout.bytes_from(first);
    Some(bytes.next_multiple_of(t.alignment.max(1)).min(whole))
}

pub(crate) fn first_mip(view: &[u32]) -> u32 {
    const TEXTURE_2D: u32 = 4;
    const TEXTURE_2D_ARRAY: u32 = 5;
    const TEXTURE_3D: u32 = 8;
    const TEXTURE_CUBE: u32 = 9;
    const TEXTURE_CUBE_ARRAY: u32 = 10;
    match *view {
        [
            _,
            TEXTURE_2D | TEXTURE_2D_ARRAY | TEXTURE_3D | TEXTURE_CUBE | TEXTURE_CUBE_ARRAY,
            _,
            _,
            first,
            ..,
        ] => first.min(15),
        _ => 0,
    }
}

pub(in crate::Graphics::Resources::Resource) fn parse_texture_at_cache(raw: Option<&str>) -> bool {
    raw.map(str::trim).is_some_and(|v| {
        v.eq_ignore_ascii_case("1")
            || v.eq_ignore_ascii_case("on")
            || v.eq_ignore_ascii_case("true")
            || v.eq_ignore_ascii_case("yes")
    })
}

pub(in crate::Graphics::Resources::Resource) fn texture_at_cache_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = parse_texture_at_cache(Ok::<String, std::env::VarError>("1".to_owned()).ok().as_deref());
        if on {
            tracing::info!(
                "resource: texture at cache=1, per-thread texture_at cache enabled"
            );
        }
        on
    })
}

pub(in crate::Graphics::Resources::Resource) const TEXTURE_AT_TLS_MAX: usize = 16_384;

pub(in crate::Graphics::Resources::Resource) struct TextureAtCache {
    pub(in crate::Graphics::Resources::Resource) entries: crate::Graphics::Host::FastMap<(u64, [u32; 14]), usize>,
    pub(in crate::Graphics::Resources::Resource) max: usize,
}

impl TextureAtCache {
    pub(in crate::Graphics::Resources::Resource) fn new(max: usize) -> Self {
        Self {
            entries: crate::Graphics::Host::FastMap::default(),
            max,
        }
    }

    pub(in crate::Graphics::Resources::Resource) fn get_or_insert_with(
        &mut self,
        address: u64,
        key: [u32; 14],
        lookup: impl FnOnce(u64, &[u32; 14]) -> Option<usize>,
    ) -> Option<usize> {
        if let Some(&r) = self.entries.get(&(address, key)) {
            return Some(r);
        }
        let r = lookup(address, &key)?;
        if self.entries.len() >= self.max {
            self.entries.clear();
        }
        self.entries.insert((address, key), r);
        Some(r)
    }
}

pub(crate) fn texture_at(address: u64, desc: &[u32; 14]) -> Option<This> {
    let key = placed_desc_key(desc);

    if !texture_at_cache_on() {
        return texture_at_table(address, &key);
    }
    thread_local! {
        static SEEN: std::cell::RefCell<TextureAtCache> =
            std::cell::RefCell::new(TextureAtCache::new(TEXTURE_AT_TLS_MAX));
    }
    SEEN.with(|s| {
        s.borrow_mut()
            .get_or_insert_with(address, key, |a, k| {
                texture_at_table(a, k).map(|p| p as usize)
            })
            .map(|r| r as This)
    })
}

pub(in crate::Graphics::Resources::Resource) fn texture_at_table(address: u64, desc: &[u32; 14]) -> Option<This> {
    let mut map = PLACED_TEXTURES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&r) = map.get(&(address, *desc)) {
        return Some(r as This);
    }
    // SAFETY: 56 bytes in the description's layout.
    let d = unsafe { desc.as_ptr().cast::<ResourceDesc>().read_unaligned() };
    if d.dimension == BUFFER {
        return None;
    }
    let mut out = std::ptr::null();
    let made = create_at_address(
        std::ptr::null(),
        address,
        &d,
        0,
        std::ptr::null(),
        &RESOURCE_IIDS[0],
        &mut out,
    );
    if made != S_OK {
        return None;
    }
    map.insert((address, *desc), out as usize);
    crate::Graphics::Texture::placed_in_host_written(address, desc);
    resource(out)
        .host
        .placed
        .store(true, std::sync::atomic::Ordering::Relaxed);

    if fills(&d) {
        let covered = ADDRESSED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&address)
            .into_iter()
            .flatten()
            .any(|&o| {
                evented(o as This)
                    && footprint(&resource(o as This).desc).is_some_and(|f| within(out, f.size))
            });
        if covered {
            resource(out)
                .host
                .evented
                .store(true, std::sync::atomic::Ordering::Relaxed);
            crate::Graphics::TextureEvents::object_created(out, Creation::PlacedView);
        }
    }
    Some(out)
}

pub(crate) extern "system" fn create_placed(
    _: This,
    heap: This,
    offset: u64,
    desc: *const ResourceDesc,
    state: u32,
    clear: *const c_void,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    // SAFETY: the title passes a description (null is tolerated).
    let Some(&desc) = (unsafe { desc.as_ref() }) else {
        return E_INVALIDARG;
    };
    if heap.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the title passes one of our heaps.
    let h = unsafe { &*heap.cast::<Heap>() };
    let fits = footprint(&desc).is_some_and(|info| {
        offset.is_multiple_of(info.alignment)
            && offset
                .checked_add(info.size)
                .is_some_and(|end| end <= h.desc.size)
    });
    if !fits {
        tracing::warn!(
            ?desc,
            offset,
            heap = h.desc.size,
            "placed resource does not fit"
        );
        return E_INVALIDARG;
    }
    ComObjects::add_ref(heap);
    let backing = Backing::Placed { heap, offset };
    let made = hand_out_resource(
        desc,
        h.desc.properties,
        h.desc.flags,
        backing,
        crate::Graphics::Barriers::state_layout(state),
        clear,
        &[],
        iid,
        out,
    );
    if made == S_OK {
        // SAFETY: on success app out pointer holds the resource.
        evented_from_creation(unsafe { out.read() }, Creation::Heap);
    }
    made
}

pub(in crate::Graphics::Resources::Resource) extern "system" fn resource_query(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    ComObjects::answer(
        RESOURCE,
        iid,
        ComObjects::is(iid, &RESOURCE_IIDS).then_some(this),
        out,
    )
}

pub(in crate::Graphics::Resources::Resource) extern "system" fn resource_release(this: This) -> u32 {
    ComObjects::release_boxed::<Resource>(this)
}
