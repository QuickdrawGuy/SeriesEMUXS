use super::*;

pub(in crate::Mips) struct At {
    pub(in crate::Mips) m: &'static SeriesEmuCore::Title::Mips::Mips,
    pub(in crate::Mips) base: usize,
}

pub(in crate::Mips) static AT: OnceLock<At> = OnceLock::new();

pub(in crate::Mips) fn at() -> &'static At {
    AT.get().expect("set before the replacements are placed")
}

pub(in crate::Mips) const TEXINFO: u64 = 0x1FFF_FFFF_FFFF_FFF8;

pub(in crate::Mips) unsafe fn get<T: Copy>(at: usize) -> T {
    unsafe { (at as *const T).read_unaligned() }
}

pub(in crate::Mips) unsafe fn put<T>(at: usize, value: T) {
    unsafe { (at as *mut T).write_unaligned(value) }
}

#[repr(C, align(16))]
pub(in crate::Mips) struct Block<const N: usize>(pub(in crate::Mips) [u8; N]);

impl<const N: usize> Block<N> {
    pub(in crate::Mips) fn new() -> Self {
        Self([0; N])
    }
    pub(in crate::Mips) fn at(&self) -> usize {
        self.0.as_ptr() as usize
    }

    pub(in crate::Mips) fn at_mut(&mut self) -> usize {
        self.0.as_mut_ptr() as usize
    }
    pub(in crate::Mips) fn u32(&mut self, offset: usize, value: u32) {
        self.0[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    pub(in crate::Mips) fn u64(&mut self, offset: usize, value: u64) {
        self.0[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
    }
    pub(in crate::Mips) fn f32(&mut self, offset: usize, value: f32) {
        self.u32(offset, value.to_bits());
    }
    pub(in crate::Mips) fn get32(&self, offset: usize) -> u32 {
        u32::from_le_bytes(self.0[offset..offset + 4].try_into().expect("four bytes"))
    }
    pub(in crate::Mips) fn get_u16(&self, offset: usize) -> u16 {
        u16::from_le_bytes(self.0[offset..offset + 2].try_into().expect("two bytes"))
    }
    pub(in crate::Mips) fn u16(&mut self, offset: usize, value: u16) {
        self.0[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }
    pub(in crate::Mips) fn get64(&self, offset: usize) -> u64 {
        u64::from_le_bytes(self.0[offset..offset + 8].try_into().expect("eight bytes"))
    }

    pub(in crate::Mips) unsafe fn copy16(&mut self, offset: usize, from: usize) {
        // SAFETY: by the caller.
        let bytes: [u8; 16] = unsafe { get(from) };
        self.0[offset..offset + 16].copy_from_slice(&bytes);
    }
}

impl At {
    pub(in crate::Mips) fn f(&self, rva: usize) -> usize {
        self.base + rva
    }
    pub(in crate::Mips) fn g(&self, rva: usize) -> usize {
        self.base + rva
    }

    pub(in crate::Mips) unsafe fn call0(&self, rva: usize) -> u64 {
        // SAFETY: by the caller.
        let f: extern "system" fn() -> u64 = unsafe { std::mem::transmute(self.f(rva)) };
        f()
    }

    pub(in crate::Mips) unsafe fn call1(&self, rva: usize, a: u64) -> u64 {
        // SAFETY: by the caller.
        let f: extern "system" fn(u64) -> u64 = unsafe { std::mem::transmute(self.f(rva)) };
        f(a)
    }

    pub(in crate::Mips) unsafe fn call2(&self, rva: usize, a: u64, b: u64) -> u64 {
        // SAFETY: by the caller.
        let f: extern "system" fn(u64, u64) -> u64 = unsafe { std::mem::transmute(self.f(rva)) };
        f(a, b)
    }

    pub(in crate::Mips) unsafe fn call3(&self, rva: usize, a: u64, b: u64, c: u64) -> u64 {
        // SAFETY: by the caller.
        let f: extern "system" fn(u64, u64, u64) -> u64 =
            unsafe { std::mem::transmute(self.f(rva)) };
        f(a, b, c)
    }

    pub(in crate::Mips) unsafe fn call4(&self, rva: usize, a: u64, b: u64, c: u64, d: u64) -> u64 {
        // SAFETY: by the caller.
        let f: extern "system" fn(u64, u64, u64, u64) -> u64 =
            unsafe { std::mem::transmute(self.f(rva)) };
        f(a, b, c, d)
    }

    pub(in crate::Mips) fn pool_release(&self, bytes: u64) {
        // SAFETY: `xmem_stream_pool_release(bytes)`.
        unsafe { self.call1(self.m.calls.pool_release, bytes) };
    }
    pub(in crate::Mips) fn round_size(&self, bytes: u32) -> u32 {
        // SAFETY: `xmem_mip_round_alloc_size(bytes) -> bytes`.
        unsafe { self.call1(self.m.calls.round_size, u64::from(bytes)) as u32 }
    }
    pub(in crate::Mips) fn name_hash(&self, texinfo: usize) -> u64 {
        // SAFETY: `tex_mip_texinfo_name_hash(texinfo)`.
        unsafe { self.call1(self.m.calls.name_hash, texinfo as u64) }
    }

    pub(in crate::Mips) fn read(&self, texinfo: usize, entry: u32, extra: u32, destination: *mut u8, size: u32) {
        let c = &self.m.calls;
        // SAFETY: app texinfo; `tex_mip_file_offset_q(texinfo, entry)`,

        unsafe {
            let offset = self
                .call2(c.file_offset, texinfo as u64, u64::from(entry))
                .wrapping_add(u64::from(extra));
            let file = self.call1(c.file_object, u64::from(get::<u8>(texinfo + 4)));
            let f: extern "system" fn(u64, u64, u64, u64, u64) -> u64 =
                std::mem::transmute(self.f(c.read));
            f(file, offset, destination as u64, 0, u64::from(size));
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::Mips) fn read_for(
        &self,
        handle: u64,
        wants: bool,
        texinfo: usize,
        entry: u32,
        extra: u32,
        offset: u32,
        size: u32,
    ) {
        if wants {
            self.read(
                texinfo,
                entry,
                extra,
                layer::read_into(handle, u64::from(offset), u64::from(size)),
                size,
            );
        } else {
            layer::not_read(u64::from(size));
        }
    }
    pub(in crate::Mips) fn take_storage(&self, texture: u64, from: u64) {
        // SAFETY: `tex_take_storage_or_release_deferred_q(texture, from)`.
        unsafe { self.call2(self.m.calls.take_storage, texture, from) };
    }
    pub(in crate::Mips) fn release_ref(&self, texture: u64) {
        // SAFETY: `tex_release_ref(texture)`.
        unsafe { self.call1(self.m.calls.release_ref, texture) };
    }
    pub(in crate::Mips) fn set_min_mip(&self, texture: u64, first: u32) {
        // SAFETY: `desc_texture_srv_set_min_mip(texture, 2, first)`.
        unsafe { self.call3(self.m.calls.set_min_mip, texture, 2, u64::from(first)) };
    }
    pub(in crate::Mips) fn slot_set_min_mip(&self, texinfo: usize, first: u32) {
        // SAFETY: `tex_mip_slot_srv_set_min_mip(slot index, first)`.
        unsafe {
            self.call2(
                self.m.calls.slot_set_min_mip,
                u64::from(get::<u16>(texinfo + 6)),
                u64::from(first),
            )
        };
    }

    pub(in crate::Mips) fn create_texture(&self, owner: u64, class: Class, address: u64, view_size: u64) -> u64 {
        let mut placement = Block::<48>::new();
        placement.u64(0x10, address);
        placement.u64(0x18, view_size);
        let clear = Block::<16>::new();
        // SAFETY: app function of ten arguments; the blocks live

        unsafe {
            let f: extern "system" fn(u64, u64, u64, u64, u64, u64, u64, u64, u64, u64) -> u64 =
                std::mem::transmute(self.f(self.m.calls.create_texture));
            f(
                owner,
                class.desc() as u64,
                1,
                2,
                placement.at() as u64,
                8,
                0,
                clear.at() as u64,
                0,
                0,
            )
        }
    }

    pub(in crate::Mips) fn d3d_desc(&self, out: &mut Block<56>, desc: usize, bind: u16) {
        // SAFETY: app description at `desc`; `out` 56 bytes.
        unsafe {
            self.call4(
                self.m.calls.d3d_desc,
                out.at_mut() as u64,
                desc as u64,
                u64::from(bind),
                1,
            )
        };
    }
    pub(in crate::Mips) fn tracked(&self, texture: usize) -> bool {
        // SAFETY: app texture and its global.
        unsafe {
            get::<u16>(texture + 0x12).wrapping_sub(1) < get::<u16>(self.g(self.m.globals.tracked))
        }
    }
    pub(in crate::Mips) fn class(&self, texinfo: usize) -> Class {
        // SAFETY: app texinfo.
        let key = unsafe { get::<u32>(texinfo) };
        Class(self.g(self.m.globals.classes) + 56 * (key as usize & 0xFFF))
    }

    pub(in crate::Mips) fn content(&self, texinfo: usize) -> Option<layer::Content> {
        // SAFETY: app texinfo and its array of file records.
        unsafe {
            let file = get::<usize>(
                self.g(self.m.globals.files) + 8 * usize::from(get::<u8>(texinfo + 4)),
            );
            if file == 0 {
                return None;
            }
            let first = get::<usize>(file);
            let index = texinfo.checked_sub(first)? & 0x7_FFFF_FFF8;
            Some(layer::Content {
                path: get::<u32>(file + 36),
                index: (index / 8) as u32,
            })
        }
    }
    pub(in crate::Mips) fn slot(&self, texinfo: usize) -> Slot {
        // SAFETY: app slot array (a pointer to it) and texinfo.
        unsafe {
            Slot(
                get::<usize>(self.g(self.m.globals.slots))
                    + 16 * usize::from(get::<u16>(texinfo + 6)),
            )
        }
    }
}

#[derive(Clone, Copy)]
pub(in crate::Mips) struct Class(pub(in crate::Mips) usize);

impl Class {
    pub(in crate::Mips) fn word(self, offset: usize) -> u16 {
        // SAFETY: inside app class entry.
        unsafe { get(self.0 + offset) }
    }
    pub(in crate::Mips) fn key(self) -> u32 {
        // SAFETY: as above.
        unsafe { get(self.0) }
    }
    pub(in crate::Mips) fn d1(self) -> u32 {
        // SAFETY: as above.
        unsafe { get(self.0 + 4) }
    }
    pub(in crate::Mips) fn n(self) -> u32 {
        (self.d1() >> 24) & 7
    }

    pub(in crate::Mips) fn late_view(self) -> bool {
        self.d1() & 0x800_0000 != 0
    }

    pub(in crate::Mips) fn entries(self) -> u32 {
        (self.d1() & 7) + u32::from(self.key() >= 0x1000_0000)
    }

    pub(in crate::Mips) fn first(self, k: u32) -> u32 {
        self.entries().wrapping_sub(k)
    }

    pub(in crate::Mips) fn offset(self, entry: u32) -> u16 {
        self.word(24 + 2 * entry as usize)
    }
    pub(in crate::Mips) fn pages(self, entry: u32) -> u16 {
        self.word(32 + 2 * entry as usize)
    }
    pub(in crate::Mips) fn slices(self) -> u16 {
        self.word(40)
    }
    pub(in crate::Mips) fn stride(self) -> u16 {
        self.word(42)
    }

    pub(in crate::Mips) fn size(self) -> u32 {
        // SAFETY: inside the class entry.
        unsafe { get(self.0 + 44) }
    }
    pub(in crate::Mips) fn base(self) -> u16 {
        self.word(48)
    }
    pub(in crate::Mips) fn desc(self) -> usize {
        self.0 + 8
    }
}

#[derive(Clone, Copy)]
pub(in crate::Mips) struct Slot(pub(in crate::Mips) usize);

impl Slot {
    pub(in crate::Mips) fn texture(self) -> u64 {
        // SAFETY: app slot.
        unsafe { get(self.0) }
    }
    pub(in crate::Mips) fn set_texture(self, texture: u64) {
        // SAFETY: as above.
        unsafe { put(self.0, texture) }
    }
    pub(in crate::Mips) fn dword8(self) -> u32 {
        // SAFETY: as above.
        unsafe { get(self.0 + 8) }
    }
    pub(in crate::Mips) fn pending(self) -> &'static AtomicU8 {
        // SAFETY: app byte, which it changes with locked

        unsafe { &*((self.0 + 11) as *const AtomicU8) }
    }
    pub(in crate::Mips) fn requested(self) -> u8 {
        // SAFETY: as above.
        unsafe { get(self.0 + 12) }
    }
    pub(in crate::Mips) fn set_requested(self, levels: u32) {
        // SAFETY: as above.
        unsafe { put(self.0 + 12, levels as u8) }
    }
    pub(in crate::Mips) fn resident(self) -> u8 {
        // SAFETY: as above.
        unsafe { get(self.0 + 14) }
    }
    pub(in crate::Mips) fn set_resident(self, levels: u32) {
        // SAFETY: as above.
        unsafe { put(self.0 + 14, levels as u8) }
    }

    pub(in crate::Mips) fn shown(self, class: Class) -> u32 {
        let levels = self.requested().min(self.resident());
        if levels != 0 {
            class.first(u32::from(levels))
        } else {
            15
        }
    }
}

#[derive(Clone, Copy)]
pub(in crate::Mips) struct Entry(pub(in crate::Mips) usize);

impl Entry {
    pub(in crate::Mips) fn levels(self) -> u64 {
        // SAFETY: app job entry.
        unsafe { get(self.0) }
    }
    pub(in crate::Mips) fn texinfo(self) -> usize {
        (self.levels() & TEXINFO) as usize
    }
    pub(in crate::Mips) fn cur(self) -> u32 {
        (self.levels() & 7) as u32
    }
    pub(in crate::Mips) fn wanted(self) -> u32 {
        (self.levels() >> 61) as u32
    }
    pub(in crate::Mips) fn memory(self) -> u64 {
        // SAFETY: as above.
        unsafe { get(self.0 + 8) }
    }
    pub(in crate::Mips) fn set_memory(self, memory: u64) {
        // SAFETY: as above.
        unsafe { put(self.0 + 8, memory) }
    }
}

pub(in crate::Mips) fn memory(texture: u64) -> u64 {
    // SAFETY: app texture.
    unsafe { get(texture as usize + 0x18) }
}

pub(in crate::Mips) fn set_memory(texture: u64, value: u64) {
    // SAFETY: app texture.
    unsafe { put(texture as usize + 0x18, value) }
}

#[derive(Clone, Copy)]
pub(in crate::Mips) enum Warn {
    NotHandle,

    SmallCount,

    AddressOfHandle,

    ViewOfHandle,

    Reader,

    ReaderImage,

    LoadedMemory,

    LoadedImage,

    LoadedCopy,

    ViewLayout,

    RampTexture,
}

pub(in crate::Mips) static WARNED: [AtomicBool; 11] = [const { AtomicBool::new(false) }; 11];

pub(in crate::Mips) fn warn(kind: Warn, what: impl FnOnce() -> String) {
    if !WARNED[kind as usize].swap(true, Ordering::Relaxed) {
        tracing::warn!("mips: {}", what());
    }
}

pub(in crate::Mips) fn unreached(address: u64, what: &str) -> ! {
    tracing::error!(
        "mips: app branch at {address:#x} was reached ({what}), which is not transcribed; stopping"
    );
    std::process::abort()
}

pub(in crate::Mips) static SMALL: LazyLock<Mutex<HashMap<u64, u32>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

pub(in crate::Mips) static CPU_READ: LazyLock<Mutex<HashSet<u64>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

pub(in crate::Mips) fn small(size: u32) -> bool {
    size as u16 != 0
}

pub(in crate::Mips) fn hand_out(
    t: &At,
    kind: Kind,
    texinfo: usize,
    class: Class,
    first: u32,
    size: u32,
    hash: u64,
) -> u64 {
    let mut desc = Block::<56>::new();
    t.d3d_desc(&mut desc, class.desc(), 8);
    let cpu_read = hash == t.m.globals.readback_hash;

    let d = class.desc();
    // SAFETY: the class entry's description.
    let (array, dim, levels, flags12, flags13) = unsafe {
        (
            get::<u16>(d + 4),
            get::<u8>(d + 6),
            get::<u8>(d + 0xA),
            get::<u8>(d + 0xC),
            get::<i8>(d + 0xD),
        )
    };
    let shifted = kind == Kind::Whole
        && dim == 2
        && array < 7
        && flags13 >= 0
        && flags12 & 0x10 == 0
        && first != u32::from(levels).wrapping_sub(1);
    let range = Range {
        kind,
        texinfo,
        // SAFETY: the class entry's first qword.
        class: unsafe { get(class.0) },
        desc: std::array::from_fn(|i| desc.get32(4 * i)),
        first,
        size: u64::from(size),
        cpu_read,
        shifted,
        content: t.content(texinfo),
    };
    let handle = layer::hand_out(&range);
    if cpu_read {
        CPU_READ
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(handle);
    }
    handle
}

pub(in crate::Mips) fn hand_out_whole(
    t: &At,
    texinfo: usize,
    class: Class,
    first: u32,
    size: u32,
    hash: u64,
    counter: &mut i32,
) -> u64 {
    let handle = hand_out(t, Kind::Whole, texinfo, class, first, size, hash);
    if small(size) {
        SMALL
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(handle, size);
        *counter = counter.wrapping_add(size as i32);
    }
    handle
}
