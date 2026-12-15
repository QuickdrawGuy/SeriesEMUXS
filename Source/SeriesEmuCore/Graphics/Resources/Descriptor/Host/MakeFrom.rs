use super::*;

#[cold]
#[inline(never)]
fn warn_slot_past_end(index: u32, count: u32, for_draw: bool) {
    static HIGHEST: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    if HIGHEST.load(std::sync::atomic::Ordering::Relaxed) < index
        && HIGHEST.fetch_max(index, std::sync::atomic::Ordering::Relaxed) < index
    {
        tracing::warn!(
            index,
            count,
            for_draw,
            "host view heap: a title slot past its end, not made"
        );
    }
}

impl HostHeap {
    pub(in crate::Graphics::Resources::Descriptor::Host) fn make_from(
        &self,
        index: u32,
        handle: u64,
        by: By,
        again: bool,
    ) -> Option<View> {
        let _zone = crate::Profiling::zone_fine!("views: mirror a title slot");
        let for_draw = by == By::Draw;

        if index >= self.count {
            warn_slot_past_end(index, self.count, for_draw);
            return None;
        }
        let idx = index as usize;
        /*Read descriptor record and look up View outside the per-stripe mutex to eliminate nested lock contention across recording and streaming threads.*/
        let [tag, i, generation] = super::super::read_record::<3>(handle);
        let key = (u64::from(generation) << 32) | u64::from(i);
        let view = (tag == VIEW_TAG).then(|| view_at(i, generation)).flatten();

        let mut made = self.made_lock(index);

        let prev_made = made.get(idx);
        let current = if view.is_some() { key } else { 0 };
        if (again || prev_made != current)
            && crate::Graphics::TextureEvents::freed_held(handle, view.as_ref(), for_draw)
        {
            return view;
        }

        let Some(view) = view else {
            if prev_made != 0 {
                made.set(idx, 0);
                self.make_null(index);
                self.note_buffer(index, None);
                crate::Graphics::TextureEvents::not_shown(handle);
            } else if for_draw {
                self.note_buffer(index, None);
            } else {
                crate::Graphics::TextureEvents::not_held(handle);
            }
            return None;
        };

        if !again && prev_made == key {
            if !for_draw {
                crate::Graphics::TextureEvents::record_as_made(handle);
            }
        } else {
            let event = crate::Graphics::TextureEvents::takes(&view);
            let mut making = None;
            let mut judged = None;
            if event {
                match crate::Graphics::TextureEvents::hold(handle, key, &view, for_draw) {
                    crate::Graphics::TextureEvents::Hold::Keep => {
                        if again && prev_made == key {
                            made.set(idx, REMADE_AWAY);
                        }
                        return Some(view);
                    }
                    crate::Graphics::TextureEvents::Hold::Make(m, found) => {
                        making = m;
                        judged = Some(found);
                    }
                }
            } else if view.is_buffer() && prev_made == 0 {
                crate::Graphics::TextureEvents::not_held(handle);
            } else {
                crate::Graphics::TextureEvents::not_shown(handle);
            }
            self.note_buffer(index, Some(&view));

            let waiting = if for_draw {
                None
            } else {
                view.waiting_texture()
            };
            let waiting = waiting.filter(|&texture| {
                let object = texture as crate::Graphics::ComObjects::This;
                if !crate::Graphics::Resource::title_fills(object)
                    || !crate::Graphics::TextureEvents::object_told(object)
                {
                    return true;
                }
                if by == By::Drain {
                    super::super::stated_late(texture);
                }
                by == By::Drain
            });
            if let Some(texture) = waiting {
                super::super::wait_for(texture, handle);
                let object = texture as crate::Graphics::ComObjects::This;
                if by != By::Drain
                    && crate::Graphics::Resource::title_fills(object)
                    && crate::Graphics::TextureEvents::object_told(object)
                {
                    super::super::stated_late(texture);
                }
            }

            let later = !for_draw && (view.is_buffer() || waiting.is_some());
            made.set(idx, if later { 0 } else { key });

            let at = self.cpu(index);
            let kept = if later {
                None
            } else if let Some(title) = super::super::structure_address(&view) {
                crate::Graphics::RayTracing::show(handle, title, at).map(|k| (Some(k), 0))
            } else if let Some(found) = judged {
                let event = make_event_found(at, found.take());
                match (&event, making) {
                    (None, _) => {
                        made.set(idx, 0);
                        crate::Graphics::TextureEvents::unshown(handle);
                    }
                    (Some(_), Some(m)) => crate::Graphics::TextureEvents::slot_made(m),
                    (Some(_), None) => {}
                }
                event.map(|(kept, _)| (kept, 0))
            } else {
                make(&view, at)
            };

            if kept.is_none() && !self.sampler {
                null_for(&view, at);
            }

            let (kept_res, shift) = match kept {
                Some((res, shift)) => (res, shift),
                None => (None, 0),
            };
            self.set_shift(index, shift);
            self.keep(index, kept_res);
        }
        Some(view)
    }
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor::Host) fn srv_desc(
    words: &[u32; 10],
) -> D3D12_SHADER_RESOURCE_VIEW_DESC {
    let mut words = *words;
    words[0] = crate::Graphics::Resource::pc_format(words[0]);

    if words[1] == D3D12_SRV_DIMENSION_TEXTURECUBE.0 as u32 {
        words[1] = D3D12_SRV_DIMENSION_TEXTURECUBEARRAY.0 as u32;
        words[8] = words[6];
        words[6] = 0;
        words[7] = 1;
    }
    // SAFETY: 40-byte layout verified at compile time to match `D3D12_SHADER_RESOURCE_VIEW_DESC`.
    unsafe {
        std::ptr::from_ref(&words)
            .cast::<D3D12_SHADER_RESOURCE_VIEW_DESC>()
            .read_unaligned()
    }
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor::Host) fn uav_desc(
    words: &[u32; 10],
) -> D3D12_UNORDERED_ACCESS_VIEW_DESC {
    let mut words = *words;
    words[0] = crate::Graphics::Resource::pc_format(words[0]);
    // SAFETY: 40-byte layout verified at compile time to match `D3D12_UNORDERED_ACCESS_VIEW_DESC`.
    unsafe {
        std::ptr::from_ref(&words)
            .cast::<D3D12_UNORDERED_ACCESS_VIEW_DESC>()
            .read_unaligned()
    }
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor::Host) fn element_size(
    desc: &D3D12_SHADER_RESOURCE_VIEW_DESC,
) -> u64 {
    // SAFETY: caller invokes only on buffer SRVs.
    let buffer = unsafe { desc.Anonymous.Buffer };
    if buffer.StructureByteStride > 0 {
        u64::from(buffer.StructureByteStride)
    } else if (buffer.Flags.0 & D3D12_BUFFER_SRV_FLAG_RAW.0) != 0 {
        4
    } else {
        crate::Graphics::Resource::element(desc.Format.0 as u32).map_or(0, |(bytes, _)| bytes)
    }
}

#[inline]
pub(crate) fn buffer_range(view: &View) -> Option<(u64, u64)> {
    let (base, words): (u64, &[u32; 10]) = match view {
        View::Shader(r, Some(desc)) => (
            crate::Graphics::Resource::buffer_bytes(*r as crate::Graphics::ComObjects::This)?.0
                as u64,
            desc,
        ),
        View::Placed(false, resource, desc) if resource[0] == 1 => (
            u64::from(desc[10]) | (u64::from(desc[11]) << 32),
            desc[..10].try_into().ok()?,
        ),
        View::Unordered(r, _, Some(desc)) => {
            let base = crate::Graphics::Resource::buffer_bytes(
                *r as crate::Graphics::ComObjects::This,
            )?
            .0 as u64;
            return unordered_range(base, desc);
        }
        View::Placed(true, resource, desc) if resource[0] == 1 => {
            let base = u64::from(desc[10]) | (u64::from(desc[11]) << 32);
            return unordered_range(base, desc[..10].try_into().ok()?);
        }
        _ => return None,
    };
    let desc = srv_desc(words);
    let element = element_size(&desc);
    // SAFETY: buffer SRV union member.
    let buffer = unsafe { desc.Anonymous.Buffer };
    Some((
        base + buffer.FirstElement * element,
        u64::from(buffer.NumElements) * element,
    ))
}

#[inline]
fn buffer_extent_with_end(view: &View, read_end: Option<u64>) -> Option<(u64, u64)> {
    match view {
        View::Shader(r, Some(_)) | View::Unordered(r, _, Some(_)) => {
            let (data, len) = crate::Graphics::Resource::buffer_bytes(
                *r as crate::Graphics::ComObjects::This,
            )?;
            Some((data as u64, len))
        }
        View::Placed(_, resource, desc) if resource[0] == 1 => {
            let base = u64::from(desc[10]) | (u64::from(desc[11]) << 32);
            let width = u64::from(resource[4]) | (u64::from(resource[5]) << 32);
            let end = read_end.unwrap_or_else(|| {
                buffer_range(view).map_or(base.saturating_add(width), |(at, len)| {
                    at.saturating_add(len)
                })
            });
            Some((base, crate::Graphics::Shadow::view_extent(base, width, end)))
        }
        _ => None,
    }
}

#[inline]
pub(crate) fn buffer_extent(view: &View) -> Option<(u64, u64)> {
    buffer_extent_with_end(view, None)
}

#[inline]
pub(crate) fn buffer_copy(view: &View) -> Option<(crate::Graphics::Shadow::Found, u64, u64)> {
    buffer_copy_by(view).map(|(copy, _)| copy)
}

#[inline]
pub(crate) fn buffer_copy_by(
    view: &View,
) -> Option<((crate::Graphics::Shadow::Found, u64, u64), (u64, u64))> {
    buffer_copy_watched(view)?.0
}

#[allow(clippy::type_complexity)]
pub(crate) fn buffer_copy_watched(
    view: &View,
) -> Option<(
    Option<((crate::Graphics::Shadow::Found, u64, u64), (u64, u64))>,
    (u64, u64),
)> {
    let (address, len) = buffer_range(view)?;
    if len == 0 {
        return None;
    }
    let end = address.saturating_add(len);
    let extent = buffer_extent_with_end(view, Some(end));
    let watch = extent.map_or((address, end), |(base, width)| {
        (
            base.min(address),
            base.saturating_add(width.max(1)).max(end),
        )
    });
    if let Some((base, width)) = extent
        && address >= base
        && address - base < width.max(1)
        && let Some(shadow) = crate::Graphics::Shadow::found(base, width)
    {
        return Some((Some(((shadow, address, len), (base, width))), watch));
    }
    let found = crate::Graphics::Shadow::found(address, len)
        .map(|shadow| ((shadow, address, len), (address, len)));
    Some((found, watch))
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor::Host) fn unordered_range(
    base: u64,
    words: &[u32; 10],
) -> Option<(u64, u64)> {
    let desc = uav_desc(words);
    // SAFETY: buffer UAV union member.
    let buffer = unsafe { desc.Anonymous.Buffer };
    let element = if buffer.StructureByteStride > 0 {
        u64::from(buffer.StructureByteStride)
    } else if (buffer.Flags.0 & D3D12_BUFFER_UAV_FLAG_RAW.0) != 0 {
        4
    } else {
        crate::Graphics::Resource::element(desc.Format.0 as u32)?.0
    };
    Some((
        base + buffer.FirstElement * element,
        u64::from(buffer.NumElements) * element,
    ))
}

pub(in crate::Graphics::Resources::Descriptor) type Kept = Option<ID3D12Resource>;

#[inline]
pub(in crate::Graphics::Resources::Descriptor::Host) fn raw_window(
    offset: u64,
    first: u64,
    count: u32,
    element: u32,
) -> Option<(u64, u32, u32)> {
    if element == 0 {
        return None;
    }
    let start = first.checked_mul(u64::from(element))?.checked_add(offset)?;
    let bytes = u64::from(count) * u64::from(element);
    if ((start | bytes) & 3) != 0 {
        return None;
    }
    let shift = start & 15;
    let dwords = if bytes == 0 {
        0
    } else {
        u32::try_from((shift + bytes) >> 2).ok()?
    };
    Some(((start - shift) >> 2, dwords, shift as u32))
}

pub(crate) struct Shifts {
    pub(in crate::Graphics::Resources::Descriptor::Host) card: *mut u32,
    pub(in crate::Graphics::Resources::Descriptor::Host) held: Box<[std::sync::atomic::AtomicU8]>,
}

// SAFETY: mapping persists for the session; each slot dword has one writer at a time.
unsafe impl Send for Shifts {}
// SAFETY: as above.
unsafe impl Sync for Shifts {}

impl Shifts {
    pub(in crate::Graphics::Resources::Descriptor::Host) fn new(card: *mut u32) -> Self {
        let held = (0..crate::ShaderIr::Emit::SLOT_STRIDES_COUNT)
            .map(|_| std::sync::atomic::AtomicU8::new(0))
            .collect();
        Self { card, held }
    }
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor) fn write_shift(
    shifts: Option<&Shifts>,
    index: u32,
    shift: u32,
) {
    use std::sync::atomic::Ordering::Relaxed;
    let Some(shifts) = shifts else { return };
    let Some(held) = shifts.held.get(index as usize) else {
        return;
    };
    if u32::from(held.load(Relaxed)) == shift {
        return;
    }
    held.store(shift as u8, Relaxed);
    // SAFETY: within mapped shift buffer; single-dword volatile write.
    unsafe { shifts.card.add(index as usize).write_volatile(shift) };
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor::Host) fn buffer_view_ok(
    format: DXGI_FORMAT,
    first: u64,
    count: u32,
    stride: u32,
    raw: bool,
    width: u64,
) -> bool {
    use crate::Graphics::Resource::family;
    let f = format.0 as u32;
    let element = if raw {
        if format != DXGI_FORMAT_R32_TYPELESS || stride != 0 || (first & 3) != 0 {
            return false;
        }
        4
    } else if stride > 0 {
        if format != DXGI_FORMAT_UNKNOWN || stride > 2048 || (stride & 3) != 0 {
            return false;
        }
        u64::from(stride)
    } else {
        let typeless = family(f) == f && family(f + 1) == f;
        match crate::Graphics::Resource::element(f) {
            Some((bytes, 1)) if f != 0 && !typeless && bytes > 0 => bytes,
            _ => return false,
        }
    };
    count > 0
        && first
            .checked_add(u64::from(count))
            .and_then(|end| end.checked_mul(element))
            .is_some_and(|end| end <= width)
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor::Host) fn elements_inside(
    first: u64,
    count: u32,
    element: u64,
    width: u64,
) -> u32 {
    let room = (width / element.max(1)).saturating_sub(first);
    match u32::try_from(room) {
        Ok(0) | Err(_) => count,
        Ok(room) => count.min(room),
    }
}

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor::Host) fn left_null(
    _why: u8,
    _unordered: bool,
    _address: u64,
    _len: u64,
    _element: u64,
    _first: u64,
) {
}

pub(crate) mod BufferNull {
    pub(crate) const NO_COPY: u8 = 10;
    pub(crate) const OFF_ELEMENT: u8 = 11;
    pub(crate) const OFF_ELEMENT_NO_ALIAS: u8 = 12;
    pub(crate) const TYPELESS: u8 = 13;
    pub(crate) const NO_ELEMENTS: u8 = 14;
    pub(crate) const PAST_END: u8 = 15;
    pub(crate) const RAW_REFUSED: u8 = 16;
    pub(crate) const REFUSED: u8 = 17;
    pub(crate) const NOT_WRITABLE: u8 = 18;
}

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor::Host) fn null_buffer(_why: u8) {}

#[inline]
pub(in crate::Graphics::Resources::Descriptor::Host) fn refusal(
    format: DXGI_FORMAT,
    first: u64,
    count: u32,
    raw: bool,
    unit: u64,
    width: u64,
) -> u8 {
    use BufferNull as w;
    let f = format.0 as u32;
    if count == 0 {
        w::NO_ELEMENTS
    } else if first.saturating_mul(unit.max(1)) >= width {
        w::PAST_END
    } else if raw {
        w::RAW_REFUSED
    } else if f != 0
        && crate::Graphics::Resource::family(f) == f
        && crate::Graphics::Resource::family(f + 1) == f
    {
        w::TYPELESS
    } else {
        w::REFUSED
    }
}

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor::Host) fn typeless_as_float(
    format: DXGI_FORMAT,
) -> Option<DXGI_FORMAT> {
    Some(match format {
        DXGI_FORMAT_R32G32B32A32_TYPELESS => DXGI_FORMAT_R32G32B32A32_FLOAT,
        DXGI_FORMAT_R32G32B32_TYPELESS => DXGI_FORMAT_R32G32B32_FLOAT,
        DXGI_FORMAT_R32G32_TYPELESS => DXGI_FORMAT_R32G32_FLOAT,
        DXGI_FORMAT_R32_TYPELESS => DXGI_FORMAT_R32_FLOAT,
        _ => return None,
    })
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor::Host) fn buffer_srv(
    address: u64,
    len: u64,
    desc: D3D12_SHADER_RESOURCE_VIEW_DESC,
    at: D3D12_CPU_DESCRIPTOR_HANDLE,
) -> Option<(Kept, u32)> {
    let Some(shadow) = crate::Graphics::Shadow::found(address, len) else {
        null_buffer(BufferNull::NO_COPY);
        return None;
    };
    let (on_grid, shift) = buffer_srv_on(&shadow, address, len, desc, at)?;
    Some((
        Some(on_grid.unwrap_or_else(|| shadow.buffer.clone())),
        shift,
    ))
}

pub(in crate::Graphics::Resources::Descriptor) enum NotFed {
    Typed,
    Outside,
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor) fn fed_bytes(
    resource: &[u32; 14],
    desc: &[u32; 16],
) -> Result<(u64, u32), NotFed> {
    let words: &[u32; 10] = desc[..10].try_into().unwrap_or(&[0; 10]);
    let desc_host = srv_desc(words);
    // SAFETY: buffer SRV union member.
    let b = unsafe { desc_host.Anonymous.Buffer };

    let raw = desc_host.Format == DXGI_FORMAT_R32_TYPELESS
        && (b.Flags.0 & D3D12_BUFFER_SRV_FLAG_RAW.0) != 0;
    let structured = desc_host.Format == DXGI_FORMAT_UNKNOWN && b.StructureByteStride > 0;
    if !raw && !structured {
        return Err(NotFed::Typed);
    }
    let base = u64::from(desc[10]) | (u64::from(desc[11]) << 32);
    let width = u64::from(resource[4]) | (u64::from(resource[5]) << 32);
    let element = element_size(&desc_host);
    let read = base
        .checked_add(b.FirstElement.saturating_mul(element))
        .unwrap_or(u64::MAX);
    let bytes = u64::from(b.NumElements) * element;
    match u32::try_from(bytes) {
        Ok(len)
            if len > 0
                && crate::Graphics::HeapFeed::copy_holding(base, width.max(1)).is_some()
                && crate::Graphics::HeapFeed::holds(read, bytes) =>
        {
            Ok((read, len))
        }
        _ => Err(NotFed::Outside),
    }
}
