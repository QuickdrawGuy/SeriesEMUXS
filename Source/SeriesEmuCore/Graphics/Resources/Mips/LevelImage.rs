use super::*;

pub fn level_image(handle: u64, level: u32) -> Option<CpuImage> {
    let _zone = crate::Profiling::zone!("mips: a loaded level's image");
    enum Got {
        Image(CpuImage),
        Card(Arc<Hosted>, Plan),
    }
    let got = with_mips(|m| {
        let r = match record(m, handle) {
            Ok(r) => r,
            Err(kind) => {
                premise(kind, || format!("level_image({handle:#x}, {level})"));
                return None;
            }
        };
        let texinfo = r.range.texinfo;
        let Some(l) = r.loaded.as_ref() else {
            premise(OTHER_KIND, || {
                format!("level_image({handle:#x}, {level}) of a mip handle")
            });
            return None;
        };
        if l.objects > 0 {
            premise(READ_OBJECT, || {
                format!(
                    "level {level} of loaded texture {texinfo:#x} (handle {handle:#x}) asked for: it has a resource object"
                )
            });
            return None;
        }
        let Some((_, shape, hosted)) = r.shown.as_ref() else {
            premise(NOT_READ, || {
                format!("level {level} of loaded handle {handle:#x} asked for: it has no texture")
            });
            return None;
        };
        let Some(plan) = plan(shape, hosted, level) else {
            premise(NOT_READ, || {
                format!("level {level} of loaded handle {handle:#x} asked for: it does not hold it")
            });
            return None;
        };
        match &l.unsent {
            Some(u) => {
                let mut at = Vec::with_capacity(plan.parts.len());
                for &(sub, _) in &plan.parts {
                    let Some(&(_, f)) = u.copies.iter().find(|c| c.0 == sub) else {
                        premise(NOT_READ, || {
                            format!(
                                "level {level} of loaded handle {handle:#x} asked for: subresource {sub} was not detiled"
                            )
                        });
                        return None;
                    };
                    at.push((sub, f));
                }
                // SAFETY: upload memory mapping holds each footprint in `at`.
                let bytes = unsafe { tight(u.base, &at, plan.rows, plan.row_bytes) };
                add(IMAGES_UPLOAD, 1);
                Some(Got::Image(plan.image(bytes)))
            }
            None if l.sent => Some(Got::Card(Arc::clone(hosted), plan)),
            None => {
                premise(NOT_READ, || {
                    format!(
                        "level {level} of loaded handle {handle:#x} asked for: it had no upload memory"
                    )
                });
                None
            }
        }
    })?;
    let (hosted, plan) = match got {
        Got::Image(image) => return Some(image),
        Got::Card(hosted, plan) => (hosted, plan),
    };
    let began = std::time::Instant::now();
    let read = crate::Graphics::Host::host()
        .zip(hosted.made())
        .and_then(|(host, texture)| host.read_now(texture, &plan.parts, plan.total));
    add(WAIT_US, began.elapsed().as_micros() as u64);
    let Some(bytes) = read else {
        premise(NOT_READ, || {
            format!(
                "level {level} of loaded handle {handle:#x} could not be read back from the card"
            )
        });
        return None;
    };
    add(IMAGES_CARD, 1);
    // SAFETY: read-back buffer holds each footprint in `plan.parts`.
    let bytes = unsafe { tight(bytes.as_ptr(), &plan.parts, plan.rows, plan.row_bytes) };
    Some(plan.image(bytes))
}

pub fn memory_start(handle: u64, len: usize) -> Option<Vec<u8>> {
    let _zone = crate::Profiling::zone!("mips: a loaded texture's memory rebuilt");
    let layout = with_mips(|m| match record(m, handle) {
        Ok(r) if r.loaded.is_some() => r.shown.as_ref().map(|(_, shape, _)| shape.layout().clone()),
        _ => None,
    });
    let Some(layout) = layout else {
        premise(NOT_READ, || {
            format!("the memory of loaded handle {handle:#x} asked for: it has no texture")
        });
        return None;
    };
    let len = len.min(layout.size as usize);
    let three_d = layout.desc.dimension == crate::Codecs::Texture::Dimension::Tex3d;
    let slices = if three_d { 1 } else { layout.slices };
    let mut tiled = vec![0u8; layout.size as usize];
    for level in 0..layout.desc.mips.min(layout.mips.len() as u32) {
        let mut image = None;
        for slice in 0..slices {
            if place(&layout, level, slice).0 >= len as u64 {
                continue;
            }
            if image.is_none() {
                image = Some(level_image(handle, level)?);
            }
            let i = image.as_ref()?;
            let slice_bytes = i.row_bytes as usize * i.rows as usize;
            let rows = if three_d {
                i.bytes.get(..)
            } else {
                i.bytes.get(slice as usize * slice_bytes..)
            };
            let put = rows.map(|rows| {
                layout.tile(
                    &mut tiled,
                    level,
                    slice,
                    rows,
                    i.row_bytes as usize,
                    slice_bytes,
                )
            });
            if !matches!(put, Some(Ok(()))) {
                premise(NOT_READ, || {
                    format!(
                        "the memory of loaded handle {handle:#x} asked for: level {level} of slice {slice} is not put back by its layout ({put:?})"
                    )
                });
                return None;
            }
        }
    }
    tiled.truncate(len);
    Some(tiled)
}

pub(in crate::Graphics::Resources::Mips) struct Plan {
    pub(in crate::Graphics::Resources::Mips) parts: Vec<(u32, D3D12_PLACED_SUBRESOURCE_FOOTPRINT)>,
    pub(in crate::Graphics::Resources::Mips) total: u64,
    pub(in crate::Graphics::Resources::Mips) rows: u32,
    pub(in crate::Graphics::Resources::Mips) row_bytes: u32,
    pub(in crate::Graphics::Resources::Mips) width: u32,
    pub(in crate::Graphics::Resources::Mips) height: u32,
    pub(in crate::Graphics::Resources::Mips) depth: u32,
}

impl Plan {
    #[inline]
    pub(in crate::Graphics::Resources::Mips) fn image(&self, bytes: Vec<u8>) -> CpuImage {
        CpuImage {
            bytes: bytes.into(),
            width: self.width,
            height: self.height,
            depth: self.depth,
            row_bytes: self.row_bytes,
            rows: self.rows,
        }
    }
}

pub(in crate::Graphics::Resources::Mips) fn plan(
    shape: &Shape,
    hosted: &Hosted,
    level: u32,
) -> Option<Plan> {
    let host = crate::Graphics::Host::host()?;
    let d = hosted.desc();
    let three_d = d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D;
    let slices = if three_d {
        1
    } else {
        u32::from(d.DepthOrArraySize).max(1)
    };
    let (base, _) = shape.levels();
    let mut parts = Vec::with_capacity(slices as usize);
    let (mut total, mut rows, mut row_bytes) = (0u64, 0u32, 0u64);
    for slice in 0..slices {
        let sub = subresource(shape, hosted, level, slice)?;
        let mut f = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
        let mut bytes = 0u64;
        total = total.next_multiple_of(PLACEMENT);
        // SAFETY: valid outputs for one subresource.
        unsafe {
            host.device.GetCopyableFootprints(
                d,
                sub,
                1,
                total,
                Some(&mut f),
                Some(&mut rows),
                Some(&mut row_bytes),
                Some(&mut bytes),
            );
        }
        if bytes == u64::MAX || bytes == 0 {
            return None;
        }
        total += bytes;
        parts.push((sub, f));
    }
    let host_level = level.checked_sub(base)?;
    let depth = if three_d {
        (u32::from(d.DepthOrArraySize) >> host_level).max(1)
    } else {
        slices
    };
    Some(Plan {
        parts,
        total,
        rows,
        row_bytes: u32::try_from(row_bytes).ok()?,
        width: u32::try_from((d.Width >> host_level).max(1)).ok()?,
        height: (d.Height >> host_level).max(1),
        depth,
    })
}

pub(in crate::Graphics::Resources::Mips) unsafe fn tight(
    base: *const u8,
    parts: &[(u32, D3D12_PLACED_SUBRESOURCE_FOOTPRINT)],
    rows: u32,
    row_bytes: u32,
) -> Vec<u8> {
    let (rows, row_bytes) = (rows as usize, row_bytes as usize);
    let total_bytes: usize = parts
        .iter()
        .map(|(_, f)| f.Footprint.Depth as usize * rows * row_bytes)
        .sum();
    let mut out = Vec::with_capacity(total_bytes);
    let mut dst = out.as_mut_ptr();
    for (_, f) in parts {
        let pitch = f.Footprint.RowPitch as usize;
        let total_rows = f.Footprint.Depth as usize * rows;
        let src_base = f.Offset as usize;
        if pitch == row_bytes {
            let chunk = total_rows * row_bytes;
            // SAFETY: caller guarantees contiguous readable footprint and `out` has capacity `total_bytes`.
            unsafe {
                std::ptr::copy_nonoverlapping(base.add(src_base), dst, chunk);
                dst = dst.add(chunk);
            }
        } else {
            for row in 0..total_rows {
                // SAFETY: caller guarantees readable footprint rows and `out` has capacity `total_bytes`.
                unsafe {
                    std::ptr::copy_nonoverlapping(base.add(src_base + row * pitch), dst, row_bytes);
                    dst = dst.add(row_bytes);
                }
            }
        }
    }
    // SAFETY: exactly `total_bytes` were written into `out`.
    unsafe { out.set_len(total_bytes) };
    out
}

pub(crate) fn placed_pages(chunks: &[(usize, usize)]) -> Vec<(usize, usize)> {
    const SMALL: usize = 4096;
    let notes = NOTES.with(|n| std::mem::take(&mut *n.borrow_mut()));
    if notes.is_empty() {
        return Vec::new();
    }
    let mut candidates = Vec::with_capacity(notes.len());
    for &(h, at, len) in &notes {
        if !crate::Graphics::Pager::in_arena(at, len.max(1)) {
            add(OUTSIDE_ARENA, 1);
            add(OUTSIDE_BYTES, len as u64);
            continue;
        }
        if !chunks.iter().any(|&(c, n)| at >= c && at + len <= c + n) {
            add(NOTES_UNUSED, 1);
            continue;
        }
        candidates.push((h, at, len));
    }
    if candidates.is_empty() {
        return Vec::new();
    }

    let mut ranges = Vec::with_capacity(candidates.len());
    with_mips(|m| {
        for (h, at, len) in candidates {
            if record(m, h).is_ok_and(|r| r.loaded.is_some()) {
                ranges.push((at, at + len));
            } else {
                add(NOTES_UNUSED, 1);
            }
        }
    });
    if ranges.is_empty() {
        return Vec::new();
    }

    ranges.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
    for (a, b) in ranges {
        match merged.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => merged.push((a, b)),
        }
    }
    let mut noted = 0usize;
    let mut given = 0usize;
    let mut pages = Vec::with_capacity(merged.len());
    for (a, b) in merged {
        noted += b - a;
        let lo = a.next_multiple_of(SMALL);
        let hi = b & !(SMALL - 1);
        if lo < hi {
            given += hi - lo;
            pages.push((lo, hi));
        }
    }
    add(SHARED_BYTES, (noted - given) as u64);
    pages
}

pub(in crate::Graphics::Resources::Mips) static GIVEN_UP: AtomicU64 = AtomicU64::new(0);

pub(crate) fn given_up(discarded: u64, reset: u64, refused: u64) {
    GIVEN_UP.fetch_add(discarded + reset, Relaxed);
    add(DISCARDED_BYTES, discarded);
    add(RESET_BYTES, reset);
    if refused > 0 {
        premise(NOT_GIVEN, || {
            format!("{refused:#x} bytes of loaded textures' pages the system would not take back")
        });
    }
}

#[inline(always)]
pub(crate) fn given_up_bytes() -> u64 {
    GIVEN_UP.load(Relaxed)
}

pub(in crate::Graphics::Resources::Mips) const UNKNOWN: usize = 0;
pub(in crate::Graphics::Resources::Mips) const STALE: usize = 1;
pub(in crate::Graphics::Resources::Mips) const OTHER_DESC: usize = 2;
pub(in crate::Graphics::Resources::Mips) const OUTSIDE: usize = 3;
pub(in crate::Graphics::Resources::Mips) const UNLANDED: usize = 4;
pub(in crate::Graphics::Resources::Mips) const PLACE: usize = 5;
pub(in crate::Graphics::Resources::Mips) const NO_CHANGE: usize = 6;
pub(in crate::Graphics::Resources::Mips) const OTHER_KIND: usize = 7;
pub(in crate::Graphics::Resources::Mips) const LAYOUT: usize = 8;
pub(in crate::Graphics::Resources::Mips) const MAPPED: usize = 9;
pub(in crate::Graphics::Resources::Mips) const ARENA: usize = 10;
pub(in crate::Graphics::Resources::Mips) const READ_OBJECT: usize = 11;
pub(in crate::Graphics::Resources::Mips) const NOT_READ: usize = 12;
pub(in crate::Graphics::Resources::Mips) const NOT_GIVEN: usize = 13;
pub(in crate::Graphics::Resources::Mips) const KEPT_UNNAMED: usize = 14;
pub(in crate::Graphics::Resources::Mips) const KEPT_OTHER_DESC: usize = 15;
pub(in crate::Graphics::Resources::Mips) const KEPT_READ: usize = 16;
pub(in crate::Graphics::Resources::Mips) const KEPT_DIFFERENT: usize = 17;
pub(in crate::Graphics::Resources::Mips) const KEPT_NO_BUDGET: usize = 18;
pub(in crate::Graphics::Resources::Mips) const PREMISES: usize = 19;

pub(in crate::Graphics::Resources::Mips) const PREMISE_NAMES: [&str; PREMISES] = [
    "a handle not known",
    "a handle used after its release",
    "a view or an object of another description than the handle's",
    "bytes landing past a transient buffer, at a handle, or twice in a buffer",
    "a buffer never completed (a view of levels whose reads have not landed, a release with reads to land, a failed read)",
    "a level's place in the layout disagreeing with a read's or a loaded texture's bytes or size",
    "a read or an issue with no change open",
    "a handle of one kind used as the other (a mip handle's call with a loaded handle, or the reverse)",
    "a resource object at a loaded handle asked for in a layout that writes",
    "a loaded handle's resource object mapped",
    "a texture view or object in a resource's chunk of the streaming arena (must be none: loaded textures are at their handles)",
    "a CPU reader's loaded texture with a resource object (its state is app lists')",
    "a loaded texture's level not read back",
    "loaded textures' pages the system would not take back",
    "a mip texture with no name (no file record for its texinfo, or the texinfo before its file's table): never kept",
    "a name found in the store with another description than the change's (the name does not name one texture)",
    "a read made for a change answered from the store",
    "a piece of a found texture detiled again differs from what filled it",
    "no budget reported for the card's memory (nothing is kept)",
];

pub(in crate::Graphics::Resources::Mips) static WRONG: [AtomicU64; PREMISES] =
    [const { AtomicU64::new(0) }; PREMISES];

#[cold]
#[inline(never)]
fn warn_premise(kind: usize, msg: String) {
    tracing::warn!(
        "mip handles: a premise is wrong: {}: {} (said once; counted in the line \"mip handles: premises\")",
        PREMISE_NAMES[kind],
        msg
    );
}

#[inline]
pub(in crate::Graphics::Resources::Mips) fn premise(kind: usize, what: impl FnOnce() -> String) {
    if WRONG[kind].fetch_add(1, Relaxed) == 0 {
        warn_premise(kind, what());
    }
}

pub(in crate::Graphics::Resources::Mips) const HANDED_WHOLE: usize = 0;
pub(in crate::Graphics::Resources::Mips) const HANDED_IN_PLACE: usize = 1;
pub(in crate::Graphics::Resources::Mips) const GROWN: usize = 2;
pub(in crate::Graphics::Resources::Mips) const SHRUNK: usize = 3;
pub(in crate::Graphics::Resources::Mips) const RELEASED: usize = 4;
pub(in crate::Graphics::Resources::Mips) const READS: usize = 5;
pub(in crate::Graphics::Resources::Mips) const READ_BYTES: usize = 6;
pub(in crate::Graphics::Resources::Mips) const DETILED_BYTES: usize = 7;
pub(in crate::Graphics::Resources::Mips) const CARD_COPIES: usize = 8;
pub(in crate::Graphics::Resources::Mips) const CARD_BYTES: usize = 9;
pub(in crate::Graphics::Resources::Mips) const VIEWS: usize = 10;
pub(in crate::Graphics::Resources::Mips) const VIEWS_DEVICE: usize = 11;
pub(in crate::Graphics::Resources::Mips) const EXCHANGED: usize = 12;
pub(in crate::Graphics::Resources::Mips) const SLOTS_REMADE: usize = 13;
pub(in crate::Graphics::Resources::Mips) const OBJECTS_ASKED: usize = 14;
pub(in crate::Graphics::Resources::Mips) const NO_UPLOAD: usize = 15;
pub(in crate::Graphics::Resources::Mips) const NOT_DETILED: usize = 16;
pub(in crate::Graphics::Resources::Mips) const LOADED_HANDED: usize = 17;
pub(in crate::Graphics::Resources::Mips) const LOADED_RELEASED: usize = 18;
pub(in crate::Graphics::Resources::Mips) const LOADED_BYTES: usize = 19;
pub(in crate::Graphics::Resources::Mips) const UNNAMED: usize = 20;
pub(in crate::Graphics::Resources::Mips) const OBJECTS_MADE: usize = 21;
pub(in crate::Graphics::Resources::Mips) const IMAGES_UPLOAD: usize = 22;
pub(in crate::Graphics::Resources::Mips) const IMAGES_CARD: usize = 23;
pub(in crate::Graphics::Resources::Mips) const WAIT_US: usize = 24;
pub(in crate::Graphics::Resources::Mips) const DISCARDED_BYTES: usize = 25;
pub(in crate::Graphics::Resources::Mips) const RESET_BYTES: usize = 26;
pub(in crate::Graphics::Resources::Mips) const SHARED_BYTES: usize = 27;
pub(in crate::Graphics::Resources::Mips) const OUTSIDE_ARENA: usize = 28;
pub(in crate::Graphics::Resources::Mips) const OUTSIDE_BYTES: usize = 29;
pub(in crate::Graphics::Resources::Mips) const NOTES_UNUSED: usize = 30;
pub(in crate::Graphics::Resources::Mips) const FROM_SHOWN: usize = 31;
pub(in crate::Graphics::Resources::Mips) const FROM_KEPT: usize = 32;
pub(in crate::Graphics::Resources::Mips) const NOT_FOUND: usize = 33;
pub(in crate::Graphics::Resources::Mips) const READS_SAVED: usize = 34;
pub(in crate::Graphics::Resources::Mips) const READ_BYTES_SAVED: usize = 35;
pub(in crate::Graphics::Resources::Mips) const KEPT_ENTERED: usize = 36;
pub(in crate::Graphics::Resources::Mips) const DROPPED: usize = 37;
pub(in crate::Graphics::Resources::Mips) const DROPPED_BYTES: usize = 38;
pub(in crate::Graphics::Resources::Mips) const SUPERSEDED: usize = 39;
pub(in crate::Graphics::Resources::Mips) const NOT_INDEXED: usize = 40;
pub(in crate::Graphics::Resources::Mips) const CHECK_COMPARED: usize = 41;
pub(in crate::Graphics::Resources::Mips) const CHECK_DIFFERENT: usize = 42;
pub(in crate::Graphics::Resources::Mips) const CHECK_UNCOMPARED: usize = 43;
pub(in crate::Graphics::Resources::Mips) const COUNTS: usize = 44;

pub(in crate::Graphics::Resources::Mips) static FRAME: [AtomicU64; COUNTS] =
    [const { AtomicU64::new(0) }; COUNTS];

#[inline(always)]
pub(in crate::Graphics::Resources::Mips) fn add(i: usize, n: u64) {
    let _ = (i, n, &FRAME);
}

#[inline(always)]
pub(crate) fn remade(n: u64) {
    add(SLOTS_REMADE, n);
}

pub(crate) fn line(frames: f64) {
    let _ = frames;

    static SAID: AtomicU64 = AtomicU64::new(0);
    let wrong: [u64; PREMISES] = std::array::from_fn(|i| WRONG[i].load(Relaxed));
    let sum: u64 = wrong.iter().sum();
    if sum != SAID.swap(sum, Relaxed) {
        let all: Vec<String> = wrong
            .iter()
            .zip(PREMISE_NAMES)
            .filter(|(n, _)| **n > 0)
            .map(|(n, name)| format!("{name} {n}"))
            .collect();
        tracing::warn!(
            "mip handles: premises found wrong since the start (each said once): {}",
            all.join("; ")
        );
    }
}

#[cfg(test)]
pub(in crate::Graphics::Resources::Mips) mod Tests {
    use super::*;

    fn sample_range(content: Option<Content>, texinfo: usize) -> Range {
        Range {
            kind: Kind::Whole,
            texinfo,
            class: 0,
            desc: [0; 14],
            first: 0,
            size: 0,
            cpu_read: false,
            shifted: false,
            content,
        }
    }

    #[test]
    fn mip_identity_prefers_content_then_texinfo() {
        let with_both = sample_range(
            Some(Content {
                path: 0x1234,
                index: 7,
            }),
            0xdead_beef,
        );
        assert_eq!(
            MipIdentity::of_range(&with_both),
            Some(MipIdentity::Content(0x1234, 7))
        );

        let texinfo_only = sample_range(None, 0xdead_beef);
        assert_eq!(
            MipIdentity::of_range(&texinfo_only),
            Some(MipIdentity::Texinfo(0xdead_beef))
        );

        let neither = sample_range(None, 0);
        assert_eq!(MipIdentity::of_range(&neither), None);
    }

    #[test]
    fn kept_bytes_and_emergency_trim_caps_scale() {
        const GIB: u64 = 1 << 30;
        assert_eq!(kept_bytes_cap_for(16 * GIB, 16 * GIB), 96 << 20);
        assert_eq!(kept_bytes_cap_for(24 * GIB, 16 * GIB), 512 << 20);
        assert_eq!(kept_bytes_cap_for(32 * GIB, 4 * GIB), 8 << 20);
        assert_eq!(kept_bytes_cap_for(32 * GIB, 6 * GIB), 32 << 20);
        assert_eq!(kept_bytes_cap_for(32 * GIB, 7 * GIB), 128 << 20);
        assert_eq!(kept_bytes_cap_for(32 * GIB, 10 * GIB), 256 << 20);
        assert_eq!(kept_bytes_cap_for(31 * GIB, 16 * GIB), 1024 << 20);
        assert_eq!(kept_bytes_cap_for(32 * GIB, 16 * GIB), 1024 << 20);
        assert_eq!(kept_bytes_cap_for(64 * GIB, 16 * GIB), 1024 << 20);
        assert_eq!(kept_bytes_cap_for(0, 16 * GIB), 512 << 20);

        assert_eq!(emergency_trim_cap_for(8 * GIB), 96);
        assert_eq!(emergency_trim_cap_for(10 * GIB), 96);
        assert_eq!(emergency_trim_cap_for(12 * GIB), 128);
        assert_eq!(emergency_trim_cap_for(24 * GIB), 128);
    }
}
