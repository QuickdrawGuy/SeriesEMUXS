use super::*;

#[allow(clippy::too_many_arguments)]
pub(in crate::Graphics::Resources::Mips) fn detile(
    shape: &Shape,
    hosted: &Arc<Hosted>,
    new: (u32, u32),
    offset: u64,
    bytes: &[u8],
    cpu: bool,
    image: Option<&(crate::Codecs::Texture::Layout, u32)>,
    count: usize,
    hashes: bool,
) -> Detiled {
    let _zone = crate::Profiling::zone!("mips: detile a read");
    let mut d = Detiled {
        upload: None,
        base: std::ptr::null(),
        done: Vec::new(),
        misplaced: false,
        cpu: Vec::new(),
        hashes: Vec::new(),
    };
    let (layout, shift) = match image {
        Some((layout, shift)) => (layout, *shift),
        None => (shape.layout(), 0),
    };
    let three_d = layout.desc.dimension == crate::Codecs::Texture::Dimension::Tex3d;
    let len = bytes.len() as u64;
    let end = offset + len;
    let whole = offset == 0 && len >= layout.size;
    if !whole && (layout.thick || three_d || layout.desc.samples != 1) {
        d.misplaced = true;
        return d;
    }
    let slices = if three_d { 1 } else { layout.slices };
    let mut pieces = Vec::new();
    for level in new.0.max(shift)..new.1.min(layout.desc.mips + shift) {
        for slice in 0..slices {
            if whole {
                pieces.push((level, slice));
                continue;
            }
            let (a, b) = place(layout, level - shift, slice);
            if a >= offset && b <= end {
                pieces.push((level, slice));
            } else if a < end && b > offset {
                d.misplaced = true;
            }
        }
    }
    if pieces.is_empty() {
        d.misplaced = true;
        return d;
    }

    let mut parts = Vec::with_capacity(pieces.len());
    let mut total = 0u64;
    for &(level, slice) in &pieces {
        let Some(sub) = subresource(shape, hosted, level, slice) else {
            d.misplaced = true;
            continue;
        };
        let Some((mut f, rows, row_bytes, n)) = footprint(hosted.desc(), sub) else {
            d.misplaced = true;
            continue;
        };
        total = total.next_multiple_of(PLACEMENT);
        f.Offset = total;
        total += n;
        parts.push((level, slice, sub, f, rows, row_bytes));
    }
    if parts.is_empty() {
        return d;
    }
    let Some((buffer, at, data)) = crate::Graphics::TextureEvents::upload_memory(total) else {
        add(NO_UPLOAD, 1);
        return d;
    };
    let mut copies = Vec::with_capacity(parts.len());
    let slices: BTreeSet<u32> = parts.iter().map(|p| p.1).collect();
    for slice in slices {
        let (r, in_layout) = if whole {
            (layout.clone(), slice)
        } else {
            (relocated(layout, slice, offset, len, &pieces, shift), 0)
        };
        let these: Vec<&(u32, u32, u32, D3D12_PLACED_SUBRESOURCE_FOOTPRINT, u32, u64)> =
            parts.iter().filter(|p| p.1 == slice).collect();
        let detile_parts: Vec<crate::Graphics::Texture::Part> = these
            .iter()
            .map(
                |&&(mip, _, _, footprint, rows, _)| crate::Graphics::Texture::Part {
                    mip: mip - shift,
                    slice: in_layout,
                    footprint,
                    rows,
                },
            )
            .collect();
        if !crate::Graphics::Texture::detile_into(&r, bytes, data, &detile_parts) {
            add(NOT_DETILED, 1);
            continue;
        }
        for &&(level, slice, sub, f, rows, row_bytes) in &these {
            d.done.push((level, slice));
            if hashes {
                // SAFETY: the upload memory holds the footprint, written by

                d.hashes.push(((level, slice), unsafe {
                    piece_hash(data, &f, rows, row_bytes)
                }));
            }
            add(
                count,
                u64::from(f.Footprint.RowPitch) * u64::from(rows) * u64::from(f.Footprint.Depth),
            );
            let mut f = f;
            f.Offset += at;
            copies.push((sub, f));
        }

        if cpu && these.iter().any(|p| p.0 == 0) {
            let m = &layout.mips[0];
            let row_bytes = m.width as usize * layout.desc.element_bytes as usize;
            let mut image = vec![0u8; row_bytes * m.height as usize];
            let slice_bytes = image.len();
            if r.detile(bytes, 0, in_layout, &mut image, row_bytes, slice_bytes)
                .is_ok()
            {
                d.cpu.push((slice, image));
            }
        }
    }
    if !copies.is_empty() {
        d.upload = Some(Op::Upload {
            into: hosted.clone(),
            buffer,
            copies,
        });
        d.base = data.wrapping_sub(at as usize).cast_const();
    }
    d
}

pub(in crate::Graphics::Resources::Mips) fn cpu_image_of(slices: BTreeMap<u32, Vec<u8>>, shape: &Shape) -> Option<CpuImage> {
    let layout = shape.layout();
    if (slices.len() as u32) < layout.slices {
        return None;
    }
    let m = layout.mips.first()?;
    let bytes: Vec<u8> = slices.into_values().flatten().collect();
    Some(CpuImage {
        bytes: bytes.into(),
        width: layout.desc.width,
        height: layout.desc.height,
        depth: layout.slices,
        row_bytes: m.width * layout.desc.element_bytes,
        rows: m.height,
    })
}

pub(in crate::Graphics::Resources::Mips) fn advance(store: &mut Store, handle: u64, r: &mut Record) -> bool {
    let mut trim = false;
    while r.changes.front().is_some_and(|c| c.issued && c.open == 0) {
        let Some(c) = r.changes.pop_front() else {
            break;
        };
        trim |= complete(store, handle, r, c);
    }
    trim
}

pub(in crate::Graphics::Resources::Mips) fn complete(store: &mut Store, handle: u64, r: &mut Record, c: Change) -> bool {
    if c.read_failed {
        return false;
    }
    let (Some(shape), Some(hosted)) = (c.shape, c.hosted) else {
        return false;
    };
    if c.found {
        let Some(name) = c.name else { return false };

        if r.shown
            .as_ref()
            .is_some_and(|(_, _, h)| Arc::ptr_eq(h, &hosted))
        {
            return store.release(name, &hosted);
        }
        exchange(
            handle,
            r,
            c.first,
            shape.clone(),
            hosted.clone(),
            Vec::new(),
        );
        let trim = if let (Some(old_name), Some((_, _, old))) = (r.shown_name, &r.shown) {
            store.release(old_name, old)
        } else {
            false
        };
        r.shown = Some((c.first, shape, hosted));
        (r.shown_name, r.shown_hashes) = (Some(name), c.found_hashes);
        return trim;
    }
    let layout = shape.layout();
    if c.first >= layout.desc.mips {
        premise(PLACE, || {
            format!(
                "handle {handle:#x}: first level {} is outside its texture",
                c.first
            )
        });
        return false;
    }
    let slices = if layout.desc.dimension == crate::Codecs::Texture::Dimension::Tex3d {
        1
    } else {
        layout.slices
    };
    let missing = (c.new.0..c.new.1.min(layout.desc.mips))
        .flat_map(|level| (0..slices).map(move |slice| (level, slice)))
        .filter(|p| !c.done.contains(p))
        .count();
    if missing > 0 {
        premise(PLACE, || {
            format!(
                "handle {handle:#x}: {missing} of the (level, slice) pieces of levels {}..{} it brings were in no read \
                 whole: not uploaded",
                c.new.0, c.new.1
            )
        });
        return false;
    }

    if c.new.0 == c.new.1
        && r.shown
            .as_ref()
            .is_some_and(|(first, ..)| *first == c.first)
    {
        return false;
    }

    let mut hashes = c.hashes;
    let mut ops = Vec::new();
    let mut copied_bytes = 0;
    let kept = c.new.1..layout.desc.mips;
    if !kept.is_empty() {
        let Some((_, old_shape, old)) = &r.shown else {
            premise(PLACE, || {
                format!(
                    "handle {handle:#x}: no complete texture supplies inherited levels {kept:?}"
                )
            });
            return false;
        };
        let mut subresources = Vec::new();
        for level in kept {
            for slice in 0..slices {
                let (Some(from), Some(to)) = (
                    subresource(old_shape, old, level, slice),
                    subresource(&shape, &hosted, level, slice),
                ) else {
                    premise(PLACE, || {
                        format!(
                            "handle {handle:#x}: cannot copy inherited level {level} slice {slice}"
                        )
                    });
                    return false;
                };
                subresources.push((from, to));
                copied_bytes += footprint(hosted.desc(), to).map_or(0, |f| f.3);
                if let Some(&h) = r.shown_hashes.as_ref().and_then(|h| h.get(&(level, slice))) {
                    hashes.insert((level, slice), h);
                }
            }
        }
        ops.push(Op::Copy {
            from: old.clone(),
            into: hosted.clone(),
            subresources,
        });
    }

    if hosted.texture(Maker::Thread).is_none() {
        return false;
    }
    if let [Op::Copy { subresources, .. }] = ops.as_slice() {
        add(CARD_COPIES, subresources.len() as u64);
        add(CARD_BYTES, copied_bytes);
    }
    exchange(handle, r, c.first, shape.clone(), hosted.clone(), ops);
    let hashes = kept_check().then(|| Arc::new(hashes));
    let indexed = match c.name {
        Some(name) => store
            .enter(name, r.key, &hosted, hashes.clone())
            .then_some(name),
        _ => None,
    };
    let trim = if let (Some(old_name), Some((_, _, old))) = (r.shown_name, &r.shown) {
        store.release(old_name, old)
    } else {
        false
    };
    if r.range.cpu_read && r.cpu_image.is_none() {
        r.cpu_image = cpu_image_of(c.cpu_slices, &shape);
    }
    r.shown = Some((c.first, shape, hosted));
    (r.shown_name, r.shown_hashes) = (indexed, hashes);
    trim
}

pub(in crate::Graphics::Resources::Mips) fn exchange(
    handle: u64,
    r: &Record,
    first: u32,
    shape: Arc<Shape>,
    hosted: Arc<Hosted>,
    mut ops: Vec<Op>,
) {
    ops.push(Op::Shows {
        handle,
        hosted: hosted.clone(),
    });
    add(EXCHANGED, 1);
    let mip_id = MipIdentity::of_range(&r.range);
    let mut queued = OPS.lock().unwrap_or_else(|e| e.into_inner());
    crate::Graphics::TextureEvents::handle_shows(handle, r.key, first, shape, hosted, mip_id);
    queued.extend(ops);
}

#[derive(Clone, Debug)]
pub struct CpuImage {
    pub bytes: std::sync::Arc<[u8]>,

    pub width: u32,
    pub height: u32,
    pub depth: u32,

    pub row_bytes: u32,
    pub rows: u32,
}

pub fn cpu_image(handle: u64) -> Option<CpuImage> {
    with_mips(|m| match mip_record(m, handle) {
        Ok(r) => r.cpu_image.clone(),
        Err(kind) => {
            premise(kind, || format!("cpu_image({handle:#x})"));
            None
        }
    })
}

pub(in crate::Graphics::Resources::Mips) const GOING_FRAMES: u64 = 3;

pub(in crate::Graphics::Resources::Mips) struct Stored {
    pub(in crate::Graphics::Resources::Mips) hosted: Arc<Hosted>,

    pub(in crate::Graphics::Resources::Mips) key: [u32; 14],

    pub(in crate::Graphics::Resources::Mips) users: u32,
    pub(in crate::Graphics::Resources::Mips) since: u64,
    pub(in crate::Graphics::Resources::Mips) bytes: u64,

    pub(in crate::Graphics::Resources::Mips) hashes: Option<Arc<Hashes>>,
}

#[derive(Default)]
pub(in crate::Graphics::Resources::Mips) struct Store {
    pub(in crate::Graphics::Resources::Mips) by_name: HashMap<Name, Stored>,

    pub(in crate::Graphics::Resources::Mips) kept: BTreeMap<u64, Name>,
    pub(in crate::Graphics::Resources::Mips) tick: u64,
    pub(in crate::Graphics::Resources::Mips) kept_bytes: u64,

    pub(in crate::Graphics::Resources::Mips) going: VecDeque<(u64, u64, u64)>,

    pub(in crate::Graphics::Resources::Mips) looked: u64,
}

impl Store {
    pub(in crate::Graphics::Resources::Mips) fn find(
        &mut self,
        name: Name,
        key: &[u32; 14],
        texinfo: usize,
    ) -> Option<(Arc<Hosted>, Option<Arc<Hashes>>)> {
        let Some(s) = self.by_name.get_mut(&name) else {
            add(NOT_FOUND, 1);
            return None;
        };
        if s.key != *key {
            let other = s.key;
            premise(KEPT_OTHER_DESC, || {
                format!(
                    "{name:?} (texinfo {texinfo:#x}) asked for with description {key:x?}; the store's is of {other:x?}"
                )
            });
            add(NOT_FOUND, 1);
            return None;
        }
        if s.hosted.unmade() {
            add(NOT_FOUND, 1);
            return None;
        }
        if s.users == 0 {
            self.kept.remove(&s.since);
            self.kept_bytes = self.kept_bytes.saturating_sub(s.bytes);
            add(FROM_KEPT, 1);
        } else {
            add(FROM_SHOWN, 1);
        }
        s.users += 1;
        Some((s.hosted.clone(), s.hashes.clone()))
    }

    pub(in crate::Graphics::Resources::Mips) fn enter(
        &mut self,
        name: Name,
        key: [u32; 14],
        hosted: &Arc<Hosted>,
        hashes: Option<Arc<Hashes>>,
    ) -> bool {
        if let Some(s) = self.by_name.get(&name) {
            if s.users > 0 {
                add(NOT_INDEXED, 1);
                return false;
            }
            self.kept.remove(&s.since);
            self.kept_bytes = self.kept_bytes.saturating_sub(s.bytes);
            add(SUPERSEDED, 1);
        }
        self.by_name.insert(
            name,
            Stored {
                hosted: hosted.clone(),
                key,
                users: 1,
                since: 0,
                bytes: 0,
                hashes,
            },
        );
        true
    }

    pub(in crate::Graphics::Resources::Mips) fn release(&mut self, name: Name, hosted: &Arc<Hosted>) -> bool {
        let Some(s) = self
            .by_name
            .get_mut(&name)
            .filter(|s| Arc::ptr_eq(&s.hosted, hosted))
        else {
            return false;
        };
        s.users = s.users.saturating_sub(1);
        if s.users > 0 {
            return false;
        }
        let Some(bytes) = s.hosted.bytes() else {
            self.by_name.remove(&name);
            return false;
        };
        self.tick += 1;
        (s.since, s.bytes) = (self.tick, bytes);
        self.kept.insert(self.tick, name);
        self.kept_bytes += bytes;
        add(KEPT_ENTERED, 1);
        true
    }

    pub(in crate::Graphics::Resources::Mips) fn trim(
        &mut self,
        frame: u64,
        figures: Option<crate::Graphics::CardMemory::Figures>,
        texheap: Option<[u64; 2]>,
        finished: u64,
    ) -> Vec<Stored> {
        if self.kept.is_empty() || self.looked == frame {
            return Vec::new();
        }
        self.looked = frame;
        let Some(f) = figures else {
            premise(KEPT_NO_BUDGET, || {
                "the system reports no budget for the card's memory: nothing is kept".into()
            });
            let mut evicted = Vec::new();
            while let Some((s, _)) = self.drop_oldest(frame) {
                evicted.push(s);
            }
            return evicted;
        };
        self.going
            .retain(|&(started, at, _)| finished < started || frame < at + GOING_FRAMES);
        let going: u64 = self.going.iter().map(|g| g.2).sum();
        let asked = (f.used + f.reserve()).saturating_sub(f.target());
        let max_kept = kept_bytes_cap_for(total_physical_ram(), f.budget);
        if asked == 0 && self.kept_bytes <= max_kept {
            return Vec::new();
        }
        let mut free = match texheap {
            Some([heaps, taken]) => heaps.saturating_sub(taken) + going,
            None => u64::MAX,
        };
        let critical = f.used.saturating_add(CRITICAL_BUDGET_HEADROOM) >= f.budget;
        let cap = if critical {
            emergency_trim_cap_for(f.budget)
        } else {
            MAX_TRIM_EVICTIONS
        };
        let mut evicted = Vec::new();
        while (free < asked || self.kept_bytes > max_kept) && evicted.len() < cap {
            let Some((s, bytes)) = self.drop_oldest(frame) else {
                break;
            };
            free = free.saturating_add(bytes);
            evicted.push(s);
        }
        evicted
    }

    pub(in crate::Graphics::Resources::Mips) fn drop_oldest(&mut self, frame: u64) -> Option<(Stored, u64)> {
        let (_, name) = self.kept.pop_first()?;
        let s = self.by_name.remove(&name)?;
        let bytes = s.bytes;
        self.kept_bytes = self.kept_bytes.saturating_sub(bytes);
        self.going
            .push_back((crate::Graphics::Host::started(), frame, bytes));
        add(DROPPED, 1);
        add(DROPPED_BYTES, bytes);
        crate::Graphics::CardMemory::add(crate::Graphics::CardMemory::KEPT_DROPPED, 1);
        crate::Graphics::CardMemory::add(crate::Graphics::CardMemory::KEPT_DROPPED_BYTES, bytes);
        Some((s, bytes))
    }
}

pub(in crate::Graphics::Resources::Mips) const MAX_TRIM_EVICTIONS: usize = 96;

pub(in crate::Graphics::Resources::Mips) const CRITICAL_BUDGET_HEADROOM: u64 = 384 << 20;
