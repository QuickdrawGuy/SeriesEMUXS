use super::*;

#[inline]
pub(crate) fn write_mip_view(handle: u64, view: View) {
    event_record(handle, view);
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor) fn event_record(handle: u64, view: View) {
    if handle == 0 {
        return;
    }
    let [i, generation] = words_for_ref(&view);
    let carried = Stage::carry(&view, i, generation);
    apart_from_makings(handle, || {
        crate::Graphics::TextureEvents::slot_writing(
            handle,
            (u64::from(generation) << 32) | u64::from(i),
        );
        write_words(handle, i, generation, Some(carried));
    });
    crate::Graphics::TextureEvents::slot_written(handle);
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor) fn apart_from_makings<R>(
    handle: u64,
    f: impl FnOnce() -> R,
) -> R {
    let Some((heap, index)) = shader_slot(handle) else {
        return f();
    };
    if let Some(host) = heap.host.get() {
        return match host {
            Some(host) => host.apart(index, f),
            None => f(),
        };
    }
    apart_from_makings_pending(heap, index, f)
}

#[cold]
#[inline(never)]
fn apart_from_makings_pending<R>(heap: &Heap, index: u32, f: impl FnOnce() -> R) -> R {
    let pending = heap.pending.lock().unwrap_or_else(|e| e.into_inner());
    match heap.host.get() {
        Some(Some(host)) => {
            drop(pending);
            host.apart(index, f)
        }
        _ => f(),
    }
}

pub(crate) extern "system" fn create_placed_uav(
    _: This,
    resource: *const [u32; 14],
    desc: *const [u32; 16],
    handle: u64,
) {
    let _zone = crate::Profiling::zone_fine!("views: the title creates a view");
    if let (Some(resource), Some(desc)) = (words(resource), words(desc)) {
        placed_record(handle, View::Placed(true, resource, desc));
    }
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor) fn placed_record(handle: u64, view: View) {
    if handle == 0 {
        return;
    }
    let [i, generation] = words_for_ref(&view);
    let carried = Stage::carry(&view, i, generation);
    write_words(handle, i, generation, Some(carried));
    remake_now(handle, Host::By::Write);
}

pub(crate) extern "system" fn create_sampler(_: This, desc: *const [u32; 13], handle: u64) {
    if let Some(desc) = words(desc) {
        record(handle, View::Sampler(desc));
    }
}

pub(crate) extern "system" fn create_sampler_x(_: This, desc: *const [u32; 27], handle: u64) {
    if let Some(desc) = words(desc) {
        record(handle, View::ConsoleSampler(desc));
    }
}

#[inline(always)]
unsafe fn copy_slot_nonoverlapping(src: *const u8, dst: *mut u8, step: u32) {
    // SAFETY: caller verifies non-overlapping valid descriptor slots of `step` bytes.
    unsafe {
        match step {
            32 => std::ptr::copy_nonoverlapping(src, dst, 32),
            16 => std::ptr::copy_nonoverlapping(src, dst, 16),
            128 => std::ptr::copy_nonoverlapping(src, dst, 128),
            other => std::ptr::copy_nonoverlapping(src, dst, other as usize),
        }
    }
}

#[inline]
fn copy_simple_inner(count: u32, dst: u64, src: u64, kind: u32, step_u32: u32) {
    if count == 0 || dst == 0 || src == 0 || step_u32 == 0 {
        return;
    }
    let step = u64::from(step_u32);
    let len = u64::from(count) * step;

    if dst != src {
        let non_overlapping = dst.saturating_add(len) <= src || src.saturating_add(len) <= dst;
        if non_overlapping {
            let mut offset = 0u64;
            for _ in 0..count {
                let _writing = writing(dst + offset);
                // SAFETY: non-overlapping descriptor slots owned by the title.
                unsafe {
                    copy_slot_nonoverlapping(
                        (src + offset) as *const u8,
                        (dst + offset) as *mut u8,
                        step_u32,
                    );
                }
                offset += step;
            }
        } else {
            let back = dst > src && dst < src + len;
            for k in 0..u64::from(count) {
                let at = (if back { u64::from(count) - 1 - k } else { k }) * step;
                let _writing = writing(dst + at);
                // SAFETY: both ranges are descriptor slots owned by the title.
                unsafe {
                    std::ptr::copy(
                        (src + at) as *const u8,
                        (dst + at) as *mut u8,
                        step_u32 as usize,
                    );
                }
            }
        }
    }

    match shader_heap_range(dst, dst + len) {
        ShaderRange::None => {}
        ShaderRange::Single(heap, base)
            if increment(heap.desc.kind) == Some(step_u32)
                && ((dst - heap.start) & (step - 1)) == 0
                && u64::from(base) + u64::from(count) <= u64::from(heap.desc.count) =>
        {
            mirror_write_range(heap, base, dst, count, step);
        }
        _ => {
            let mut offset = 0u64;
            for _ in 0..count {
                mirror(dst + offset, Host::By::Write);
                offset += step;
            }
        }
    }

    if kind == VIEWS_KIND {
        crate::Graphics::TableFill::written(dst, len);
    }
}

pub(crate) extern "system" fn copy_simple(_: This, count: u32, dst: u64, src: u64, kind: u32) {
    let _zone = crate::Profiling::zone_fine!("views: the title copies views");
    if let Some(step) = increment(kind) {
        copy_simple_inner(count, dst, src, kind, step);
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) extern "system" fn copy(
    _: This,
    dst_ranges: u32,
    dst_starts: *const u64,
    dst_sizes: *const u32,
    src_ranges: u32,
    src_starts: *const u64,
    src_sizes: *const u32,
    kind: u32,
) {
    let _zone = crate::Profiling::zone_fine!("views: the title copies views");
    let Some(step_u32) = increment(kind) else {
        return;
    };
    if dst_starts.is_null() || src_starts.is_null() || dst_ranges == 0 || src_ranges == 0 {
        return;
    }

    let step = u64::from(step_u32);
    let dst_count = dst_ranges as usize;
    let src_count = src_ranges as usize;
    let mut dst_idx = 0usize;
    let mut to = 0u64;
    let mut room = 0u32;

    for src_idx in 0..src_count {
        // SAFETY: caller provides `src_count` start handles and optional sizes.
        let (mut from, mut left) = unsafe {
            (
                *src_starts.add(src_idx),
                if src_sizes.is_null() {
                    1
                } else {
                    *src_sizes.add(src_idx)
                },
            )
        };
        while left > 0 {
            while room == 0 {
                if dst_idx >= dst_count {
                    return;
                }
                // SAFETY: caller provides `dst_count` start handles and optional sizes.
                unsafe {
                    to = *dst_starts.add(dst_idx);
                    room = if dst_sizes.is_null() {
                        1
                    } else {
                        *dst_sizes.add(dst_idx)
                    };
                }
                dst_idx += 1;
            }
            let n = left.min(room);
            copy_simple_inner(n, to, from, kind, step_u32);
            let bytes = u64::from(n) * step;
            to += bytes;
            from += bytes;
            room -= n;
            left -= n;
        }
    }
}

#[inline(always)]
pub(crate) fn rtv_record(handle: u64) -> Option<RtvRecord> {
    tagged_record(handle, RTV_TAG)
}

#[inline(always)]
pub(crate) fn dsv_record(handle: u64) -> Option<RtvRecord> {
    tagged_record(handle, DSV_TAG)
}

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor) fn tagged_record(
    handle: u64,
    tag: u32,
) -> Option<RtvRecord> {
    if handle == 0 {
        return None;
    }
    // SAFETY: `handle` points to a descriptor slot previously populated by `create_rtv`/`create_dsv`.
    let record = unsafe { (handle as *const RtvRecord).read_unaligned() };
    (record.tag == tag).then_some(record)
}

pub(crate) extern "system" fn create_heap(
    _: This,
    desc_ptr: *const HeapDesc,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    // SAFETY: caller passes an optional `HeapDesc` pointer; null returns `E_INVALIDARG`.
    let Some(&desc) = (unsafe { desc_ptr.as_ref() }) else {
        return E_INVALIDARG;
    };
    let Some(shift) = increment_shift(desc.kind) else {
        return E_INVALIDARG;
    };
    let size = u64::from(desc.count.max(1)) << shift;
    // SAFETY: read only as a placement hint immediately following `HeapDesc`.
    let placement = unsafe { desc_ptr.add(1).cast::<Placement>().read_unaligned() };

    let placed = placement.address != 0 && placement.size == size;
    tracing::debug!(?desc, placed, "descriptor heap: created");
    let (start, memory) = if placed {
        (placement.address, None)
    } else {
        match Memory::zeroed(size, 64) {
            Ok(memory) => (memory.address(), Some(memory)),
            Err(hr) => return hr,
        }
    };
    let visible = (desc.flags & SHADER_VISIBLE) != 0 && matches!(desc.kind, VIEWS_KIND | SAMPLERS);
    let heap = Box::new(Heap {
        object: Object::new(&FUNCTIONS),
        desc,
        start,
        memory,
        host: std::sync::OnceLock::new(),
        pending: Default::default(),
    });
    if visible {
        let at = std::ptr::from_ref::<Heap>(&heap) as usize;
        shader_heaps_change(|heaps| heaps.push((start, start + size, at)));
    }
    ComObjects::hand_out(DESCRIPTOR_HEAP, heap, iid, &HEAP_IIDS, out)
}

pub(in crate::Graphics::Resources::Descriptor) extern "system" fn query(
    this: This,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    let found = ComObjects::is(iid, &HEAP_IIDS).then_some(this);
    ComObjects::answer(DESCRIPTOR_HEAP, iid, found, out)
}

pub(in crate::Graphics::Resources::Descriptor) extern "system" fn release(this: This) -> u32 {
    ComObjects::release_boxed::<Heap>(this)
}

pub(in crate::Graphics::Resources::Descriptor) extern "system" fn desc(
    this: This,
    out: *mut HeapDesc,
) {
    if !out.is_null() {
        // SAFETY: verified non-null output pointer sized for `HeapDesc`.
        unsafe { out.write(heap(this).desc) };
    }
}

pub(in crate::Graphics::Resources::Descriptor) extern "system" fn start(this: This) -> u64 {
    heap(this).start
}

pub(in crate::Graphics::Resources::Descriptor) static FUNCTIONS: Table<24> = {
    let mut f = ComObjects::d3d12_object(ComObjects::missing_table::<DESCRIPTOR_HEAP, 24>());
    f[0] = query as *const ();
    f[2] = release as *const ();
    f[7] = ComObjects::parent_device as *const ();
    f[8] = desc as *const ();
    f[9] = start as *const ();
    f[10] = start as *const ();
    Table(f)
};
