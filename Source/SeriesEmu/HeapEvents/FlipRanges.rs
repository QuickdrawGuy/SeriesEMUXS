use super::*;

pub(in crate::HeapEvents) static TABLE: OnceLock<(HeapEvents, usize)> = OnceLock::new();

pub(in crate::HeapEvents) static ORIGINALS: [AtomicUsize; 18] = [const { AtomicUsize::new(0) }; 18];

pub(in crate::HeapEvents) const WRITEBACK: usize = 0;

pub(in crate::HeapEvents) const FLIP: usize = 1;

pub(in crate::HeapEvents) const ENQUEUE_LISTS: usize = 2;

pub(in crate::HeapEvents) const ENQUEUE_BATCH: usize = 3;

pub(in crate::HeapEvents) const KICK: usize = 4;

pub(in crate::HeapEvents) const KICK_ASYNC: usize = 5;

pub(in crate::HeapEvents) const END_PHASE_SUBMIT: usize = 6;

pub(in crate::HeapEvents) const MATERIAL_CREATE: usize = 7;

pub(in crate::HeapEvents) const MATERIAL_SET_PARAM: usize = 8;

pub(in crate::HeapEvents) const MATERIAL_SET_TEXTURE: usize = 9;

pub(in crate::HeapEvents) const MATERIAL_REBUILD_TEXTURES: usize = 10;

pub(in crate::HeapEvents) const MATERIAL_BIND: usize = 11;

pub(in crate::HeapEvents) const RECORD_REBUILD: usize = 12;

pub(in crate::HeapEvents) const DRAWPACKET_BUILD: usize = 13;

pub(in crate::HeapEvents) const DISCARD_BATCH: usize = 14;

pub(in crate::HeapEvents) const VIEW_FINISH: usize = 15;

pub(in crate::HeapEvents) const MATERIAL_COPY_PARAM: usize = 16;

pub(in crate::HeapEvents) unsafe fn original<F: Copy>(row: usize) -> F {
    let at = ORIGINALS[row].load(Ordering::Acquire);
    // SAFETY: by the contract, a function pointer of type `F`.
    unsafe { std::mem::transmute_copy(&at) }
}

pub(in crate::HeapEvents) unsafe fn load<T: Copy>(address: usize) -> T {
    // SAFETY: by the contract.
    unsafe { (address as *const T).read_unaligned() }
}

pub(in crate::HeapEvents) unsafe fn global<T: Copy>(address: usize) -> T {
    // SAFETY: by the contract.
    unsafe { (address as *const T).read_volatile() }
}

pub(in crate::HeapEvents) static SEEN: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];

pub(in crate::HeapEvents) const WALK_STOPPED: usize = 0;

pub(in crate::HeapEvents) const OUTSIDE: usize = 1;

pub(in crate::HeapEvents) const STALE_MARK: usize = 2;

pub(in crate::HeapEvents) const KICK_BELOW_TRIM: usize = 3;

pub(in crate::HeapEvents) const END_PHASE_BELOW_TRIM: usize = 4;

pub(in crate::HeapEvents) const ASYNC_KICK_ALLOCATED: usize = 5;

pub(in crate::HeapEvents) const BIND_WHILE_SETTING: usize = 6;

pub(in crate::HeapEvents) const BIND_WAITED: usize = 7;

pub(in crate::HeapEvents) fn seen(what: usize, n: u64) {
    SEEN[what].fetch_add(n, Ordering::Relaxed);
}

pub(in crate::HeapEvents) const FLIPS_PER_LINE: u64 = 300;

pub(in crate::HeapEvents) static FLIPS: AtomicU64 = AtomicU64::new(0);

pub(in crate::HeapEvents) const WALK_GUARD: usize = 1 << 16;

pub(in crate::HeapEvents) struct Pool {
    pub(in crate::HeapEvents) base: usize,
    pub(in crate::HeapEvents) page: usize,
    pub(in crate::HeapEvents) marks: Box<[AtomicUsize]>,
}

impl Pool {
    pub(in crate::HeapEvents) fn mark(&self, memory: usize) -> Option<&AtomicUsize> {
        let offset = memory.wrapping_sub(self.base);
        if offset % self.page != 0 {
            return None;
        }
        self.marks.get(offset / self.page)
    }
}

pub(in crate::HeapEvents) struct Marks {
    pub(in crate::HeapEvents) heaps: Mutex<[(usize, usize); 3]>,
    pub(in crate::HeapEvents) pool: OnceLock<Pool>,
}

pub(in crate::HeapEvents) static MARKS: Marks = Marks {
    heaps: Mutex::new([(0, 0); 3]),
    pool: OnceLock::new(),
};

impl Marks {
    pub(in crate::HeapEvents) fn job_wrote(&self, i: usize, base: usize, end: usize) {
        self.heaps.lock().unwrap_or_else(PoisonError::into_inner)[i] = (base, end);
    }

    pub(in crate::HeapEvents) fn job_end(&self, i: usize, base: usize) -> Option<usize> {
        let (of, end) =
            std::mem::take(&mut self.heaps.lock().unwrap_or_else(PoisonError::into_inner)[i]);
        (of == base && base != 0).then_some(end)
    }

    pub(in crate::HeapEvents) fn pool(&self, t: &HeapEvents, image: usize) -> Option<&Pool> {
        if let Some(pool) = self.pool.get() {
            return Some(pool);
        }
        let tp = &t.transient;
        // SAFETY: app globals, aligned, in its mapped image; written

        let (base, page, count) = unsafe {
            (
                global::<usize>(image + tp.pool_base),
                global::<u32>(image + tp.page_size) as usize,
                global::<u32>(image + tp.page_count) as usize,
            )
        };
        if base == 0 || page == 0 || count == 0 {
            return None;
        }
        let marks = (0..count).map(|_| AtomicUsize::new(0)).collect();
        let _ = self.pool.set(Pool { base, page, marks });
        self.pool.get()
    }
}

pub(in crate::HeapEvents) extern "system" fn written_back(address: usize, len: usize) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize, usize) -> u64 = unsafe { original(WRITEBACK) };
    if !HeapFeed::on() {
        return original(address, len);
    }
    if let Some((t, image)) = TABLE.get() {
        if len > 0 {
            HeapFeed::written(address, len, Event::WriteBack);
        }
        let f = &t.frame_heaps;
        for (i, &heap) in f.written_back.iter().enumerate() {
            // SAFETY: app global, eight bytes per heap.
            let base: usize = unsafe { global(image + f.base + size_of::<u64>() * heap) };
            if base != 0 && base == address {
                MARKS.job_wrote(i, base, address + len);
            }
        }
    }
    original(address, len)
}

pub(in crate::HeapEvents) extern "system" fn flipping() -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn() -> u64 = unsafe { original(FLIP) };

    SeriesEmuCore::Runtime::Reflex::frame_built();
    if !HeapFeed::on() {
        return original();
    }
    if let Some((t, image)) = TABLE.get() {
        // SAFETY: the table's globals of this image; the flip runs on the

        unsafe { flip_ranges(t, *image) };
        let flips = FLIPS.fetch_add(1, Ordering::Relaxed) + 1;
        if flips % FLIPS_PER_LINE == 0 {
            print_seen();
        }
    }
    original()
}

pub(in crate::HeapEvents) const FRAME_HEAP_BUFFERS: [[&str; 3]; 6] = [
    [
        "frame heap 0, buffer 0",
        "frame heap 0, buffer 1",
        "frame heap 0, buffer 2",
    ],
    [
        "frame heap 1, buffer 0",
        "frame heap 1, buffer 1",
        "frame heap 1, buffer 2",
    ],
    [
        "frame heap 2, buffer 0",
        "frame heap 2, buffer 1",
        "frame heap 2, buffer 2",
    ],
    [
        "frame heap 3, buffer 0",
        "frame heap 3, buffer 1",
        "frame heap 3, buffer 2",
    ],
    [
        "frame heap 4, buffer 0",
        "frame heap 4, buffer 1",
        "frame heap 4, buffer 2",
    ],
    [
        "frame heap 5, buffer 0",
        "frame heap 5, buffer 1",
        "frame heap 5, buffer 2",
    ],
];

pub(in crate::HeapEvents) unsafe fn flip_ranges(t: &HeapEvents, image: usize) {
    let f = &t.frame_heaps;
    for (i, &heap) in f.written_back.iter().enumerate() {
        // SAFETY: by the contract, eight bytes per heap each; the state's

        let (base, state) = unsafe {
            (
                global::<usize>(image + f.base + size_of::<u64>() * heap),
                global::<u64>(image + f.state + size_of::<u64>() * heap),
            )
        };
        let start = MARKS.job_end(i, base).unwrap_or(base);
        let end = base + (state as u32) as usize;
        if base != 0 && end > start {
            HeapFeed::written(start, end - start, Event::Flip);
        }
    }
    let mut cards = Vec::with_capacity(f.cards.len() * f.buffer_slots);
    for &heap in &f.cards {
        // SAFETY: by the contract, a u32 per heap each and the heap's

        unsafe {
            let count = (global::<u32>(image + f.counts + size_of::<u32>() * heap) as usize)
                .min(f.buffer_slots);
            let size = global::<u32>(image + f.sizes + size_of::<u32>() * heap) as usize;
            for slot in 0..count {
                let buffer: usize =
                    global(image + f.buffers + f.buffer_stride * heap + size_of::<u64>() * slot);
                if buffer != 0 && size != 0 {
                    cards.push((buffer, buffer + size));
                }
            }
        }
    }
    HeapFeed::cards_own(&cards);

    let mut parts = Vec::with_capacity(FRAME_HEAP_BUFFERS.len() * f.buffer_slots + 1);
    for (heap, names) in FRAME_HEAP_BUFFERS.iter().enumerate().skip(1) {
        // SAFETY: by the contract, as above.
        unsafe {
            let count = (global::<u32>(image + f.counts + size_of::<u32>() * heap) as usize)
                .min(f.buffer_slots);
            let size = global::<u32>(image + f.sizes + size_of::<u32>() * heap) as usize;
            for (slot, &name) in names.iter().enumerate().take(count) {
                let buffer: usize =
                    global(image + f.buffers + f.buffer_stride * heap + size_of::<u64>() * slot);
                if buffer != 0 && size != 0 {
                    parts.push(HeapFeed::Region {
                        name,
                        from: buffer,
                        to: buffer + size,
                    });
                }
            }
        }
    }
    // SAFETY: by the contract: the gpupool region's address and size.
    let (pool, bytes) = unsafe {
        (
            global::<usize>(image + f.gpupool),
            global::<u64>(image + f.gpupool_size) as usize,
        )
    };
    if pool != 0 && bytes != 0 {
        parts.push(HeapFeed::Region {
            name: "the gpupool region",
            from: pool,
            to: pool + bytes,
        });
    }
    HeapFeed::regions(&parts);
    let tp = &t.transient;
    // SAFETY: by the contract.
    let (pool, bytes) = unsafe {
        (
            global::<usize>(image + tp.pool_base),
            global::<u64>(image + tp.pool_size) as usize,
        )
    };
    HeapFeed::transient_pool((pool, pool + bytes));
    HeapFeed::flipped();
}

pub(in crate::HeapEvents) fn print_seen() {
    let n = |i: usize| SEEN[i].load(Ordering::Relaxed);
    tracing::debug!(
        "heap events: since the start: page walks stopped at the pool's length {}, pages or cursors outside the \
         pool {}, marks of a page's earlier lifetime {}; bytes below the trimmed cursor at the nested enqueue: \
         kicks {}, ends of phase {}; transient bytes allocated inside an async kick {}; material binds ended while a \
         material setter ran {}, waiting for a setter of the bound material {}",
        n(WALK_STOPPED),
        n(OUTSIDE),
        n(STALE_MARK),
        n(KICK_BELOW_TRIM),
        n(END_PHASE_BELOW_TRIM),
        n(ASYNC_KICK_ALLOCATED),
        n(BIND_WHILE_SETTING),
        n(BIND_WAITED),
    );
}

pub(in crate::HeapEvents) unsafe fn walk_freed(
    t: &HeapEvents,
    image: usize,
    batch: usize,
    each: impl FnMut(Option<&Pool>, usize, usize),
) {
    let tp = &t.transient;
    // SAFETY: by the contract.
    unsafe { walk_pages(t, image, batch, tp.entry_freed_at, tp.page_next_at, each) };
}

pub(in crate::HeapEvents) unsafe fn walk_pages(
    t: &HeapEvents,
    image: usize,
    batch: usize,
    head_at: usize,
    next_at: usize,
    mut each: impl FnMut(Option<&Pool>, usize, usize),
) {
    let tp = &t.transient;
    let pool = MARKS.pool(t, image);
    // SAFETY: by the contract, app global.
    let page = pool.map_or_else(
        || unsafe { global::<u32>(image + tp.page_size) } as usize,
        |p| p.page,
    );
    if batch == 0 || page == 0 {
        return;
    }

    let most = pool.map_or(WALK_GUARD, |p| p.marks.len());
    let (mut entries, mut pages) = (0, 0);
    // SAFETY: by the contract: the batch's entries and their freed page

    unsafe {
        let mut entry: usize = load(batch + tp.batch_entries_at);
        while entry != 0 {
            entries += 1;
            if entries > WALK_GUARD {
                seen(WALK_STOPPED, 1);
                return;
            }
            let mut record: usize = load(entry + head_at);
            while record != 0 {
                pages += 1;
                if pages > most {
                    seen(WALK_STOPPED, 1);
                    return;
                }
                each(pool, load(record + tp.page_memory_at), page);
                record = load(record + next_at);
            }
            entry = load(entry + tp.entry_next_at);
        }
    }
}

pub(in crate::HeapEvents) unsafe fn release_freed(t: &HeapEvents, image: usize, batch: usize) {
    // SAFETY: by the contract.
    unsafe { walk_freed(t, image, batch, release_page) };
}

#[derive(Clone, Copy, Default)]
pub(in crate::HeapEvents) struct Held {
    pub(in crate::HeapEvents) kept: usize,
    pub(in crate::HeapEvents) left: Option<(usize, usize)>,
}

pub(in crate::HeapEvents) static LAST_KEPT: Mutex<BTreeMap<usize, (usize, usize)>> = Mutex::new(BTreeMap::new());

pub(in crate::HeapEvents) unsafe fn enqueue_pages(t: &HeapEvents, image: usize, batch: usize, held: Held) {
    let tp = &t.transient;
    let mut freed = Vec::new();
    // SAFETY: by the contract.
    unsafe {
        walk_freed(t, image, batch, |pool, memory, page| {
            freed.push(memory);
            release_page(pool, memory, page);
        });
        walk_pages(
            t,
            image,
            batch,
            tp.entry_taken_at,
            tp.page_next_taken_at,
            |_, memory, page| {
                if memory != 0 && memory != held.kept && !freed.contains(&memory) {
                    HeapFeed::written(memory, page, Event::TransientRetired);
                }
            },
        );
    }

    if let Some((memory, cursor)) = held.left
        && cursor > memory
        && let Some(mark) = MARKS.pool(t, image).and_then(|p| p.mark(memory))
        && mark.load(Ordering::Acquire) == cursor
    {
        HeapFeed::written(memory, cursor - memory, Event::TransientRetired);
    }
}

pub(in crate::HeapEvents) fn release_page(pool: Option<&Pool>, memory: usize, page: usize) {
    if memory == 0 {
        seen(OUTSIDE, 1);
        return;
    }
    let end = memory + page;
    let mark = match pool.and_then(|p| p.mark(memory)) {
        Some(mark) => mark.swap(0, Ordering::AcqRel),
        None => {
            seen(OUTSIDE, 1);
            0
        }
    };
    let top = match mark {
        0 => end,
        m if (memory..=end).contains(&m) => m,
        _ => {
            seen(STALE_MARK, 1);
            end
        }
    };
    if top > memory {
        HeapFeed::written(memory, top - memory, Event::TransientRelease);
    }
}

#[derive(Clone, Copy)]
pub(in crate::HeapEvents) struct PageState {
    pub(in crate::HeapEvents) record: usize,
    pub(in crate::HeapEvents) memory: usize,
    pub(in crate::HeapEvents) cursor: usize,

    pub(in crate::HeapEvents) left: usize,
}

pub(in crate::HeapEvents) unsafe fn page_state(t: &HeapEvents, cmdbuf: usize) -> PageState {
    let tp = &t.transient;
    // SAFETY: by the contract; the record's memory read only when there is

    unsafe {
        let record: usize = load(cmdbuf + tp.page_at);
        PageState {
            record,
            memory: if record == 0 {
                0
            } else {
                load(record + tp.page_memory_at)
            },
            cursor: load(cmdbuf + tp.cursor_at),
            left: load::<u32>(cmdbuf + tp.left_at) as usize,
        }
    }
}

pub(in crate::HeapEvents) fn trimmed(t: &HeapEvents, state: PageState) -> usize {
    state.cursor - (state.cursor % t.transient.trim).min(state.left)
}

pub(in crate::HeapEvents) unsafe fn kept(t: &HeapEvents, image: usize, cmdbuf: usize) -> Option<PageState> {
    // SAFETY: by the contract.
    let state = unsafe { page_state(t, cmdbuf) };
    if state.record == 0 {
        return None;
    }
    let pool = MARKS.pool(t, image)?;
    let end = state.memory + pool.page;
    if state.memory == 0 || !(state.memory..=end).contains(&state.cursor) {
        seen(OUTSIDE, 1);
        return None;
    }

    let previous = match pool.mark(state.memory) {
        Some(mark) => mark.swap(state.cursor, Ordering::AcqRel),
        None => {
            seen(OUTSIDE, 1);
            0
        }
    };
    let top = match previous {
        0 => end,
        m if (state.cursor..=end).contains(&m) => m,
        _ => {
            seen(STALE_MARK, 1);
            end
        }
    };
    if top > state.cursor {
        HeapFeed::written(state.cursor, top - state.cursor, Event::TransientKick);
    }
    Some(state)
}

#[derive(Clone, Copy)]
pub(in crate::HeapEvents) struct Keeping {
    pub(in crate::HeapEvents) cmdbuf: usize,
    pub(in crate::HeapEvents) entry: PageState,
    pub(in crate::HeapEvents) below_trim: usize,
}

pub(in crate::HeapEvents) struct KeepNote(pub(in crate::HeapEvents) Option<Keeping>);

impl KeepNote {
    pub(in crate::HeapEvents) fn new(keeping: Keeping) -> Self {
        KeepNote(KEEPING.replace(Some(keeping)))
    }
}

impl Drop for KeepNote {
    fn drop(&mut self) {
        KEEPING.set(self.0);
    }
}

pub(in crate::HeapEvents) unsafe fn keep_note(t: &HeapEvents, cmdbuf: usize, below_trim: usize) -> KeepNote {
    // SAFETY: by the contract.
    KeepNote::new(Keeping {
        cmdbuf,
        entry: unsafe { page_state(t, cmdbuf) },
        below_trim,
    })
}

pub(in crate::HeapEvents) unsafe fn kept_at_enqueue(t: &HeapEvents, image: usize, keeping: Keeping) -> Held {
    // SAFETY: by the contract.
    let now = unsafe { kept(t, image, keeping.cmdbuf) };
    let mut last = LAST_KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(now) = now else {
        last.remove(&keeping.cmdbuf);
        return Held::default();
    };
    let before = last.insert(keeping.cmdbuf, (now.memory, now.cursor));
    drop(last);
    if now.record == keeping.entry.record {
        let expected = trimmed(t, keeping.entry);
        if now.cursor < expected {
            seen(keeping.below_trim, (expected - now.cursor) as u64);
        }
    }
    Held {
        kept: now.memory,
        left: before.filter(|b| b.0 != now.memory),
    }
}
