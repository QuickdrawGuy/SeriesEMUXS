use super::*;

pub(crate) fn detach(lists: &[This]) -> (Vec<Detached>, Vec<usize>) {
    let mut taken: Vec<Detached> = Vec::with_capacity(lists.len());
    let mut order: Vec<usize> = Vec::with_capacity(lists.len());
    let mut seen: Vec<(This, usize, usize)> = if lists.len() > 1 {
        Vec::with_capacity(lists.len())
    } else {
        Vec::new()
    };

    for &this in lists {
        if this.is_null() {
            continue;
        }
        if lists.len() > 1
            && let Some(&(_, start, len)) = seen.iter().find(|&&(t, _, _)| t == this)
        {
            order.extend(start..start + len);
            continue;
        }
        let Some(fresh) = spare_list() else {
            continue;
        };
        // SAFETY: one of our command lists, closed and submitted.
        let list = unsafe { &mut *this.cast_mut().cast::<List>() };
        let Some(host) = list.host.replace(fresh) else {
            continue;
        };
        taking(list, list.earlier.first().map_or(&host, |part| &part.host));
        let earlier = std::mem::take(&mut list.earlier);
        let uploads =
            std::mem::take(&mut *list.uploads.lock().unwrap_or_else(|e| e.into_inner()));
        let spare = spare_state();
        let state = std::mem::replace(
            &mut *list.state.lock().unwrap_or_else(|e| e.into_inner()),
            spare,
        );
        let start = taken.len();
        for part in earlier {
            order.push(taken.len());
            taken.push(Detached {
                host: part.host,
                _uploads: Vec::new(),
                _state: None,
            });
        }
        order.push(taken.len());
        taken.push(Detached {
            host,
            _uploads: uploads,
            _state: Some(state),
        });
        if lists.len() > 1 {
            seen.push((this, start, taken.len() - start));
        }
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
    // SAFETY: caller passes an optional `ListDesc` pointer.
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

pub(in crate::Graphics::Commands::List) extern "system" fn allocator_query(
    this: This,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    let found = ComObjects::is(iid, &ALLOCATOR_IIDS).then_some(this);
    ComObjects::answer(ALLOCATOR, iid, found, out)
}

pub(in crate::Graphics::Commands::List) extern "system" fn allocator_release(this: This) -> u32 {
    ComObjects::release_boxed::<Allocator>(this)
}

pub(in crate::Graphics::Commands::List) extern "system" fn allocator_reset(_: This) -> HRESULT {
    S_OK
}

pub(in crate::Graphics::Commands::List) extern "system" fn list_query(
    this: This,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    ComObjects::answer(LIST, iid, ComObjects::is(iid, &LIST_IIDS).then_some(this), out)
}

pub(in crate::Graphics::Commands::List) extern "system" fn list_release(this: This) -> u32 {
    ComObjects::release_boxed::<List>(this)
}

pub(in crate::Graphics::Commands::List) extern "system" fn list_type(this: This) -> u32 {
    // SAFETY: `this` is one of our command lists.
    unsafe { (*this.cast::<List>()).kind }
}

pub(in crate::Graphics::Commands::List) extern "system" fn close(this: This) -> HRESULT {
    let _zone = crate::Profiling::zone!("list: close");
    if let Some(host) = host_list(this) {
        host.close();
    }
    S_OK
}

pub(in crate::Graphics::Commands::List) extern "system" fn reset(
    this: This,
    allocator: This,
    pipeline: This,
) -> HRESULT {
    if allocator.is_null() {
        return E_INVALIDARG;
    }
    crate::Profiling::title_thread_name("title: records lists");
    let _zone = crate::Profiling::zone!("list: reset");

    // SAFETY: title passes one of our command lists.
    let uploads = unsafe { &(*this.cast::<List>()).uploads };
    uploads.lock().unwrap_or_else(|e| e.into_inner()).clear();

    {
        // SAFETY: title passes one of our command lists with exclusive recording access.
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

#[inline]
pub(in crate::Graphics::Commands::List) fn host_barrier(
    list: &crate::Graphics::Host::HostList,
    b: &Barrier,
) -> Option<Barrier> {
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
            if (b.flags & BEGIN_ONLY) != 0 {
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

pub(in crate::Graphics::Commands::List) extern "system" fn barrier(
    this: This,
    count: u32,
    barriers: *const Barrier,
) -> u32 {
    let _zone = crate::Profiling::zone_fine!("list: barrier");
    if let Some(list) = host_list(this)
        && !barriers.is_null()
        && count > 0
    {
        // SAFETY: title passes `count` valid `Barrier` entries.
        let barriers = unsafe { std::slice::from_raw_parts(barriers, count as usize) };
        const INLINE: usize = 16;
        let mut stack = [UAV_BARRIER; INLINE];
        let mut stack_len = 0usize;
        let mut heap: Vec<Barrier> = Vec::new();
        let mut need_uav = false;

        let push_barrier = |b: Barrier,
                            stack: &mut [Barrier; INLINE],
                            stack_len: &mut usize,
                            heap: &mut Vec<Barrier>| {
            if heap.is_empty() && *stack_len < INLINE {
                stack[*stack_len] = b;
                *stack_len += 1;
            } else {
                if heap.is_empty() {
                    heap.reserve(INLINE * 2);
                    heap.extend_from_slice(&stack[..*stack_len]);
                }
                heap.push(b);
            }
        };

        for b in barriers {
            if !need_uav
                && b.kind != 1
                && !b.first.is_null()
                && crate::Graphics::Resource::buffer_bytes(b.first).is_some()
            {
                need_uav = true;
            }
            if let Some(hb) = host_barrier(list, b) {
                push_barrier(hb, &mut stack, &mut stack_len, &mut heap);
            }
        }
        if need_uav {
            push_barrier(UAV_BARRIER, &mut stack, &mut stack_len, &mut heap);
        }

        let slice: &[Barrier] = if heap.is_empty() {
            &stack[..stack_len]
        } else {
            &heap
        };
        if !slice.is_empty() {
            use windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_BARRIER;
            const _: () = assert!(size_of::<Barrier>() == size_of::<D3D12_RESOURCE_BARRIER>());
            // SAFETY: identical layout to `D3D12_RESOURCE_BARRIER` with borrowed pointers.
            let host = unsafe {
                std::slice::from_raw_parts(
                    slice.as_ptr().cast::<D3D12_RESOURCE_BARRIER>(),
                    slice.len(),
                )
            };
            // SAFETY: open command list and live host resources.
            unsafe { list.list.ResourceBarrier(host) };
        }
    }
    0
}

#[inline]
pub(crate) fn uses(list: &crate::Graphics::Host::HostList, resource: This, state: u32) {
    if let Some((copy, _)) = crate::Graphics::Resource::host_side(resource) {
        list.uses(resource, &copy, state);
    }
}

pub(in crate::Graphics::Commands::List) const COPY_DEST: u32 = 0x400;
pub(in crate::Graphics::Commands::List) const COPY_SOURCE: u32 = 0x800;

#[cold]
#[inline(never)]
fn warn_buffer_range_oob(offset: u64, len: u64, size: u64) {
    tracing::warn!(
        offset,
        len,
        size,
        "copies: a range reaches outside its buffer"
    );
}

#[inline]
pub(in crate::Graphics::Commands::List) fn buffer_range(
    buffer: This,
    offset: u64,
    len: u64,
) -> Option<*mut u8> {
    let (data, size) = crate::Graphics::Resource::buffer_bytes(buffer)?;
    let end = offset.checked_add(len)?;
    if end > size {
        warn_buffer_range_oob(offset, len, size);
        return None;
    }
    // SAFETY: validated within buffer bounds.
    Some(unsafe { data.add(offset as usize) })
}

pub(in crate::Graphics::Commands::List) fn copy_owned(
    list: &crate::Graphics::Host::HostList,
    dst: u64,
    src: u64,
    len: u64,
) -> bool {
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
            crate::Graphics::Regions::refused(
                crate::Graphics::Regions::Refused::CopyPart,
                dst as usize,
                n,
            );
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
        crate::Graphics::Regions::refused(
            crate::Graphics::Regions::Refused::Copy,
            dst as usize,
            n,
        );
        return true;
    };
    if from.left(src) < len || to.left(dst) < len {
        if !owned_side {
            return false;
        }
        crate::Graphics::Regions::refused(
            crate::Graphics::Regions::Refused::Copy,
            dst as usize,
            n,
        );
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
    // SAFETY: open command list and validated buffer ranges.
    unsafe {
        if std::sync::Arc::ptr_eq(&from, &to) {
            use windows::Win32::Graphics::Direct3D12::{
                D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE,
            };
            let Some(through) = host.uav_buffer(crate::Graphics::HostMemory::Pool::Bind, len) else {
                crate::Graphics::Regions::refused(
                    crate::Graphics::Regions::Refused::Copy,
                    dst as usize,
                    n,
                );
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

#[cold]
#[inline(never)]
fn warn_unlike_copy(dst: This, src: This) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    if !ONCE.is_completed() {
        ONCE.call_once(|| {
            tracing::warn!(
                ?dst,
                ?src,
                "copies: a copy between a stand-in target and title-format texels skipped (said once)"
            );
        });
    }
}

#[inline]
pub(in crate::Graphics::Commands::List) fn unlike(dst: This, src: This) -> bool {
    let unlike =
        crate::Graphics::Resource::stands_in(dst) != crate::Graphics::Resource::stands_in(src);
    if unlike {
        warn_unlike_copy(dst, src);
    }
    unlike
}

#[inline]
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
    // SAFETY: `is_resource` verified `this` uses `RESOURCE_FUNCTIONS`, slot 10 is `GetDesc`.
    unsafe {
        let f: extern "system" fn(This, *mut D3D12_RESOURCE_DESC) =
            std::mem::transmute(*(*this).table().add(10));
        f(this, &mut desc);
    }
    Some(desc)
}

#[inline]
pub(in crate::Graphics::Commands::List) fn title_mip_count(
    d: &windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_DESC,
) -> u32 {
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

#[inline(always)]
pub(in crate::Graphics::Commands::List) fn same_extent(
    title: (u64, u32),
    level: u32,
    host: (u64, u32),
    host_level: u32,
) -> bool {
    let side = |v: u64, l: u32| (v >> l.min(63)).max(1);
    side(title.0, level) == side(host.0, host_level)
        && side(u64::from(title.1), level) == side(u64::from(host.1), host_level)
}

#[inline]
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
