use super::*;

use std::cell::RefCell;
use std::sync::atomic::Ordering::Release;

type PartEntry = (u32, u32, u32, D3D12_PLACED_SUBRESOURCE_FOOTPRINT, u32, u64);

thread_local! {
    static PIECES: RefCell<Vec<(u32, u32)>> = const { RefCell::new(Vec::new()) };
    static PARTS: RefCell<Vec<PartEntry>> = const { RefCell::new(Vec::new()) };
    static DETILE_PARTS: RefCell<Vec<crate::Graphics::Texture::Part>> =
        const { RefCell::new(Vec::new()) };
    static SLICE_INDICES: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
    static UNIQUE_SLICES: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
}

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
) -> Detiled
{
    let _zone = crate::Profiling::zone!("mips: detile a read");
    let mut d = Detiled {
        upload: None,
        base: std::ptr::null(),
        done: Vec::new(),
        misplaced: false,
        cpu: Vec::new(),
        hashes: Vec::new(),
    };

    let (layout, shift) = match image
    {
        Some((layout, shift)) => (layout, *shift),
        None => (shape.layout(), 0),
    };

    let threeD = layout.desc.dimension == crate::Codecs::Texture::Dimension::Tex3d;
    let len = bytes.len() as u64;
    let end = offset + len;
    let whole = offset == 0 && len >= layout.size;

    if !whole && (layout.thick || threeD || layout.desc.samples != 1)
    {
        d.misplaced = true;
        return d;
    }

    let sliceCount = if threeD { 1 } else { layout.slices };
    let levelLo = new.0.max(shift);
    let levelHi = new.1.min(layout.desc.mips + shift);

    PIECES.with_borrow_mut(|pieces| {
        PARTS.with_borrow_mut(|parts| {
            pieces.clear();
            parts.clear();

            for level in levelLo..levelHi
            {
                for slice in 0..sliceCount
                {
                    if whole
                    {
                        pieces.push((level, slice));
                        continue;
                    }
                    let (a, b) = place(layout, level - shift, slice);
                    if a >= offset && b <= end
                    {
                        pieces.push((level, slice));
                    }
                    else if a < end && b > offset
                    {
                        d.misplaced = true;
                    }
                }
            }

            if pieces.is_empty()
            {
                d.misplaced = true;
                return;
            }

            let mut total = 0u64;
            let desc = hosted.desc();
            for &(level, slice) in pieces.iter()
            {
                let Some(sub) = subresource(shape, hosted, level, slice) else
                {
                    d.misplaced = true;
                    continue;
                };
                let Some((mut f, rows, rowBytes, n)) = footprint(desc, sub) else
                {
                    d.misplaced = true;
                    continue;
                };
                total = total.next_multiple_of(PLACEMENT);
                f.Offset = total;
                total += n;
                parts.push((level, slice, sub, f, rows, rowBytes));
            }

            if parts.is_empty()
            {
                return;
            }

            let Some((buffer, at, data)) = crate::Graphics::TextureEvents::upload_memory(total)
            else
            {
                add(NO_UPLOAD, 1);
                return;
            };

            let mut copies = Vec::with_capacity(parts.len());
            d.done.reserve(parts.len());
            if hashes
            {
                d.hashes.reserve(parts.len());
            }

            let mut uploadedBytes = 0u64;

            DETILE_PARTS.with_borrow_mut(|detileParts| {
                if sliceCount == 1
                {
                    /*Fast path for single-slice 2D/3D textures*/
                    let slice = parts[0].1;
                    let ownedRelocated;
                    let (r, inLayout) = if whole
                    {
                        (layout, slice)
                    }
                    else
                    {
                        ownedRelocated = relocated(layout, slice, offset, len, pieces, shift);
                        (&ownedRelocated, 0)
                    };

                    detileParts.clear();
                    let mut hasMip0 = false;
                    for &(mip, _, _, fp, rows, _) in parts.iter()
                    {
                        hasMip0 |= mip == 0;
                        detileParts.push(crate::Graphics::Texture::Part {
                            mip: mip - shift,
                            slice: inLayout,
                            footprint: fp,
                            rows,
                        });
                    }

                    if !crate::Graphics::Texture::detile_into(r, bytes, data, detileParts)
                    {
                        add(NOT_DETILED, 1);
                        return;
                    }

                    for &(level, slice, sub, mut f, rows, rowBytes) in parts.iter()
                    {
                        d.done.push((level, slice));
                        if hashes
                        {
                            /*Upload memory holds the footprint just written by detile_into*/
                            d.hashes.push(((level, slice), unsafe {
                                piece_hash(data, &f, rows, rowBytes)
                            }));
                        }
                        uploadedBytes += u64::from(f.Footprint.RowPitch)
                            * u64::from(rows)
                            * u64::from(f.Footprint.Depth);
                        f.Offset += at;
                        copies.push((sub, f));
                    }

                    if cpu && hasMip0
                    {
                        let m = &layout.mips[0];
                        let rowBytes = m.width as usize * layout.desc.element_bytes as usize;
                        let mut img = vec![0u8; rowBytes * m.height as usize];
                        let sliceBytes = img.len();
                        if r.detile(bytes, 0, inLayout, &mut img, rowBytes, sliceBytes).is_ok()
                        {
                            d.cpu.push((slice, img));
                        }
                    }
                }
                else
                {
                    UNIQUE_SLICES.with_borrow_mut(|uniqueSlices| {
                        SLICE_INDICES.with_borrow_mut(|sliceIndices| {
                            uniqueSlices.clear();
                            uniqueSlices.extend(parts.iter().map(|p| p.1));
                            uniqueSlices.sort_unstable();
                            uniqueSlices.dedup();

                            for &slice in uniqueSlices.iter()
                            {
                                let ownedRelocated;
                                let (r, inLayout) = if whole
                                {
                                    (layout, slice)
                                }
                                else
                                {
                                    ownedRelocated =
                                        relocated(layout, slice, offset, len, pieces, shift);
                                    (&ownedRelocated, 0)
                                };

                                detileParts.clear();
                                sliceIndices.clear();
                                let mut hasMip0 = false;
                                for (idx, &(mip, s, _, fp, rows, _)) in parts.iter().enumerate()
                                {
                                    if s == slice
                                    {
                                        hasMip0 |= mip == 0;
                                        sliceIndices.push(idx);
                                        detileParts.push(crate::Graphics::Texture::Part {
                                            mip: mip - shift,
                                            slice: inLayout,
                                            footprint: fp,
                                            rows,
                                        });
                                    }
                                }

                                if !crate::Graphics::Texture::detile_into(
                                    r,
                                    bytes,
                                    data,
                                    detileParts,
                                )
                                {
                                    add(NOT_DETILED, 1);
                                    continue;
                                }

                                for &idx in sliceIndices.iter()
                                {
                                    let (level, slice, sub, mut f, rows, rowBytes) = parts[idx];
                                    d.done.push((level, slice));
                                    if hashes
                                    {
                                        d.hashes.push(((level, slice), unsafe {
                                            piece_hash(data, &f, rows, rowBytes)
                                        }));
                                    }
                                    uploadedBytes += u64::from(f.Footprint.RowPitch)
                                        * u64::from(rows)
                                        * u64::from(f.Footprint.Depth);
                                    f.Offset += at;
                                    copies.push((sub, f));
                                }

                                if cpu && hasMip0
                                {
                                    let m = &layout.mips[0];
                                    let rowBytes =
                                        m.width as usize * layout.desc.element_bytes as usize;
                                    let mut img = vec![0u8; rowBytes * m.height as usize];
                                    let sliceBytes = img.len();
                                    if r.detile(
                                        bytes,
                                        0,
                                        inLayout,
                                        &mut img,
                                        rowBytes,
                                        sliceBytes,
                                    )
                                    .is_ok()
                                    {
                                        d.cpu.push((slice, img));
                                    }
                                }
                            }
                        });
                    });
                }
            });

            if uploadedBytes > 0
            {
                add(count, uploadedBytes);
            }

            if !copies.is_empty()
            {
                d.upload = Some(Op::Upload {
                    into: Arc::clone(hosted),
                    buffer,
                    copies,
                });
                d.base = data.wrapping_sub(at as usize).cast_const();
            }
        });
    });

    d
}

pub(in crate::Graphics::Resources::Mips) fn cpu_image_of(
    slices: BTreeMap<u32, Vec<u8>>,
    shape: &Shape,
) -> Option<CpuImage>
{
    let layout = shape.layout();
    if (slices.len() as u32) < layout.slices
    {
        return None;
    }
    let m = layout.mips.first()?;
    let total: usize = slices.values().map(Vec::len).sum();
    let mut bytes = Vec::with_capacity(total);
    for slice in slices.into_values()
    {
        bytes.extend_from_slice(&slice);
    }
    Some(CpuImage {
        bytes: bytes.into(),
        width: layout.desc.width,
        height: layout.desc.height,
        depth: layout.slices,
        row_bytes: m.width * layout.desc.element_bytes,
        rows: m.height,
    })
}

#[inline]
pub(in crate::Graphics::Resources::Mips) fn advance(
    store: &mut Store,
    handle: u64,
    r: &mut Record,
) -> bool
{
    let mut trim = false;
    while r.changes.front().is_some_and(|c| c.issued && c.open == 0)
    {
        let Some(c) = r.changes.pop_front() else
        {
            break;
        };
        trim |= complete(store, handle, r, c);
    }
    trim
}

pub(in crate::Graphics::Resources::Mips) fn complete(
    store: &mut Store,
    handle: u64,
    r: &mut Record,
    c: Change,
) -> bool
{
    if c.read_failed
    {
        return false;
    }
    let (Some(shape), Some(hosted)) = (c.shape, c.hosted) else
    {
        return false;
    };

    if hosted.unmade()
    {
        if c.found && let Some(name) = c.name
        {
            return store.release(name, &hosted);
        }
        return false;
    }

    if c.found
    {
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
            Arc::clone(&shape),
            Arc::clone(&hosted),
            Vec::with_capacity(1),
        );
        let trim = if let (Some(oldName), Some((_, _, old))) = (r.shown_name, &r.shown)
        {
            store.release(oldName, old)
        }
        else
        {
            false
        };
        r.shown = Some((c.first, shape, hosted));
        (r.shown_name, r.shown_hashes) = (Some(name), c.found_hashes);
        return trim;
    }

    let layout = shape.layout();
    if c.first >= layout.desc.mips
    {
        premise(PLACE, || {
            format!(
                "handle {handle:#x}: first level {} is outside its texture",
                c.first
            )
        });
        return false;
    }

    let slices = if layout.desc.dimension == crate::Codecs::Texture::Dimension::Tex3d
    {
        1
    }
    else
    {
        layout.slices
    };

    let mut missing = 0usize;
    for level in c.new.0..c.new.1.min(layout.desc.mips)
    {
        for slice in 0..slices
        {
            if !c.done.contains(&(level, slice))
            {
                missing += 1;
            }
        }
    }
    if missing > 0
    {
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
    let kept = c.new.1..layout.desc.mips;
    let mut ops = Vec::with_capacity(if kept.is_empty() { 1 } else { 2 });
    let mut copiedBytes = 0u64;

    if !kept.is_empty()
    {
        let Some((_, oldShape, old)) = &r.shown else
        {
            premise(PLACE, || {
                format!(
                    "handle {handle:#x}: no complete texture supplies inherited levels {kept:?}"
                )
            });
            return false;
        };

        let mut subresources =
            Vec::with_capacity((kept.end - kept.start) as usize * slices as usize);
        let desc = hosted.desc();
        for level in kept
        {
            for slice in 0..slices
            {
                let (Some(from), Some(to)) = (
                    subresource(oldShape, old, level, slice),
                    subresource(&shape, &hosted, level, slice),
                )
                else
                {
                    premise(PLACE, || {
                        format!(
                            "handle {handle:#x}: cannot copy inherited level {level} slice {slice}"
                        )
                    });
                    return false;
                };
                subresources.push((from, to));
                copiedBytes += footprint(desc, to).map_or(0, |f| f.3);
                if let Some(&h) = r.shown_hashes.as_ref().and_then(|h| h.get(&(level, slice)))
                {
                    hashes.insert((level, slice), h);
                }
            }
        }

        ops.push(Op::Copy {
            from: Arc::clone(old),
            into: Arc::clone(&hosted),
            subresources,
        });
    }

    if hosted.texture(Maker::Thread).is_none()
    {
        return false;
    }

    if let [Op::Copy { subresources, .. }] = ops.as_slice()
    {
        add(CARD_COPIES, subresources.len() as u64);
        add(CARD_BYTES, copiedBytes);
    }

    exchange(
        handle,
        r,
        c.first,
        Arc::clone(&shape),
        Arc::clone(&hosted),
        ops,
    );

    let hashes = kept_check().then(|| Arc::new(hashes));
    let indexed = match c.name
    {
        Some(name) => store
            .enter(name, r.key, &hosted, hashes.clone())
            .then_some(name),
        None => None,
    };
    let trim = if let (Some(oldName), Some((_, _, old))) = (r.shown_name, &r.shown)
    {
        store.release(oldName, old)
    }
    else
    {
        false
    };

    if r.range.cpu_read && r.cpu_image.is_none()
    {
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
)
{
    ops.push(Op::Shows {
        handle,
        hosted: Arc::clone(&hosted),
    });
    add(EXCHANGED, 1);
    let mipId = MipIdentity::of_range(&r.range);
    let mut queued = OPS.lock().unwrap_or_else(|e| e.into_inner());
    crate::Graphics::TextureEvents::handle_shows(handle, r.key, first, shape, hosted, mipId);
    queued.extend(ops);
    OPS_NONEMPTY.store(true, Release);
}

#[derive(Clone, Debug)]
pub struct CpuImage
{
    pub bytes: std::sync::Arc<[u8]>,
    pub width: u32,
    pub height: u32,
    pub depth: u32,
    pub row_bytes: u32,
    pub rows: u32,
}

pub fn cpu_image(handle: u64) -> Option<CpuImage>
{
    with_mips(|m| match mip_record(m, handle)
    {
        Ok(r) => r.cpu_image.clone(),
        Err(kind) =>
        {
            premise(kind, || format!("cpu_image({handle:#x})"));
            None
        }
    })
}

pub(in crate::Graphics::Resources::Mips) const GOING_FRAMES: u64 = 3;
pub(in crate::Graphics::Resources::Mips) const MAX_TRIM_EVICTIONS: usize = 96;
pub(in crate::Graphics::Resources::Mips) const OVER_CEILING_TRIM_EVICTIONS: usize = 1024;
pub(in crate::Graphics::Resources::Mips) const CRITICAL_BUDGET_HEADROOM: u64 = 384 << 20;

pub(in crate::Graphics::Resources::Mips) struct Stored
{
    pub(in crate::Graphics::Resources::Mips) hosted: Arc<Hosted>,
    pub(in crate::Graphics::Resources::Mips) key: [u32; 14],
    pub(in crate::Graphics::Resources::Mips) users: u32,
    pub(in crate::Graphics::Resources::Mips) since: u64,
    pub(in crate::Graphics::Resources::Mips) bytes: u64,
    pub(in crate::Graphics::Resources::Mips) hashes: Option<Arc<Hashes>>,
}

#[derive(Default)]
pub(in crate::Graphics::Resources::Mips) struct Store
{
    pub(in crate::Graphics::Resources::Mips) by_name: HashMap<Name, Stored>,
    pub(in crate::Graphics::Resources::Mips) kept: BTreeMap<u64, Name>,
    pub(in crate::Graphics::Resources::Mips) tick: u64,
    pub(in crate::Graphics::Resources::Mips) kept_bytes: u64,
    pub(in crate::Graphics::Resources::Mips) going: VecDeque<(u64, u64, u64)>,
    pub(in crate::Graphics::Resources::Mips) looked: u64,
}

impl Store
{
    pub(in crate::Graphics::Resources::Mips) fn find(
        &mut self,
        name: Name,
        key: &[u32; 14],
        texinfo: usize,
    ) -> Option<(Arc<Hosted>, Option<Arc<Hashes>>)>
    {
        let Some(s) = self.by_name.get_mut(&name) else
        {
            add(NOT_FOUND, 1);
            return None;
        };
        if s.key != *key
        {
            let other = s.key;
            premise(KEPT_OTHER_DESC, || {
                format!(
                    "{name:?} (texinfo {texinfo:#x}) asked for with description {key:x?}; the store's is of {other:x?}"
                )
            });
            add(NOT_FOUND, 1);
            return None;
        }
        if s.hosted.unmade()
        {
            add(NOT_FOUND, 1);
            return None;
        }
        if s.users == 0
        {
            self.kept.remove(&s.since);
            self.kept_bytes = self.kept_bytes.saturating_sub(s.bytes);
            if self.kept.is_empty()
            {
                HAS_KEPT.store(false, Release);
            }
            add(FROM_KEPT, 1);
        }
        else
        {
            add(FROM_SHOWN, 1);
        }
        s.users += 1;
        Some((Arc::clone(&s.hosted), s.hashes.clone()))
    }

    pub(in crate::Graphics::Resources::Mips) fn enter(
        &mut self,
        name: Name,
        key: [u32; 14],
        hosted: &Arc<Hosted>,
        hashes: Option<Arc<Hashes>>,
    ) -> bool
    {
        if let Some(s) = self.by_name.get(&name)
        {
            if s.users > 0
            {
                add(NOT_INDEXED, 1);
                return false;
            }
            self.kept.remove(&s.since);
            self.kept_bytes = self.kept_bytes.saturating_sub(s.bytes);
            if self.kept.is_empty()
            {
                HAS_KEPT.store(false, Release);
            }
            add(SUPERSEDED, 1);
        }
        self.by_name.insert(
            name,
            Stored {
                hosted: Arc::clone(hosted),
                key,
                users: 1,
                since: 0,
                bytes: 0,
                hashes,
            },
        );
        true
    }

    pub(in crate::Graphics::Resources::Mips) fn release(
        &mut self,
        name: Name,
        hosted: &Arc<Hosted>,
    ) -> bool
    {
        let Some(s) = self
            .by_name
            .get_mut(&name)
            .filter(|s| Arc::ptr_eq(&s.hosted, hosted))
        else
        {
            return false;
        };
        s.users = s.users.saturating_sub(1);
        if s.users > 0
        {
            return false;
        }
        let Some(bytes) = s.hosted.bytes() else
        {
            self.by_name.remove(&name);
            return false;
        };
        self.tick += 1;
        (s.since, s.bytes) = (self.tick, bytes);
        self.kept.insert(self.tick, name);
        self.kept_bytes += bytes;
        HAS_KEPT.store(true, Release);
        add(KEPT_ENTERED, 1);
        true
    }

    pub(in crate::Graphics::Resources::Mips) fn trim(
        &mut self,
        frame: u64,
        figures: Option<crate::Graphics::CardMemory::Figures>,
        texheap: Option<[u64; 2]>,
        finished: u64,
    ) -> Vec<Stored>
    {
        if self.kept.is_empty() || self.looked == frame
        {
            return Vec::new();
        }
        self.looked = frame;
        LAST_TRIM_FRAME.store(frame, Relaxed);

        let Some(f) = figures else
        {
            premise(KEPT_NO_BUDGET, || {
                "the system reports no budget for the card's memory: nothing is kept".into()
            });
            let mut evicted = Vec::with_capacity(self.kept.len());
            while let Some((s, _)) = self.drop_oldest(frame)
            {
                evicted.push(s);
            }
            return evicted;
        };

        self.going
            .retain(|&(started, at, _)| finished < started || frame < at + GOING_FRAMES);
        let going: u64 = self.going.iter().map(|g| g.2).sum();
        let asked = (f.used + f.reserve()).saturating_sub(f.target());
        let maxKept = kept_bytes_cap_for(total_physical_ram(), f.budget);
        if asked == 0 && self.kept_bytes <= maxKept
        {
            return Vec::new();
        }

        let mut free = match texheap
        {
            Some([heaps, taken]) => heaps.saturating_sub(taken) + going,
            None => u64::MAX,
        };
        let critical = f.used.saturating_add(CRITICAL_BUDGET_HEADROOM) >= f.budget;
        /*A cache held above its ceiling is the one case where a trickle is not enough: the keeps
        arrive faster than 96 a frame, so the excess would sit in the card for the whole session
        and push the process past the budget. Past the ceiling the drain is free to finish the job
        in this frame, which costs re-reads only for the mips it lets go.*/
        let cap = if critical
        {
            emergency_trim_cap_for(f.budget)
        }
        else if self.kept_bytes > maxKept
        {
            OVER_CEILING_TRIM_EVICTIONS
        }
        else
        {
            MAX_TRIM_EVICTIONS
        };

        let mut evicted = Vec::with_capacity(cap.min(self.kept.len()));
        while (free < asked || self.kept_bytes > maxKept) && evicted.len() < cap
        {
            let Some((s, bytes)) = self.drop_oldest(frame) else
            {
                break;
            };
            free = free.saturating_add(bytes);
            evicted.push(s);
        }
        evicted
    }

    pub(in crate::Graphics::Resources::Mips) fn drop_oldest(
        &mut self,
        frame: u64,
    ) -> Option<(Stored, u64)>
    {
        let (_, name) = self.kept.pop_first()?;
        if self.kept.is_empty()
        {
            HAS_KEPT.store(false, Release);
        }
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
