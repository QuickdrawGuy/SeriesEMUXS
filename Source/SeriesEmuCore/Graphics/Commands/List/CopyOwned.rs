use super::*;

pub(crate) fn detach(lists: &[This]) -> (Vec<Detached>, Vec<usize>) {
    let mut taken: Vec<Detached> = Vec::new();

    let mut seen: Vec<(This, Vec<usize>)> = Vec::new();
    let mut order = Vec::new();
    for &this in lists {
        if this.is_null() {
            continue;
        }
        if let Some((_, places)) = seen.iter().find(|(t, _)| *t == this) {
            order.extend_from_slice(places);
            continue;
        }
        let Some(fresh) = spare_list() else {
            continue;
        };
        // SAFETY: one of our lists, closed and submitted: nothing records

        let list = unsafe { &mut *this.cast_mut().cast::<List>() };
        let Some(host) = list.host.replace(fresh) else {
            continue;
        };
        taking(list, list.earlier.first().map_or(&host, |part| &part.host));
        let earlier = std::mem::take(&mut list.earlier);
        let uploads = std::mem::take(&mut *list.uploads.lock().unwrap_or_else(|e| e.into_inner()));
        let spare = spare_state();
        let state = std::mem::replace(
            &mut *list.state.lock().unwrap_or_else(|e| e.into_inner()),
            spare,
        );
        let mut places = Vec::with_capacity(earlier.len() + 1);
        for part in earlier {
            places.push(taken.len());
            taken.push(Detached {
                host: part.host,
                _uploads: Vec::new(),
                _state: None,
            });
        }
        places.push(taken.len());
        taken.push(Detached {
            host,
            _uploads: uploads,
            _state: Some(state),
        });
        order.extend_from_slice(&places);
        seen.push((this, places));
    }
    (taken, order)
}

pub(crate) extern "system" fn create_allocator(
    _: This,
    kind: u32,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    let allocator = Box::new(Allocator {
        object: Object::new(&ALLOCATOR_FUNCTIONS),
        kind,
    });
    ComObjects::hand_out(ALLOCATOR, allocator, iid, &ALLOCATOR_IIDS, out)
}

pub(crate) extern "system" fn create_list(
    _: This,
    _nodes: u32,
    kind: u32,
    allocator: This,
    pipeline: This,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    new_list(kind, allocator, pipeline, iid, out)
}

#[repr(C)]
#[derive(Debug)]
pub(crate) struct ListDesc {
    pub(in crate::Graphics::Commands::List) kind: u32,
    pub(in crate::Graphics::Commands::List) flags: u32,
    pub(in crate::Graphics::Commands::List) nodes: u32,
    pub(in crate::Graphics::Commands::List) barrier_batch: u32,
}

pub(crate) extern "system" fn create_list_x(
    _: This,
    desc: *const ListDesc,
    allocator: This,
    pipeline: This,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    // SAFETY: the title passes a description (null is tolerated).
    let Some(desc) = (unsafe { desc.as_ref() }) else {
        return E_INVALIDARG;
    };
    tracing::debug!(?desc, "command lists: console command list made");
    new_list(desc.kind, allocator, pipeline, iid, out)
}

pub(in crate::Graphics::Commands::List) fn new_list(
    kind: u32,
    allocator: This,
    pipeline: This,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    if allocator.is_null() {
        return E_INVALIDARG;
    }
    tracing::debug!(kind, "command lists: made");
    let list = Box::new(List {
        object: if crate::Graphics::Device::newer() {
            Object::new(&NEWER_LIST_FUNCTIONS)
        } else {
            Object::new(&LIST_FUNCTIONS)
        },
        kind,
        put: [0; 5],
        reserved: [0; 64],
        graphics_root_headers: [0; 128],
        compute_root_headers: [0; 128],
        pipeline_shadow: [0; 8],
        newer: [0; 256],
        uploads: Default::default(),
        host: crate::Graphics::Host::host().and_then(|h| match h.new_list() {
            Ok(list) => Some(list),
            Err(e) => {
                tracing::warn!(error = %e, "command lists: no host command list");
                None
            }
        }),
        state: {
            let mut state = crate::Graphics::Draw::State::default();
            state.set_pipeline(pipeline);
            std::sync::Mutex::new(state)
        },
        earlier: Vec::new(),
        gate: Vec::new(),
        taken: std::sync::atomic::AtomicBool::new(false),
        worked: std::sync::atomic::AtomicBool::new(false),
        syncs: std::sync::atomic::AtomicU32::new(0),
    });
    ComObjects::hand_out(LIST, list, iid, &LIST_IIDS, out)
}

pub(in crate::Graphics::Commands::List) extern "system" fn allocator_query(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    let found = ComObjects::is(iid, &ALLOCATOR_IIDS).then_some(this);
    ComObjects::answer(ALLOCATOR, iid, found, out)
}

pub(in crate::Graphics::Commands::List) extern "system" fn allocator_release(this: This) -> u32 {
    ComObjects::release_boxed::<Allocator>(this)
}

pub(in crate::Graphics::Commands::List) extern "system" fn allocator_reset(_: This) -> HRESULT {
    S_OK
}

pub(in crate::Graphics::Commands::List) extern "system" fn list_query(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    ComObjects::answer(LIST, iid, ComObjects::is(iid, &LIST_IIDS).then_some(this), out)
}

pub(in crate::Graphics::Commands::List) extern "system" fn list_release(this: This) -> u32 {
    ComObjects::release_boxed::<List>(this)
}

pub(in crate::Graphics::Commands::List) extern "system" fn list_type(this: This) -> u32 {
    // SAFETY: `this` is one of our lists.
    unsafe { (*this.cast::<List>()).kind }
}

pub(in crate::Graphics::Commands::List) extern "system" fn close(this: This) -> HRESULT {
    let _zone = crate::Profiling::zone!("list: close");
    if let Some(host) = host_list(this) {
        host.close();
    }
    S_OK
}

pub(in crate::Graphics::Commands::List) extern "system" fn reset(this: This, allocator: This, pipeline: This) -> HRESULT {
    if allocator.is_null() {
        return E_INVALIDARG;
    }
    crate::Profiling::title_thread_name("title: records lists");
    let _zone = crate::Profiling::zone!("list: reset");

    // SAFETY: the title passes one of our lists.
    let uploads = unsafe { &(*this.cast::<List>()).uploads };
    uploads.lock().unwrap_or_else(|e| e.into_inner()).clear();

    {
        // SAFETY: the title passes one of our lists, and neither records

        let list = unsafe { &mut *this.cast_mut().cast::<List>() };
        list.earlier.clear();
        list.gate.clear();
        list.taken
            .store(false, std::sync::atomic::Ordering::Relaxed);
        list.worked
            .store(false, std::sync::atomic::Ordering::Relaxed);
        list.syncs.store(0, std::sync::atomic::Ordering::Relaxed);
    }
    with_state(this, |host, state| {
        host.reset();
        crate::Graphics::CardZones::own(host, crate::Graphics::CardZones::START);
        state.reset(pipeline);
    });
    S_OK
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Barrier {
    pub(in crate::Graphics::Commands::List) kind: u32,
    pub(in crate::Graphics::Commands::List) flags: u32,
    pub(in crate::Graphics::Commands::List) first: This,
    pub(in crate::Graphics::Commands::List) second: u64,
    pub(in crate::Graphics::Commands::List) last: u64,
}

pub(in crate::Graphics::Commands::List) fn host_barrier(list: &crate::Graphics::Host::HostList, b: &Barrier) -> Option<Barrier> {
    use windows::core::Interface;

    let host = |r: This| -> Option<This> {
        let (copy, _) = crate::Graphics::Resource::host_side(r)?;
        Some(if copy.rest().is_some() {
            copy.texture.as_raw().cast_const().cast()
        } else {
            std::ptr::null()
        })
    };
    match b.kind {
        0 => {
            const BEGIN_ONLY: u32 = 1;
            if b.flags & BEGIN_ONLY != 0 {
                return None;
            }
            if crate::Graphics::Resource::host_side(b.first).is_some() {
                let (subresource, before) = (b.second as u32, (b.second >> 32) as u32);
                crate::Graphics::Barriers::title_transition(
                    list,
                    b.first as usize,
                    subresource,
                    before,
                    b.last as u32,
                );
            }
            None
        }
        1 => Some(Barrier {
            first: if b.first.is_null() {
                b.first
            } else {
                host(b.first)?
            },
            second: if b.second == 0 {
                0
            } else {
                host(b.second as This)? as u64
            },
            ..*b
        }),
        2 => Some(Barrier {
            first: if b.first.is_null() {
                b.first
            } else {
                match crate::Graphics::Resource::twin_resource(b.first) {
                    Some(twin) => twin.as_raw().cast_const().cast(),
                    None => host(b.first)?,
                }
            },
            ..*b
        }),
        _ => None,
    }
}

pub(in crate::Graphics::Commands::List) const UAV_BARRIER: Barrier = Barrier {
    kind: 2,
    flags: 0,
    first: std::ptr::null(),
    second: 0,
    last: 0,
};

pub(in crate::Graphics::Commands::List) extern "system" fn barrier(this: This, count: u32, barriers: *const Barrier) -> u32 {
    let _zone = crate::Profiling::zone_fine!("list: barrier");
    if let Some(list) = host_list(this)
        && !barriers.is_null()
    {
        // SAFETY: the title passes `count` barriers.
        let barriers = unsafe { std::slice::from_raw_parts(barriers, count as usize) };
        let mut host: Vec<Barrier> = barriers
            .iter()
            .filter_map(|b| host_barrier(list, b))
            .collect();

        if barriers.iter().any(|b| {
            b.kind != 1
                && !b.first.is_null()
                && crate::Graphics::Resource::buffer_bytes(b.first).is_some()
        }) {
            host.push(UAV_BARRIER);
        }
        if !host.is_empty() {
            use windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_BARRIER;
            const _: () = assert!(size_of::<Barrier>() == size_of::<D3D12_RESOURCE_BARRIER>());
            // SAFETY: the same layout; borrowed resource pointers, never

            let host = unsafe {
                std::slice::from_raw_parts(
                    host.as_ptr().cast::<D3D12_RESOURCE_BARRIER>(),
                    host.len(),
                )
            };
            // SAFETY: an open list and live resources.
            unsafe { list.list.ResourceBarrier(host) };
        }
    }
    0
}

pub(crate) fn uses(list: &crate::Graphics::Host::HostList, resource: This, state: u32) {
    if let Some((copy, _)) = crate::Graphics::Resource::host_side(resource) {
        list.uses(resource, &copy, state);
    }
}

pub(in crate::Graphics::Commands::List) const COPY_DEST: u32 = 0x400;

pub(in crate::Graphics::Commands::List) const COPY_SOURCE: u32 = 0x800;

pub(in crate::Graphics::Commands::List) fn buffer_range(buffer: This, offset: u64, len: u64) -> Option<*mut u8> {
    let (data, size) = crate::Graphics::Resource::buffer_bytes(buffer)?;
    let end = offset.checked_add(len)?;
    if end > size {
        tracing::warn!(
            offset,
            len,
            size,
            "copies: a range reaches outside its buffer"
        );
        return None;
    }
    // SAFETY: inside the buffer, checked above.
    Some(unsafe { data.add(offset as usize) })
}

pub(in crate::Graphics::Commands::List) fn copy_owned(list: &crate::Graphics::Host::HostList, dst: u64, src: u64, len: u64) -> bool {
    let n = len as usize;

    crate::Graphics::BufferObjects::destination(dst as usize, n);

    let owned_side = crate::Graphics::Regions::owned(dst as usize, n)
        || crate::Graphics::Regions::owned(src as usize, n)
        || crate::Graphics::HeapFeed::holds(dst, len)
        || crate::Graphics::HeapFeed::holds(src, len)
        || crate::Graphics::Pieces::holds(dst, len)
        || crate::Graphics::Pieces::holds(src, len);
    if len == 0 || !(owned_side || crate::Graphics::BufferObjects::in_one(src as usize, n)) {
        if len > 0
            && (crate::Graphics::Regions::touches_taken(dst as usize, n)
                || crate::Graphics::Regions::touches_taken(src as usize, n))
        {
            crate::Graphics::Regions::refused(crate::Graphics::Regions::Refused::CopyPart, dst as usize, n);
        }
        return false;
    }
    let (Some(from), Some(to), Some(host)) = (
        crate::Graphics::Shadow::find(src, len),
        crate::Graphics::Shadow::find(dst, len),
        crate::Graphics::Host::host(),
    ) else {
        if !owned_side {
            return false;
        }
        crate::Graphics::Regions::refused(crate::Graphics::Regions::Refused::Copy, dst as usize, n);
        return true;
    };
    if from.left(src) < len || to.left(dst) < len {
        if !owned_side {
            return false;
        }
        crate::Graphics::Regions::refused(crate::Graphics::Regions::Refused::Copy, dst as usize, n);
        return true;
    }
    from.refresh(
        list,
        src,
        len,
        crate::Graphics::AskWhy::Ask::sized(crate::Graphics::AskWhy::Who::CopySource, len),
    );
    to.refresh(
        list,
        dst,
        len,
        crate::Graphics::AskWhy::Ask::sized(crate::Graphics::AskWhy::Who::CopyDest, len),
    );
    to.gpu_writes(list, dst, len);
    let (at, into) = (from.offset(src), to.offset(dst));
    crate::Graphics::Barriers::wait(list, crate::Graphics::Barriers::Wait::CopyBefore);
    // SAFETY: an open list; the ranges lie in the live buffers (checked

    unsafe {
        if std::sync::Arc::ptr_eq(&from, &to) {
            use windows::Win32::Graphics::Direct3D12::{
                D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE,
            };
            let Some(through) = host.uav_buffer(crate::Graphics::HostMemory::Pool::Bind, len) else {
                crate::Graphics::Regions::refused(crate::Graphics::Regions::Refused::Copy, dst as usize, n);
                return true;
            };
            list.list
                .CopyBufferRegion(&through, 0, &from.buffer, at, len);
            list.list.ResourceBarrier(&[crate::Graphics::Host::transition(
                &through,
                D3D12_RESOURCE_STATE_COPY_DEST,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
            )]);
            crate::Graphics::Barriers::wait(list, crate::Graphics::Barriers::Wait::CopyBetween);
            list.list
                .CopyBufferRegion(&to.buffer, into, &through, 0, len);
            list.keep(&through);
        } else {
            list.list
                .CopyBufferRegion(&to.buffer, into, &from.buffer, at, len);
        }
    }
    crate::Graphics::Barriers::wait(list, crate::Graphics::Barriers::Wait::CopyAfter);
    true
}

pub(in crate::Graphics::Commands::List) extern "system" fn copy_buffer_region(
    this: This,
    dst: This,
    dst_offset: u64,
    src: This,
    src_offset: u64,
    len: u64,
) {
    let _zone = crate::Profiling::zone_fine!("list: copy buffer region");
    if let Some(list) = host_list(this)
        && let Some(to) = buffer_range(dst, dst_offset, len)
        && let Some(from) = buffer_range(src, src_offset, len)
        && !crate::Graphics::RayTracing::size_copied(list, to as usize, from as usize, len)
        && !copy_owned(list, to as u64, from as u64, len)
    {
        list.defer_copy(
            to,
            from,
            len as usize,
            crate::Graphics::Host::StepFrom::CopyRegion,
        );
    }
}

pub(in crate::Graphics::Commands::List) fn unlike(dst: This, src: This) -> bool {
    let unlike = crate::Graphics::Resource::stands_in(dst) != crate::Graphics::Resource::stands_in(src);
    if unlike {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            tracing::warn!(?dst, ?src, "copies: a copy between a stand-in target and title-format texels skipped (said once)")
        });
    }
    unlike
}

pub(in crate::Graphics::Commands::List) fn title_resource_desc(
    this: This,
) -> Option<windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_DESC> {
    use windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_DESC;
    const _: () = assert!(
        size_of::<crate::Graphics::Resource::ResourceDesc>() == size_of::<D3D12_RESOURCE_DESC>()
    );
    if !crate::Graphics::Resource::is_resource(this) {
        return None;
    }
    let mut desc = D3D12_RESOURCE_DESC::default();
    // SAFETY: `is_resource` verified `this` uses `RESOURCE_FUNCTIONS`, whose

    unsafe {
        let f: extern "system" fn(This, *mut D3D12_RESOURCE_DESC) =
            std::mem::transmute(*(*this).table().add(10));
        f(this, &mut desc);
    }
    Some(desc)
}

pub(in crate::Graphics::Commands::List) fn title_mip_count(d: &windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_DESC) -> u32 {
    use windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_DIMENSION_TEXTURE3D;
    let depth = if d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D {
        u64::from(d.DepthOrArraySize)
    } else {
        1
    };
    match d.MipLevels {
        0 => {
            64 - d
                .Width
                .max(u64::from(d.Height))
                .max(depth)
                .max(1)
                .leading_zeros()
        }
        n => u32::from(n),
    }
}

pub(in crate::Graphics::Commands::List) fn same_extent(title: (u64, u32), level: u32, host: (u64, u32), host_level: u32) -> bool {
    let side = |v: u64, l: u32| (v >> l.min(63)).max(1);
    side(title.0, level) == side(host.0, host_level)
        && side(u64::from(title.1), level) == side(u64::from(host.1), host_level)
}

pub(in crate::Graphics::Commands::List) fn host_mip_base(
    title: &windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_DESC,
    host: &windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_DESC,
) -> Option<(u32, u32, u32)> {
    use windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_DIMENSION_TEXTURE3D;
    let title_mips = title_mip_count(title).max(1);
    let title_slices = if title.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D {
        1
    } else {
        u32::from(title.DepthOrArraySize).max(1)
    };
    let host_mips = u32::from(host.MipLevels).max(1);
    if host.Width == title.Width && host.Height == title.Height && host_mips == title_mips {
        return Some((0, title_mips, title_slices));
    }
    let guess = title_mips.saturating_sub(host_mips);
    let base = if same_extent(
        (title.Width, title.Height),
        guess,
        (host.Width, host.Height),
        0,
    ) {
        guess
    } else {
        (0..title_mips)
            .find(|&b| same_extent((title.Width, title.Height), b, (host.Width, host.Height), 0))?
    };
    Some((base, title_mips, title_slices))
}
