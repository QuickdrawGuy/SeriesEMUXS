use super::*;

pub fn issued(handle: u64) {
    let trim = with_mips(|m| {
        if let Err(kind) = mip_record(m, handle).map(|_| ()) {
            premise(kind, || format!("issued({handle:#x})"));
            return false;
        }
        let Ok(r) = record_in(&mut m.slots, handle) else {
            return false;
        };
        match r.changes.iter_mut().rev().find(|c| !c.issued) {
            Some(c) => c.issued = true,
            None => {
                premise(NO_CHANGE, || {
                    format!("issued({handle:#x}) with no change open")
                });
                return false;
            }
        }
        advance(&mut m.store, handle, r)
    });
    if trim {
        trim_store();
    }
}

pub fn reads_pending(handle: u64) -> bool {
    with_mips(|m| match mip_record(m, handle) {
        Ok(r) => r.changes.iter().any(|c| c.open > 0),
        Err(kind) => {
            premise(kind, || format!("reads_pending({handle:#x})"));
            false
        }
    })
}

pub fn release(handle: u64) {
    let trim = with_mips(|m| {
        let pending = match mip_record(m, handle) {
            Ok(r) => r.changes.iter().any(|c| c.open > 0),
            Err(kind) => {
                premise(kind, || format!("release({handle:#x})"));
                return false;
            }
        };
        if pending {
            premise(UNLANDED, || {
                format!(
                    "handle {handle:#x} released with reads still to land (dropped as they land)"
                )
            });
        }
        add(RELEASED, 1);
        let trim = if let Ok(r) = record_in(&mut m.slots, handle) {
            let_go(&mut m.store, r)
        } else {
            false
        };
        free(m, handle);
        trim
    });
    if trim {
        trim_store();
    }
}

pub(in crate::Graphics::Resources::Mips) fn let_go(store: &mut Store, r: &Record) -> bool {
    let mut trim = false;
    for c in r.changes.iter().filter(|c| c.found) {
        if let (Some(name), Some(hosted)) = (c.name, &c.hosted) {
            trim |= store.release(name, hosted);
        }
    }
    if let (Some(name), Some((_, _, hosted))) = (r.shown_name, &r.shown) {
        trim |= store.release(name, hosted);
    }
    trim
}

pub unsafe extern "system" fn view(
    resource: *const [u32; 14],
    desc: *const [u32; 16],
    slot: u64,
) {
    if resource.is_null() || desc.is_null() {
        premise(UNKNOWN, || "a view of a handle with no description".into());
        return;
    }
    // SAFETY: caller provides valid descriptor descriptions.
    let (resource, desc) = unsafe { (resource.read_unaligned(), desc.read_unaligned()) };
    view_of(&resource, &desc, slot, false);
}

pub(crate) fn view_of(resource: &[u32; 14], desc: &[u32; 16], slot: u64, via_device: bool) {
    let _zone = crate::Profiling::zone_fine!("mips: a view of a handle");
    let handle = u64::from(desc[10]) | (u64::from(desc[11]) << 32);
    add(if via_device { VIEWS_DEVICE } else { VIEWS }, 1);
    let first = crate::Graphics::Resource::first_mip(desc);
    let key = crate::Graphics::Resource::placed_desc_key(resource);
    with_mips(|m| match record(m, handle) {
        Err(kind) => premise(kind, || format!("a view of {handle:#x} at slot {slot:#x}")),
        Ok(r) => {
            if key != r.key {
                let (texinfo, class) = (r.range.texinfo, r.range.class);
                premise(OTHER_DESC, || {
                    format!(
                        "a view of handle {handle:#x} (texinfo {texinfo:#x}, class {class:#x}) with description \
                         {resource:x?}, not the handle's {:x?}",
                        r.key
                    )
                });
            }
            if let Some((shown, ..)) = r.shown
                && first < shown
                && r.changes.iter().any(|c| c.first <= first)
            {
                premise(UNLANDED, || {
                    format!(
                        "a view of handle {handle:#x} from level {first}, whose reads have not all landed (shown from {shown})"
                    )
                });
            }
        }
    });
    if slot != 0 {
        crate::Graphics::Descriptor::write_mip_view(slot, View::Placed(false, *resource, *desc));
    }
}

pub enum Destination {
    Title,
    Buffer(Hold),
    Refused,
}

#[inline]
pub fn destination(at: usize, len: usize) -> Destination {
    if is_handle(at as u64) {
        premise(OUTSIDE, || {
            format!("a read names {at:#x}+{len:#x}: a handle, as its destination")
        });
        return Destination::Refused;
    }
    if BUFFERS.load(Relaxed) == 0 {
        return Destination::Title;
    }
    let end = at.saturating_add(len);
    let found = with_mips(|m| {
        let before = m
            .buffers
            .range(..=at)
            .next_back()
            .filter(|&(&a, b)| a + b.memory.len > at);
        let after = m.buffers.range(at..end).next().filter(|&(&a, _)| a > at);
        match (before, after) {
            (Some((&a, b)), None) if end <= a + b.memory.len => Some(Destination::Buffer(Hold {
                memory: Arc::clone(&b.memory),
                from: at - a,
                len,
            })),
            (None, None) => Some(Destination::Title),
            _ => None,
        }
    });
    found.unwrap_or_else(|| {
        premise(OUTSIDE, || {
            format!("a read into {at:#x}+{len:#x} runs past a mip handle's buffer")
        });
        Destination::Refused
    })
}

pub(in crate::Graphics::Resources::Mips) fn cover(
    landed: &mut BTreeMap<usize, usize>,
    from: usize,
    to: usize,
) -> (usize, bool) {
    const INLINE: usize = 8;
    let mut stack = [(0usize, 0usize); INLINE];
    let mut stack_len = 0usize;
    let mut heap: Vec<(usize, usize)> = Vec::new();

    for (&s, &e) in landed.range(..=to).rev() {
        if e < from {
            break;
        }
        if heap.is_empty() && stack_len < INLINE {
            stack[stack_len] = (s, e);
            stack_len += 1;
        } else {
            if heap.is_empty() {
                heap.reserve(INLINE * 2);
                heap.extend_from_slice(&stack[..stack_len]);
            }
            heap.push((s, e));
        }
    }

    let joined: &[(usize, usize)] = if heap.is_empty() {
        &stack[..stack_len]
    } else {
        &heap
    };

    let (mut start, mut end, mut before, mut twice) = (from, to, 0usize, false);
    for &(s, e) in joined {
        landed.remove(&s);
        twice |= s < to && e > from;
        before += e - s;
        start = start.min(s);
        end = end.max(e);
    }
    landed.insert(start, end);
    (end - start - before, twice)
}

pub fn landed(into: Destination, ok: bool) {
    let Destination::Buffer(hold) = into else {
        return;
    };
    if hold.len == 0 {
        return;
    }

    enum Work {
        Change {
            id: u64,
            shape: Arc<Shape>,
            hosted: Arc<Hosted>,
            new: (u32, u32),
            cpu: bool,
            image: Image,
            origin: (Kind, bool),
        },
        Check(Box<Check>, Image),
    }
    type Image = Option<(Option<crate::Codecs::Texture::Layout>, u32)>;
    let mut trim = false;
    let complete = with_mips(|m| {
        let start = hold.memory.at as usize;
        let (from, len) = (hold.from, hold.len);
        let Some(b) = m.buffers.get_mut(&start) else {
            premise(OUTSIDE, || {
                format!(
                    "a request of {len:#x} bytes at {from:#x} of a buffer at {start:#x} landed after all its bytes had"
                )
            });
            return None;
        };
        let size = b.memory.len;
        if from + len > size {
            let handle = b.handle;
            premise(OUTSIDE, || {
                format!(
                    "a request of {len:#x} bytes at {from:#x} of handle {handle:#x}'s buffer of {size:#x} runs past it"
                )
            });
            return None;
        }
        let (added, twice) = cover(&mut b.landed, from, from + len);
        b.covered += added;
        b.failed |= !ok;
        if twice {
            let handle = b.handle;
            premise(OUTSIDE, || {
                format!(
                    "a request of {len:#x} bytes at {from:#x} of handle {handle:#x}'s buffer of {size:#x} brings bytes \
                     that had landed (requests that overlap): counted once"
                )
            });
        }
        if b.covered < size {
            return None;
        }
        let mut b = m.buffers.remove(&start)?;
        BUFFERS.fetch_sub(1, Relaxed);
        let handle = b.handle;
        if b.failed {
            premise(UNLANDED, || {
                format!(
                    "a read into handle {handle:#x}'s buffer failed: its levels are not uploaded"
                )
            });
        }

        if let Some(check) = b.check.take() {
            if b.failed {
                return None;
            }
            let image = (check.shifted && check.first > 0)
                .then(|| (shifted_layout(&check.key, check.first), check.first));
            return Some((b, Work::Check(check, image)));
        }
        let Ok(r) = record_in(&mut m.slots, handle) else {
            return None;
        };
        let id = b.change?;
        let cpu = r.range.cpu_read;
        let origin = (r.range.kind, r.range.shifted);
        let c = r.changes.iter_mut().find(|c| c.id == id)?;
        c.read_failed |= b.failed;
        if let (Some(shape), Some(hosted), false) =
            (c.shape.as_ref(), c.hosted.as_ref(), c.read_failed)
        {
            let shape = Arc::clone(shape);
            let hosted = Arc::clone(hosted);
            let image = (r.range.shifted && c.first > 0)
                .then(|| (shifted_layout(&r.key, c.first), c.first));
            return Some((
                b,
                Work::Change {
                    id,
                    shape,
                    hosted,
                    new: c.new,
                    cpu,
                    image,
                    origin,
                },
            ));
        }

        c.open -= 1;
        trim = advance(&mut m.store, handle, r);
        None
    });
    if trim {
        trim_store();
    }
    let Some((b, work)) = complete else { return };
    let handle = b.handle;
    let shifted_image = |image: Image| match image {
        Some((Some(layout), first)) => Some((layout, first)),
        Some((None, first)) => {
            premise(PLACE, || {
                format!(
                    "the layout library knows no console layout of handle {handle:#x}'s description shifted to level \
                     {first}: its read is detiled by the full one"
                )
            });
            None
        }
        None => None,
    };
    // SAFETY: all bytes of `b.memory` have landed.
    let bytes = unsafe { b.memory.bytes() };
    let (id, d, shape, new, origin) = match work {
        Work::Check(check, image) => {
            let image = shifted_image(image);
            let d = detile(
                &check.shape,
                &check.hosted,
                check.new,
                b.offset,
                bytes,
                false,
                image.as_ref(),
                DETILED_BYTES,
                true,
            );
            compare(&check, handle, &d.hashes);
            return;
        }
        Work::Change {
            id,
            shape,
            hosted,
            new,
            cpu,
            image,
            origin,
        } => {
            let image = shifted_image(image);
            let d = detile(
                &shape,
                &hosted,
                new,
                b.offset,
                bytes,
                cpu,
                image.as_ref(),
                DETILED_BYTES,
                kept_check(),
            );
            (id, d, shape, new, origin)
        }
    };
    if d.misplaced {
        let (offset, size) = (b.offset, b.memory.len);
        premise(PLACE, || {
            format!(
                "a read {offset:#x}+{size:#x} of handle {handle:#x} does not hold whole the levels {}..{} it brings where \
                 the layout puts them (size {:#x}, slice size {:#x}, {} slices, {:?}, thick {}, {} samples): what it \
                 does not hold whole is not uploaded",
                new.0,
                new.1,
                shape.layout().size,
                shape.layout().slice_size,
                shape.layout().slices,
                shape.layout().desc.dimension,
                shape.layout().thick,
                shape.layout().desc.samples,
            )
        });
    }

    drop(b);
    let trim = with_mips(|m| {
        let Ok(r) = record_in(&mut m.slots, handle) else {
            return false;
        };
        let Some(c) = r.changes.iter_mut().find(|c| c.id == id) else {
            return false;
        };

        if !c.read_failed
            && let Some(upload) = d.upload
        {
            queue([upload]);
            c.cpu_slices.extend(d.cpu);
            c.done.extend(d.done);
            c.hashes.extend(
                d.hashes
                    .into_iter()
                    .map(|(piece, hash)| (piece, (hash, origin.0, origin.1))),
            );
        }
        c.open -= 1;
        advance(&mut m.store, handle, r)
    });
    if trim {
        trim_store();
    }
}

pub(in crate::Graphics::Resources::Mips) const PLACEMENT: u64 = 512;

pub(in crate::Graphics::Resources::Mips) struct Detiled {
    pub(in crate::Graphics::Resources::Mips) upload: Option<Op>,
    pub(in crate::Graphics::Resources::Mips) base: *const u8,
    pub(in crate::Graphics::Resources::Mips) done: Vec<(u32, u32)>,
    pub(in crate::Graphics::Resources::Mips) misplaced: bool,
    pub(in crate::Graphics::Resources::Mips) cpu: Vec<(u32, Vec<u8>)>,
    pub(in crate::Graphics::Resources::Mips) hashes: Vec<((u32, u32), u64)>,
}

pub(in crate::Graphics::Resources::Mips) unsafe fn piece_hash(
    data: *const u8,
    f: &D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
    rows: u32,
    row_bytes: u64,
) -> u64 {
    let mut h = blake3::Hasher::new();
    let (rows, pitch, row_bytes) = (
        rows as usize,
        f.Footprint.RowPitch as usize,
        row_bytes as usize,
    );
    let total_rows = f.Footprint.Depth as usize * rows;
    let base = f.Offset as usize;
    if pitch == row_bytes {
        // SAFETY: contiguous footprint rows within upload buffer.
        h.update(unsafe { std::slice::from_raw_parts(data.add(base), total_rows * row_bytes) });
    } else {
        for row in 0..total_rows {
            // SAFETY: caller guarantees valid footprint rows.
            h.update(unsafe { std::slice::from_raw_parts(data.add(base + row * pitch), row_bytes) });
        }
    }
    let bytes = h.finalize();
    u64::from_le_bytes(bytes.as_bytes()[..8].try_into().expect("eight bytes"))
}

#[inline]
pub(in crate::Graphics::Resources::Mips) fn shifted_layout(
    key: &[u32; 14],
    first: u32,
) -> Option<crate::Codecs::Texture::Layout> {
    let mut k = *key;
    let width = ((u64::from(k[5]) << 32) | u64::from(k[4])) >> (first & 0x3F);
    k[4] = width as u32;
    k[5] = (width >> 32) as u32;
    k[6] >>= first & 0x1F;
    let levels = ((k[7] >> 16) as u16).wrapping_sub(first as u16);
    k[7] = (k[7] & 0xFFFF) | (u32::from(levels) << 16);
    crate::Graphics::Resource::placed_layout(&k)
}

#[inline(always)]
pub(in crate::Graphics::Resources::Mips) fn place(
    layout: &crate::Codecs::Texture::Layout,
    level: u32,
    slice: u32,
) -> (u64, u64) {
    let m = &layout.mips[level as usize];
    let start = u64::from(slice) * layout.slice_size + m.offset;
    let extent = match m.tail {
        Some(_) => layout.alignment,
        None => u64::from(m.pitch) * u64::from(m.rows) * u64::from(layout.desc.element_bytes),
    };
    (start, start + extent)
}

#[inline(always)]
pub(in crate::Graphics::Resources::Mips) fn subresource(
    shape: &Shape,
    hosted: &Hosted,
    level: u32,
    slice: u32,
) -> Option<u32> {
    let (base, held) = shape.levels();
    if level < held.max(base) {
        return None;
    }
    let d = hosted.desc();
    let mips = u32::from(d.MipLevels).max(1);
    let slices = if d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D {
        1
    } else {
        u32::from(d.DepthOrArraySize).max(1)
    };
    (level - base < mips && slice < slices).then_some(slice * mips + level - base)
}

#[inline]
pub(in crate::Graphics::Resources::Mips) fn footprint(
    d: &D3D12_RESOURCE_DESC,
    sub: u32,
) -> Option<(D3D12_PLACED_SUBRESOURCE_FOOTPRINT, u32, u64, u64)> {
    let host = crate::Graphics::Host::host()?;
    let mut footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
    let (mut rows, mut row_bytes, mut bytes) = (0u32, 0u64, 0u64);
    // SAFETY: valid outputs for one subresource.
    unsafe {
        host.device.GetCopyableFootprints(
            d,
            sub,
            1,
            0,
            Some(&mut footprint),
            Some(&mut rows),
            Some(&mut row_bytes),
            Some(&mut bytes),
        );
    }
    (bytes != u64::MAX && bytes > 0).then_some((footprint, rows, row_bytes, bytes))
}

pub(in crate::Graphics::Resources::Mips) fn relocated(
    layout: &crate::Codecs::Texture::Layout,
    slice: u32,
    offset: u64,
    len: u64,
    pieces: &[(u32, u32)],
    shift: u32,
) -> crate::Codecs::Texture::Layout {
    let mut r = layout.clone();
    r.slices = 1;
    r.slice_size = len;
    r.size = len;
    for (level, m) in r.mips.iter_mut().enumerate() {
        m.offset = if pieces.contains(&(level as u32 + shift, slice)) {
            place(layout, level as u32, slice).0 - offset
        } else {
            0
        };
    }
    r
}
