use super::*;

const PAGE_SHIFT: u32 = PAGE.trailing_zeros();
const SLOT_SHIFT: u32 = SLOT.trailing_zeros();

impl State {
    pub(in crate::Graphics::MemoryManagement::Pager) fn new(base: usize, pages: u32) -> State {
        State {
            base,
            pages,
            buddy: Buddy::new(pages),
            blocks: BTreeMap::new(),
            small: BTreeMap::new(),
            runs: std::array::from_fn(|_| std::array::from_fn(|_| BTreeSet::new())),
            resting: Vec::new(),
            counted: 0,
        }
    }

    #[inline(always)]
    pub(in crate::Graphics::MemoryManagement::Pager) fn address(&self, page: u32) -> usize {
        self.base + ((page as usize) << PAGE_SHIFT)
    }

    #[inline(always)]
    pub(in crate::Graphics::MemoryManagement::Pager) fn page_of(&self, address: usize) -> Option<u32> {
        let off = address.checked_sub(self.base)?;
        let page = (off >> PAGE_SHIFT) as u32;
        (page < self.pages).then_some(page)
    }

    #[inline]
    pub(in crate::Graphics::MemoryManagement::Pager) fn written(
        &self,
        page: u32,
        order: usize,
    ) -> bool {
        let Some(f) = IN_FLIGHT.get() else {
            return false;
        };
        let started = std::time::Instant::now();
        let written = f(self.address(page), PAGE << order);
        add(IN_FLIGHT_ASKS, 1);
        add(IN_FLIGHT_NS, started.elapsed().as_nanos() as u64);
        written
    }

    #[inline]
    pub(in crate::Graphics::MemoryManagement::Pager) fn give(
        &mut self,
        page: u32,
        order: usize,
        committed: u32,
    ) {
        if self.written(page, order) {
            self.resting.push((page, order, committed));
            add(RESTED, 1);
        } else {
            self.decommit(page, committed);
            self.buddy.give(page, order);
        }
    }

    #[inline]
    pub(in crate::Graphics::MemoryManagement::Pager) fn settle(&mut self) {
        if self.resting.is_empty() {
            return;
        }
        self.settle_slow();
    }

    #[cold]
    #[inline(never)]
    fn settle_slow(&mut self) {
        let mut write = 0usize;
        for read in 0..self.resting.len() {
            let (page, order, committed) = self.resting[read];
            if self.written(page, order) {
                self.resting[write] = (page, order, committed);
                write += 1;
            } else {
                self.decommit(page, committed);
                self.buddy.give(page, order);
            }
        }
        self.resting.truncate(write);
    }

    pub(in crate::Graphics::MemoryManagement::Pager) fn commit(&self, page: u32, pages: u32) -> bool {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, PAGE_READWRITE, VirtualAlloc};
        let _zone = crate::Profiling::zone_fine!("streamed: arena pages committed");
        let started = std::time::Instant::now();
        let (at, len) = (self.address(page), (pages as usize) << PAGE_SHIFT);
        // SAFETY: inside our reserved arena.
        let done = unsafe { VirtualAlloc(at as *const _, len, MEM_COMMIT, PAGE_READWRITE) };
        add(SYSTEM_NS, started.elapsed().as_nanos() as u64);
        if done.is_null() {
            tracing::error!(
                at = format_args!("{at:#x}"),
                len = format_args!("{len:#x}"),
                error = std::io::Error::last_os_error().to_string(),
                "streamed memory: the host refused to commit pages of the arena; the hand-out is refused"
            );
            return false;
        }
        add(COMMITS, 1);
        COMMITTED.fetch_add(len as u64, Relaxed);
        true
    }

    pub(in crate::Graphics::MemoryManagement::Pager) fn decommit(&self, page: u32, pages: u32) {
        use windows_sys::Win32::System::Memory::{MEM_DECOMMIT, VirtualFree};
        let _zone = crate::Profiling::zone_fine!("streamed: arena pages decommitted");
        let started = std::time::Instant::now();
        let (at, len) = (self.address(page), (pages as usize) << PAGE_SHIFT);
        // SAFETY: pages inside our reserved arena that are no longer handed out.
        let done = unsafe { VirtualFree(at as *mut _, len, MEM_DECOMMIT) } != 0;
        add(SYSTEM_NS, started.elapsed().as_nanos() as u64);
        if !done {
            tracing::error!(
                at = format_args!("{at:#x}"),
                len = format_args!("{len:#x}"),
                error = std::io::Error::last_os_error().to_string(),
                "streamed memory: the host refused to decommit pages of the arena; they stay committed"
            );
            return;
        }
        add(DECOMMITS, 1);
        COMMITTED.fetch_sub(len as u64, Relaxed);
    }

    pub(in crate::Graphics::MemoryManagement::Pager) fn block(
        &mut self,
        bytes: u64,
        kind: Kind,
    ) -> Option<usize> {
        let order = order_for(bytes);
        self.settle();
        let Some(page) = self.buddy.take(order) else {
            add(REFUSED_ROOM, 1);
            return None;
        };
        let rounded = round64k(bytes);
        let committed = (rounded >> PAGE_SHIFT) as u32;
        if !self.commit(page, committed) {
            self.buddy.give(page, order);
            add(REFUSED_ROOM, 1);
            return None;
        }
        self.blocks.insert(
            page,
            Block {
                order: order as u8,
                kind,
                committed,
            },
        );
        self.counted += rounded;
        Some(self.address(page))
    }

    pub(in crate::Graphics::MemoryManagement::Pager) fn unblock(
        &mut self,
        address: usize,
        bytes: u64,
        kind: Kind,
        what: &str,
    ) -> Option<Block> {
        let page = self
            .page_of(address)
            .filter(|&p| self.address(p) == address);
        let Some((page, b)) = page.and_then(|p| Some((p, *self.blocks.get(&p)?))) else {
            breach(format_args!(
                "{what}: {address:#x}+{bytes:#x} is no block handed out; nothing is given back"
            ));
            return None;
        };
        let rounded = round64k(bytes);
        let span = PAGE << b.order;
        if b.kind != kind || span < rounded as usize {
            breach(format_args!(
                "{what}: {address:#x}+{bytes:#x} does not match the block handed out there ({:?}, {:#x} bytes); \
                 nothing is given back",
                b.kind, span
            ));
            return None;
        }
        self.blocks.remove(&page);
        self.give(page, b.order as usize, b.committed);
        self.counted = self.counted.saturating_sub(rounded);

        crate::Graphics::Pieces::released(address, span);
        crate::Graphics::RayTracing::released(address, span);
        Some(b)
    }

    #[inline]
    pub(in crate::Graphics::MemoryManagement::Pager) fn index(
        &mut self,
        page: u32,
        s: Small,
        on: bool,
    ) {
        let run = if s.used == u16::MAX {
            0
        } else {
            longest_free(s.used).1
        } as usize;
        if run == 0 {
            return;
        }
        let set = &mut self.runs[usize::from(s.gpu)][run];
        if on {
            set.insert(page);
        } else {
            set.remove(&page);
        }
    }

    #[inline]
    pub(in crate::Graphics::MemoryManagement::Pager) fn set_small(&mut self, page: u32, s: Small) {
        if let Some(old) = self.small.insert(page, s) {
            self.index(page, old, false);
        }
        self.index(page, s, true);
    }

    pub(in crate::Graphics::MemoryManagement::Pager) fn slots(
        &mut self,
        t: &Locked,
        n: u32,
        gpu: bool,
    ) -> Option<usize> {
        if n <= 15 {
            let found = (n as usize..=16)
                .filter_map(|run| self.runs[usize::from(gpu)][run].first().copied())
                .min();
            if let Some(page) = found {
                let mut s = self.small[&page];
                let slot =
                    first_fit(s.used, n).expect("a page indexed by its longest free run has it");
                s.used |= (((1u32 << n) - 1) as u16) << slot;
                self.set_small(page, s);
                return Some(self.address(page) + ((slot as usize) << SLOT_SHIFT));
            }
        }
        if t.used() == t.budget() {
            add(REFUSED_BUDGET, 1);
            return None;
        }
        self.settle();
        let Some(page) = self.buddy.take(0) else {
            add(REFUSED_ROOM, 1);
            return None;
        };
        if !self.commit(page, 1) {
            self.buddy.give(page, 0);
            add(REFUSED_ROOM, 1);
            return None;
        }
        t.set_used(t.used() + PAGE as u64);
        self.counted += PAGE as u64;
        self.set_small(
            page,
            Small {
                gpu,
                used: ((1u32 << n) - 1) as u16,
            },
        );
        add(SMALL_PAGES, 1);
        Some(self.address(page))
    }

    pub(in crate::Graphics::MemoryManagement::Pager) fn unslot(
        &mut self,
        t: &Locked,
        address: usize,
        n: u32,
        what: &str,
    ) {
        let Some(page) = self.page_of(address) else {
            breach(format_args!(
                "{what}: {address:#x} is outside the arena; nothing is given back"
            ));
            return;
        };
        let slot = ((address - self.address(page)) >> SLOT_SHIFT) as u32;
        if n == 0 || slot + n > 16 || (address & (SLOT - 1)) != 0 {
            breach(format_args!(
                "{what}: {n} slots from {address:#x} do not lie in one small page; nothing is given back"
            ));
            return;
        }
        let mut s = match self.small.get(&page).copied() {
            Some(s) => s,
            None => match self.blocks.get(&page) {
                Some(b) if b.order == 0 => {
                    let gpu = b.kind == Kind::Gpu;
                    self.blocks.remove(&page);
                    let s = Small {
                        gpu,
                        used: u16::MAX,
                    };
                    self.set_small(page, s);
                    add(MADE_SMALL, 1);
                    s
                }
                _ => {
                    breach(format_args!(
                        "{what}: {n} slots from {address:#x}, a page that is no small page; nothing is given back"
                    ));
                    return;
                }
            },
        };
        let mask = (((1u32 << n) - 1) as u16) << slot;
        if (s.used & mask) != mask {
            breach(format_args!(
                "{what}: {n} slots from {address:#x}, of which some were not handed out (page {:#06x}); nothing is \
                 given back",
                s.used
            ));
            return;
        }
        let old = s;
        s.used &= !mask;

        crate::Graphics::Pieces::released(address, (n as usize) << SLOT_SHIFT);
        crate::Graphics::RayTracing::released(address, (n as usize) << SLOT_SHIFT);
        if s.used != 0 {
            self.set_small(page, s);
            return;
        }
        self.index(page, old, false);
        self.small.remove(&page);
        self.give(page, 0, 1);
        t.set_used(t.used().wrapping_sub(PAGE as u64));
        self.counted = self.counted.saturating_sub(PAGE as u64);
        add(SMALL_EMPTIED, 1);

        let at = self.address(page);
        crate::Graphics::TextureEvents::unmapped(at, PAGE);
    }
}

#[inline(always)]
pub(in crate::Graphics::MemoryManagement::Pager) unsafe fn chunk(map: *mut u8, i: usize) -> *mut u64 {
    // SAFETY: caller upholds resource-map layout contract.
    unsafe { map.add(16 + 24 * i).cast::<u64>() }
}

pub unsafe fn alloc_map(map: *mut u8) -> bool {
    let t = Locked::take();
    // SAFETY: valid map header per contract.
    let (virtuals, physicals) =
        unsafe { (usize::from(map.read()), usize::from(map.add(1).read())) };
    let count = virtuals + physicals;
    // SAFETY: valid map chunk array per contract.
    let size = |i: usize| unsafe { chunk(map, i).add(2).read_unaligned() };

    let (mut slots, mut blocks) = (0u32, 0u64);
    for i in 0..count {
        let s = size(i);
        if s.wrapping_add(4095) < 0x10000 {
            slots = slots.wrapping_add((s.wrapping_add(4095) & 0xF000) as u32);
        } else {
            blocks = blocks.wrapping_add(round64k(s));
        }
    }
    let total = blocks.wrapping_add(u64::from(slots.wrapping_add(0xFFFF) & 0xFFFF_0000));
    if t.used().wrapping_add(total) > t.budget() {
        t.starve();
        add(REFUSED_BUDGET, 1);
        return false;
    }
    let mut g = state();
    let Some(st) = g.as_mut() else {
        breach(format_args!(
            "a resource map's hand-out before the arena was opened; it is refused"
        ));
        return false;
    };
    let mut done = 0;
    for i in 0..count {
        let s = size(i);
        let gpu = i >= virtuals;
        let at = if s < BIG {
            st.slots(&t, slots_for(s), gpu)
        } else {
            st.block(round64k(s), if gpu { Kind::Gpu } else { Kind::Cpu })
        };
        let Some(at) = at else { break };
        // SAFETY: valid chunk slot.
        unsafe { chunk(map, i).add(1).write_unaligned(at as u64) };
        done += 1;
    }
    if done < count {
        for i in (0..done).rev() {
            let s = size(i);
            // SAFETY: valid chunk slot written above.
            let at = unsafe { chunk(map, i).add(1).read_unaligned() } as usize;
            if s < BIG {
                st.unslot(&t, at, slots_for(s), "a refused map's hand-out back");
            } else {
                let kind = if i >= virtuals { Kind::Gpu } else { Kind::Cpu };
                let _ = st.unblock(at, round64k(s), kind, "a refused map's hand-out back");
            }
        }
        add(REFUSED_MAPS, 1);
        return false;
    }
    for i in 0..count {
        let s = size(i);
        let gpu = i >= virtuals;
        if s >= BIG {
            t.set_used(t.used().wrapping_add(round64k(s)));
            add(if gpu { BLOCKS_GPU } else { BLOCKS_CPU }, 1);
        } else {
            add(if gpu { SLOTS_GPU } else { SLOTS_CPU }, 1);
        }
    }
    t.peak();
    // SAFETY: writes first chunk address to map base field per contract.
    unsafe {
        map.add(8)
            .cast::<u64>()
            .write_unaligned(map.add(24).cast::<u64>().read_unaligned());
    }
    true
}

#[inline(always)]
pub(in crate::Graphics::MemoryManagement::Pager) fn slots_for(size: u64) -> u32 {
    (size.wrapping_add(4095) >> 12).clamp(1, 16) as u32
}

pub unsafe fn free_map(map: *mut u8) {
    let t = Locked::take();
    // SAFETY: valid map header per contract.
    let (mut virtuals, physicals, kept) = unsafe {
        (
            usize::from(map.read()),
            usize::from(map.add(1).read()),
            map.add(2).cast::<u16>().read_unaligned(),
        )
    };
    // SAFETY: valid map chunks per contract.
    let field = |i: usize, f: usize| unsafe { chunk(map, i).add(f).read_unaligned() };
    let mut g = state();
    let Some(st) = g.as_mut() else {
        breach(format_args!(
            "a resource map's release before the arena was opened; nothing is given back"
        ));
        return;
    };

    let first_physical = virtuals;
    if kept != 0 && virtuals != 0 {
        let i = virtuals - 1;
        let (at, size) = (field(i, 1) as usize, field(i, 2));
        trim(st, &t, at, size, kept);
        virtuals -= 1;
    } else if kept != 0 {
        breach(format_args!(
            "a map with a page count and no virtual chunk; the count is not read"
        ));
    }
    if kept != 0 && physicals != 0 {
        breach(format_args!(
            "a map with a page count and {physicals} physical chunks: app release walks its chunks from the \
             first to one before the last, as here"
        ));
    }
    for i in 0..virtuals + physicals {
        let (at, size) = (field(i, 1) as usize, field(i, 2));
        let gpu = i >= first_physical;
        if size < BIG {
            st.unslot(&t, at, slots_for(size), "a map's small chunk");
            add(
                if gpu {
                    FREED_SLOTS_GPU
                } else {
                    FREED_SLOTS_CPU
                },
                1,
            );
            continue;
        }
        let bytes = round64k(size);
        if st
            .unblock(
                at,
                bytes,
                if gpu { Kind::Gpu } else { Kind::Cpu },
                "a map's chunk",
            )
            .is_none()
        {
            continue;
        }
        t.set_used(t.used().wrapping_sub(bytes));
        add(if gpu { FREED_GPU } else { FREED_CPU }, 1);
        if gpu {
            crate::Graphics::TextureEvents::unmapped(at, bytes as usize);
        }
    }
}

pub(in crate::Graphics::MemoryManagement::Pager) fn trim(
    st: &mut State,
    t: &Locked,
    at: usize,
    size: u64,
    kept: u16,
) {
    add(TRIMS, 1);
    let keep = (u64::from(kept) << 12).wrapping_add(0xFFFF) & 0x1FFF_0000;
    let gone = (size.wrapping_add(4095) & !0xFFFF).wrapping_sub(keep);
    if size >= BIG {
        let Some(page) = st.page_of(at).filter(|&p| st.address(p) == at) else {
            breach(format_args!(
                "a trim of {at:#x}+{size:#x}, which is no block; nothing is given back"
            ));
            return;
        };
        let Some(b) = st.blocks.get(&page).copied() else {
            breach(format_args!(
                "a trim of {at:#x}+{size:#x}, which is no block; nothing is given back"
            ));
            return;
        };
        if b.order != 0 || gone != 0 {
            breach(format_args!(
                "a trim of {at:#x}+{size:#x} to {kept} slots, a block of {} pages: not a shape the title makes; the \
                 chunk is kept whole",
                1u32 << b.order
            ));
            return;
        }
        if (kept & 0xF) != 0 {
            st.unslot(
                t,
                at + (usize::from(kept) << 12),
                16 - u32::from(kept & 0xF),
                "a trim",
            );
        }
        return;
    }

    if gone != 0 {
        breach(format_args!(
            "a trim of the small chunk {at:#x}+{size:#x} to {kept} slots, which app release would mishandle; \
             its slots past those go back"
        ));
    }
    let n = slots_for(size);
    if u32::from(kept) < n {
        st.unslot(
            t,
            at + (usize::from(kept) << 12),
            n - u32::from(kept),
            "a trim of a small chunk",
        );
    }
}

#[cold]
#[inline(never)]
pub(in crate::Graphics::MemoryManagement::Pager) fn breach(what: std::fmt::Arguments) {
    const SAID: u64 = 64;
    let n = BREACHES.fetch_add(1, Relaxed);
    if n < SAID {
        tracing::error!(
            "streamed memory: {what} (an invariant of the allocator broken; {} so far)",
            n + 1
        );
    } else if n == SAID {
        tracing::error!(
            "streamed memory: further broken invariants are counted in the report only"
        );
    }
}

pub(in crate::Graphics::MemoryManagement::Pager) const BLOCKS_CPU: usize = 0;
pub(in crate::Graphics::MemoryManagement::Pager) const BLOCKS_GPU: usize = 1;
pub(in crate::Graphics::MemoryManagement::Pager) const SLOTS_CPU: usize = 2;
pub(in crate::Graphics::MemoryManagement::Pager) const SLOTS_GPU: usize = 3;
pub(in crate::Graphics::MemoryManagement::Pager) const FREED_CPU: usize = 5;
pub(in crate::Graphics::MemoryManagement::Pager) const FREED_GPU: usize = 6;
pub(in crate::Graphics::MemoryManagement::Pager) const FREED_SLOTS_CPU: usize = 7;
pub(in crate::Graphics::MemoryManagement::Pager) const FREED_SLOTS_GPU: usize = 8;
pub(in crate::Graphics::MemoryManagement::Pager) const SMALL_PAGES: usize = 10;
pub(in crate::Graphics::MemoryManagement::Pager) const SMALL_EMPTIED: usize = 11;
pub(in crate::Graphics::MemoryManagement::Pager) const MADE_SMALL: usize = 12;
pub(in crate::Graphics::MemoryManagement::Pager) const TRIMS: usize = 13;
pub(in crate::Graphics::MemoryManagement::Pager) const REFUSED_BUDGET: usize = 14;
pub(in crate::Graphics::MemoryManagement::Pager) const REFUSED_MAPS: usize = 15;
pub(in crate::Graphics::MemoryManagement::Pager) const REFUSED_ROOM: usize = 16;
pub(in crate::Graphics::MemoryManagement::Pager) const RESTED: usize = 21;
pub(in crate::Graphics::MemoryManagement::Pager) const COMMITS: usize = 22;
pub(in crate::Graphics::MemoryManagement::Pager) const DECOMMITS: usize = 23;
pub(in crate::Graphics::MemoryManagement::Pager) const SYSTEM_NS: usize = 24;
pub(in crate::Graphics::MemoryManagement::Pager) const IN_FLIGHT_ASKS: usize = 25;
pub(in crate::Graphics::MemoryManagement::Pager) const IN_FLIGHT_NS: usize = 26;
pub(in crate::Graphics::MemoryManagement::Pager) const COUNTS: usize = 27;

pub(in crate::Graphics::MemoryManagement::Pager) static FRAME: [AtomicU64; COUNTS] =
    [const { AtomicU64::new(0) }; COUNTS];

pub(in crate::Graphics::MemoryManagement::Pager) static BREACHES: AtomicU64 = AtomicU64::new(0);
pub(in crate::Graphics::MemoryManagement::Pager) static COMMITTED: AtomicU64 = AtomicU64::new(0);
