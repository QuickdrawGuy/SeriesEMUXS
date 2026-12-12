use super::*;

pub(in crate::Graphics::Resources::Mips) fn total_physical_ram() -> u64 {
    static TOTAL: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *TOTAL.get_or_init(|| {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        // SAFETY: plain data filled by the Win32 call.
        let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
        m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        // SAFETY: sized structure.
        if unsafe { GlobalMemoryStatusEx(&mut m) } != 0 {
            m.ullTotalPhys
        } else {
            0
        }
    })
}

pub(in crate::Graphics::Resources::Mips) fn available_physical_ram() -> u64 {
    static AVAIL: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *AVAIL.get_or_init(|| {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        // SAFETY: plain data filled by the Win32 call.
        let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
        m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        // SAFETY: sized structure.
        if unsafe { GlobalMemoryStatusEx(&mut m) } != 0 {
            m.ullAvailPhys
        } else {
            0
        }
    })
}

/// host ram floor mb: bytes of the machine's free RAM the kept textures may not
/// eat into. Unset or 0 leaves the cap as it is; the host's own free memory then decides
/// how much of the cap this run may use.
pub(in crate::Graphics::Resources::Mips) fn host_ram_floor() -> u64 {
    static FLOOR: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *FLOOR.get_or_init(|| {
        Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .map_or(0, |mb| mb.saturating_mul(1 << 20))
    })
}

pub(in crate::Graphics::Resources::Mips) fn kept_bytes_cap_for(total_phys: u64, vram_budget: u64) -> u64 {
    let base = kept_bytes_cap_base(total_phys, vram_budget);
    // kept mips mb: the whole cap by hand, for a machine whose RAM the table above
    // reads wrong. 0 keeps no texture.
    let asked = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map_or(base, |mb| mb.saturating_mul(1 << 20));
    match host_ram_floor() {
        floor if floor > 0 => asked.min(available_physical_ram().saturating_sub(floor)),
        _ => asked,
    }
}

pub(in crate::Graphics::Resources::Mips) fn kept_bytes_cap_base(total_phys: u64, vram_budget: u64) -> u64 {
    const GIB: u64 = 1 << 30;
    const SMALL_VRAM: u64 = 7680 << 20;
    const MID_VRAM: u64 = 11 << 30;
    let vram_cap = if vram_budget > 0 && vram_budget < SMALL_VRAM {
        16 << 20
    } else if vram_budget > 0 && vram_budget < MID_VRAM {
        256 << 20
    } else {
        u64::MAX
    };
    let ram_cap = if total_phys == 0 {
        512 << 20
    } else if total_phys < 20 * GIB {
        96 << 20
    } else if total_phys < 48 * GIB {
        512 << 20
    } else {
        1024 << 20
    };
    vram_cap.min(ram_cap)
}

pub(in crate::Graphics::Resources::Mips) fn emergency_trim_cap_for(vram_budget: u64) -> usize {
    const LOW_VRAM_BUDGET: u64 = 10 << 30;
    const EMERGENCY_LOW_VRAM: usize = 96;
    const EMERGENCY_DEFAULT: usize = 128;
    if vram_budget <= LOW_VRAM_BUDGET {
        EMERGENCY_LOW_VRAM
    } else {
        EMERGENCY_DEFAULT
    }
}

pub(in crate::Graphics::Resources::Mips) fn trim_store() {
    let frame = crate::Graphics::Frame::current();
    let should_look = with_mips(|m| !m.store.kept.is_empty() && m.store.looked != frame);
    if !should_look {
        return;
    }
    let _zone = crate::Profiling::zone!("mips: Store::trim");
    let figures = crate::Graphics::CardMemory::figures();
    let texheap = if figures.is_some() {
        crate::Graphics::TextureHeap::bytes()
    } else {
        None
    };
    let finished = crate::Graphics::Host::finished();
    let evicted = with_mips(|m| m.store.trim(frame, figures, texheap, finished));
    drop(evicted);
}

pub(crate) fn kept_bytes() -> u64 {
    with_mips(|m| m.store.kept_bytes)
}

pub(crate) fn submission() {
    trim_store();
}

pub(in crate::Graphics::Resources::Mips) fn kept_check() -> bool {
    false
}

pub(in crate::Graphics::Resources::Mips) const DIFFERENCES_SAID: u64 = 8;

pub(in crate::Graphics::Resources::Mips) static DIFFERENCES: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Resources::Mips) fn compare(check: &Check, handle: u64, hashes: &[((u32, u32), u64)]) {
    for &((level, slice), hash) in hashes {
        let Some(&(expected, kind, shifted)) =
            check.expected.as_ref().and_then(|e| e.get(&(level, slice)))
        else {
            add(CHECK_UNCOMPARED, 1);
            continue;
        };
        add(CHECK_COMPARED, 1);
        if expected == hash {
            continue;
        }
        add(CHECK_DIFFERENT, 1);
        let what = || {
            format!(
                "{:?}: level {level} slice {slice} read by handle {handle:#x} ({:?}, shifted {}) differs from what filled \
                 the found texture there (read by a handle {kind:?}, shifted {shifted})",
                check.name, check.kind, check.shifted
            )
        };
        if DIFFERENCES.fetch_add(1, Relaxed) < DIFFERENCES_SAID {
            tracing::debug!("kept mip textures: the check: {}", what());
        }
        premise(KEPT_DIFFERENT, what);
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Loaded {
    pub texture: usize,

    pub desc: [u32; 14],

    pub memory: usize,
    pub size: u64,
}

pub(in crate::Graphics::Resources::Mips) struct Loading {
    pub(in crate::Graphics::Resources::Mips) field: bool,
    pub(in crate::Graphics::Resources::Mips) told: bool,

    pub(in crate::Graphics::Resources::Mips) objects: u32,

    pub(in crate::Graphics::Resources::Mips) unsent: Option<Unsent>,
    pub(in crate::Graphics::Resources::Mips) sent: bool,
}

pub(in crate::Graphics::Resources::Mips) struct Unsent {
    pub(in crate::Graphics::Resources::Mips) _buffer: ID3D12Resource,

    pub(in crate::Graphics::Resources::Mips) base: *const u8,
    pub(in crate::Graphics::Resources::Mips) copies: Vec<(u32, D3D12_PLACED_SUBRESOURCE_FOOTPRINT)>,
}

// SAFETY: the mapping of a live upload buffer the card only reads; it is

unsafe impl Send for Unsent {}

pub fn hand_out_loaded(l: &Loaded) -> u64 {
    let _zone = crate::Profiling::zone!("mips: a loaded texture handed out");
    add(LOADED_HANDED, 1);
    let key = crate::Graphics::Resource::placed_desc_key(&l.desc);
    let shape = crate::Graphics::TextureEvents::handle_shape(&key, 0);
    let hosted = shape.as_deref().and_then(Hosted::for_loaded);
    let texture = l.texture;
    let range = Range {
        kind: Kind::Whole,
        texinfo: l.texture,
        class: 0,
        desc: l.desc,
        first: 0,
        size: l.size,
        cpu_read: false,
        shifted: false,
        content: None,
    };
    let mut record = Record {
        range,
        key,
        shown: None,
        shown_name: None,
        shown_hashes: None,
        changes: VecDeque::new(),
        next_change: 0,
        cpu_image: None,
        loaded: Some(Box::new(Loading {
            field: false,
            told: false,
            objects: 0,
            unsent: None,
            sent: false,
        })),
    };
    let mut ops = Vec::new();
    match (&shape, &hosted) {
        (Some(shape), Some(hosted)) if l.memory != 0 && l.size != 0 => {
            // SAFETY: the texture's bytes, which app own constructor

            let bytes =
                unsafe { std::slice::from_raw_parts(l.memory as *const u8, l.size as usize) };
            let mips = shape.layout().desc.mips;
            let d = detile(
                shape,
                hosted,
                (0, mips),
                0,
                bytes,
                false,
                None,
                LOADED_BYTES,
                false,
            );
            let layout = shape.layout();
            let slices = if layout.desc.dimension == crate::Codecs::Texture::Dimension::Tex3d {
                1
            } else {
                layout.slices
            };
            let missing = (mips * slices) as usize - d.done.len().min((mips * slices) as usize);
            if d.misplaced || missing > 0 {
                premise(PLACE, || {
                    format!(
                        "loaded texture {texture:#x}: {missing} of its (level, slice) pieces are not in its {:#x} bytes \
                         where the layout puts them (size {:#x}): not uploaded",
                        l.size, layout.size
                    )
                });
            }
            if let Some(Op::Upload { buffer, copies, .. }) = &d.upload
                && let Some(loading) = record.loaded.as_mut()
            {
                loading.unsent = Some(Unsent {
                    _buffer: buffer.clone(),
                    base: d.base,
                    copies: copies.clone(),
                });
            }
            ops.extend(d.upload);
            ops.push(Op::Shows {
                handle: 0,
                hosted: hosted.clone(),
            });
            record.shown = Some((0, shape.clone(), hosted.clone()));
        }
        _ => premise(PLACE, || {
            format!(
                "the layout library knows no console layout of loaded texture {texture:#x}'s description, or it has \
                 no bytes: it is not uploaded"
            )
        }),
    }
    let handle = with_mips(|m| {
        let handle = insert(m, record);
        if handle == HANDLE {
            return handle;
        }

        if let (Some(shape), Some(hosted)) = (&shape, &hosted)
            && let Some(Op::Shows { handle: h, .. }) = ops.last_mut()
        {
            *h = handle;
            let mut queued = OPS.lock().unwrap_or_else(|e| e.into_inner());
            crate::Graphics::TextureEvents::handle_shows(
                handle,
                key,
                0,
                shape.clone(),
                hosted.clone(),
                None,
            );
            queued.extend(ops);
        }
        handle
    });
    if handle != HANDLE {
        NOTES.with(|n| n.borrow_mut().push((handle, l.memory, l.size as usize)));
    }
    handle
}

pub fn is_loaded(handle: u64) -> bool {
    with_mips(|m| record(m, handle).is_ok_and(|r| r.loaded.is_some()))
}

pub fn field_names(handle: u64, names: bool) {
    with_mips(|m| {
        let Ok(r) = record(m, handle) else { return };
        let Some(l) = r.loaded.as_mut() else { return };
        let first = !l.told;
        l.told = true;
        l.field = names;
        if l.field || l.objects > 0 {
            return;
        }
        if first {
            add(UNNAMED, 1);
        }
        add(LOADED_RELEASED, 1);
        free(m, handle);
    });
}

pub(crate) enum AtHandle {
    Mip,

    Loaded(ID3D12Resource, u32),

    Refused,
}

pub(crate) fn object_asked(handle: u64, words: &[u32; 14], layout: u32) -> AtHandle {
    let hosted = with_mips(|m| {
        let r = match record(m, handle) {
            Ok(r) => r,
            Err(kind) => {
                add(OBJECTS_ASKED, 1);
                premise(kind, || {
                    format!("a resource object asked for at {handle:#x}")
                });
                return Err(AtHandle::Mip);
            }
        };
        if r.loaded.is_none() {
            add(OBJECTS_ASKED, 1);
            return Err(AtHandle::Mip);
        }
        let texinfo = r.range.texinfo;

        let mut asked = crate::Graphics::Resource::placed_desc_key(words);
        if asked[11] == 0 {
            asked[11] = r.key[11];
        }
        if asked != r.key {
            premise(OTHER_DESC, || {
                format!(
                    "a resource object asked for at loaded handle {handle:#x} (texture {texinfo:#x}) with description \
                     {words:x?}, not the handle's {:x?}: refused",
                    r.key
                )
            });
            return Err(AtHandle::Refused);
        }

        const WRITES: [u32; 9] = [2, 3, 4, 8, 10, 20, 23, 26, 29];
        if WRITES.contains(&layout) {
            premise(LAYOUT, || {
                format!(
                    "a resource object asked for at loaded handle {handle:#x} (texture {texinfo:#x}) in layout {layout}, \
                     which writes"
                )
            });
        }
        let Some((_, _, hosted)) = r.shown.clone() else {
            premise(PLACE, || {
                format!(
                    "a resource object asked for at loaded handle {handle:#x}, which has no texture: refused"
                )
            });
            return Err(AtHandle::Refused);
        };
        if let Some(l) = r.loaded.as_mut() {
            l.objects += 1;
        }
        Ok(hosted)
    });
    let hosted = match hosted {
        Ok(hosted) => hosted,
        Err(answer) => return answer,
    };

    match hosted.texture(crate::Graphics::TextureEvents::Maker::Slot) {
        Some(texture) => {
            add(OBJECTS_MADE, 1);
            AtHandle::Loaded(texture.clone(), hosted.rest().0 as u32)
        }
        None => {
            premise(PLACE, || {
                format!(
                    "a resource object asked for at loaded handle {handle:#x}, whose texture the host did not make: refused"
                )
            });
            object_gone(handle);
            AtHandle::Refused
        }
    }
}

pub(crate) fn object_gone(handle: u64) {
    with_mips(|m| {
        let Ok(r) = record(m, handle) else { return };
        let Some(l) = r.loaded.as_mut() else { return };
        l.objects = l.objects.saturating_sub(1);
        if !l.told || l.field || l.objects > 0 {
            return;
        }
        add(LOADED_RELEASED, 1);
        free(m, handle);
    });
}

pub(crate) fn object_mapped(handle: u64) {
    premise(MAPPED, || {
        format!("the resource object at loaded handle {handle:#x} was mapped: given the handle")
    });
}

pub(crate) fn arena_texture(address: u64, view: bool, desc: &[u32; 14]) {
    if crate::Graphics::Finals::in_class(crate::Graphics::Finals::Class::Streamed, address as usize) {
        in_chunk(address, view, desc);
        return;
    }
    ARENA_NOTES.with(|n| {
        let mut n = n.borrow_mut();
        if n.len() == ARENA_NOTED {
            n.pop_front();
        }
        n.push_back((address, view, *desc));
    });
}

pub(crate) fn placed_arena_textures(chunks: &[(usize, usize)]) {
    let notes = ARENA_NOTES.with(|n| std::mem::take(&mut *n.borrow_mut()));
    for (address, view, desc) in notes {
        let at = address as usize;
        if chunks.iter().any(|&(c, n)| at >= c && at - c < n) {
            in_chunk(address, view, &desc);
        }
    }
}

pub(in crate::Graphics::Resources::Mips) fn in_chunk(address: u64, view: bool, desc: &[u32; 14]) {
    let kind = if view { "view" } else { "object" };
    premise(ARENA, || {
        format!("a texture {kind} at {address:#x}, in a resource's chunk, of description {desc:x?}")
    });
    let mut seen = ARENA_SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if seen.len() < ARENA_SAID && seen.insert((view, *desc)) {
        tracing::debug!(
            "mip handles: a texture {kind} in a resource's chunk of a description not seen there before \
             (number {} of at most {ARENA_SAID} said): at {address:#x}, description {desc:x?}",
            seen.len()
        );
    }
}

pub(in crate::Graphics::Resources::Mips) const ARENA_SAID: usize = 64;

pub(in crate::Graphics::Resources::Mips) static ARENA_SEEN: Mutex<BTreeSet<(bool, [u32; 14])>> = Mutex::new(BTreeSet::new());

pub(in crate::Graphics::Resources::Mips) const ARENA_NOTED: usize = 256;

pub(crate) fn sent(handle: u64) {
    with_mips(|m| {
        if let Ok(r) = record(m, handle)
            && let Some(l) = r.loaded.as_mut()
        {
            l.unsent = None;
            l.sent = true;
        }
    });
}
