use super::*;

#[derive(Clone, Copy)]
pub(in crate::Graphics::MemoryManagement::Regions) enum Count {
    Refreshes,

    Asked,

    RefreshUs,

    Reads,

    Read,

    AllReads,

    AllRead,

    Compares,

    Compared,

    WrittenBack,

    AskUs,

    Why,

    Kept = 16,
    KeptBytes,

    Unbacked,
    UnbackedBytes,

    OnCard,
    OnCardBytes,

    Into,
}

pub(in crate::Graphics::MemoryManagement::Regions) const COUNTS: usize = 23;

#[derive(Clone, Copy)]
pub(crate) enum Why {
    First,

    Written,

    Unwatched,

    BySize,

    Final,
}

pub(in crate::Graphics::MemoryManagement::Regions) const WHYS: usize = 5;

pub(in crate::Graphics::MemoryManagement::Regions) const WHY_WORDS: [&str; WHYS] = [
    "never copied before",
    "said written",
    "not watched",
    "a root view by size",
    "a final range's one copy",
];

pub(in crate::Graphics::MemoryManagement::Regions) struct Region {
    pub(in crate::Graphics::MemoryManagement::Regions) base: usize,
    pub(in crate::Graphics::MemoryManagement::Regions) len: usize,

    pub(in crate::Graphics::MemoryManagement::Regions) kind: u32,
    pub(in crate::Graphics::MemoryManagement::Regions) flags: u64,
    pub(in crate::Graphics::MemoryManagement::Regions) protect: u32,
    pub(in crate::Graphics::MemoryManagement::Regions) counts: [AtomicU64; COUNTS],
}

pub(in crate::Graphics::MemoryManagement::Regions) static REGIONS: RwLock<Vec<Region>> = RwLock::new(Vec::new());

pub(in crate::Graphics::MemoryManagement::Regions) static OUTSIDE: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];

pub(in crate::Graphics::MemoryManagement::Regions) const POOL: (u32, u64, u32) = (0x2040_2000, 0x23, 0x2404);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::Graphics::MemoryManagement::Regions) enum Owner {
    Pool,

    Taken,
}

pub(in crate::Graphics::MemoryManagement::Regions) static OWNED: RwLock<BTreeMap<usize, (usize, Owner)>> = RwLock::new(BTreeMap::new());

pub(in crate::Graphics::MemoryManagement::Regions) static ANY_OWNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(in crate::Graphics::MemoryManagement::Regions) static ANY_TAKEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(in crate::Graphics::MemoryManagement::Regions) static TAKEN_NOW: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

pub(in crate::Graphics::MemoryManagement::Regions) static TAKEN_FRAME: std::sync::Mutex<BTreeMap<usize, u64>> = std::sync::Mutex::new(BTreeMap::new());

pub(in crate::Graphics::MemoryManagement::Regions) fn taken_met(at: usize, len: usize) -> String {
    let end = at.saturating_add(len.max(1));
    let owned = owned_map();
    let frames = TAKEN_FRAME.lock().unwrap_or_else(|e| e.into_inner());
    let mut met: Vec<String> = meeting(&owned, at, end)
        .filter(|r| r.2 == Owner::Taken)
        .map(|r| match frames.get(&r.0) {
            Some(frame) => format!("{:#x}+{:#x} taken in frame {frame}", r.0, r.1 - r.0),
            None => format!("{:#x}+{:#x}", r.0, r.1 - r.0),
        })
        .collect();
    met.reverse();
    met.join(", ")
}

pub(in crate::Graphics::MemoryManagement::Regions) const SAID_EACH: u64 = 16;

pub(in crate::Graphics::MemoryManagement::Regions) fn owned_map() -> std::sync::RwLockReadGuard<'static, BTreeMap<usize, (usize, Owner)>> {
    OWNED.read().unwrap_or_else(|e| e.into_inner())
}

pub(in crate::Graphics::MemoryManagement::Regions) fn meeting(
    map: &BTreeMap<usize, (usize, Owner)>,
    at: usize,
    end: usize,
) -> impl Iterator<Item = (usize, usize, Owner)> + '_ {
    map.range(..end)
        .rev()
        .take_while(move |(_, v)| v.0 > at)
        .map(|(&s, &(e, o))| (s, e, o))
}

pub(in crate::Graphics::MemoryManagement::Regions) const WC_HEAP: (u32, u64, u32) = (0x2000_3000, 0x283, 0x2404);

pub(in crate::Graphics::MemoryManagement::Regions) static WC_HEAPS: RwLock<Vec<(usize, usize)>> = RwLock::new(Vec::new());

pub(in crate::Graphics::MemoryManagement::Regions) static ANY_WC_HEAP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn in_wc_heap(at: usize, len: usize) -> bool {
    if !ANY_WC_HEAP.load(Relaxed) {
        return false;
    }
    let end = at.saturating_add(len.max(1));
    WC_HEAPS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .any(|&(base, n)| base <= at && end <= base + n)
}

pub(crate) fn meets_wc_heap(at: usize, len: usize) -> bool {
    if !ANY_WC_HEAP.load(Relaxed) {
        return false;
    }
    let end = at.saturating_add(len.max(1));
    WC_HEAPS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .any(|&(base, n)| base < end && at < base + n)
}

pub(crate) fn is_wc_heap(kind: u32, flags: u64, protect: u32) -> bool {
    (kind, flags, protect) == WC_HEAP
}

pub(in crate::Graphics::MemoryManagement::Regions) fn wc_heap(base: usize, len: usize, kind: u32, flags: u64, protect: u32) {
    if (kind, flags, protect) != WC_HEAP {
        return;
    }
    let mut heaps = WC_HEAPS.write().unwrap_or_else(|e| e.into_inner());
    if heaps.iter().any(|&(b, n)| b <= base && base + len <= b + n) {
        return;
    }
    heaps.push((base, len));
    ANY_WC_HEAP.store(true, Relaxed);
    tracing::debug!(
        base = format_args!("{base:#x}"),
        len = format_args!("{len:#x}"),
        "write-combined heap: its reservation (its buffers' final ranges)"
    );
}

pub(in crate::Graphics::MemoryManagement::Regions) const GPU_COHERENT: u32 = 0x2_0000;

pub(in crate::Graphics::MemoryManagement::Regions) static COHERENT: RwLock<Vec<(usize, usize)>> = RwLock::new(Vec::new());

pub(in crate::Graphics::MemoryManagement::Regions) static ANY_COHERENT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn in_coherent(at: usize, len: usize) -> bool {
    if !ANY_COHERENT.load(Relaxed) {
        return false;
    }
    let end = at.saturating_add(len.max(1));
    COHERENT
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .any(|&(base, n)| base <= at && end <= base + n)
}

pub(in crate::Graphics::MemoryManagement::Regions) fn coherent(base: usize, len: usize, protect: u32) {
    if protect & GPU_COHERENT == 0 {
        return;
    }
    let mut all = COHERENT.write().unwrap_or_else(|e| e.into_inner());
    if all.iter().any(|&(b, n)| b <= base && base + len <= b + n) {
        return;
    }
    all.push((base, len));
    ANY_COHERENT.store(true, Relaxed);
}

pub(in crate::Graphics::MemoryManagement::Regions) static COMMITTED: RwLock<Vec<(usize, usize)>> = RwLock::new(Vec::new());

pub(in crate::Graphics::MemoryManagement::Regions) static ANY_COMMITTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn in_committed_heap(at: usize, len: usize) -> bool {
    if !ANY_COMMITTED.load(Relaxed) {
        return false;
    }
    let end = at.saturating_add(len.max(1));
    COMMITTED
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .any(|&(base, n)| base <= at && end <= base + n)
}

pub(in crate::Graphics::MemoryManagement::Regions) fn committed_heap(base: usize, len: usize, kind: u32, flags: u64, protect: u32) {
    const MEM_COMMIT: u32 = 0x1000;
    const PAGE_READWRITE: u32 = 4;
    let heap = (kind, flags, protect) == WC_HEAP || protect & GPU_COHERENT != 0;
    if !heap || kind & MEM_COMMIT == 0 || protect & 0xff != PAGE_READWRITE {
        return;
    }
    let mut all = COMMITTED.write().unwrap_or_else(|e| e.into_inner());
    if all.iter().any(|&(b, n)| b <= base && base + len <= b + n) {
        return;
    }
    all.push((base, len));
    ANY_COMMITTED.store(true, Relaxed);
}

pub(crate) fn owned(at: usize, len: usize) -> bool {
    if !ANY_OWNED.load(Relaxed) {
        return false;
    }
    let end = at.saturating_add(len.max(1));
    owned_map()
        .range(..=at)
        .next_back()
        .is_some_and(|(_, v)| end <= v.0)
}

pub(crate) fn touches_owned(at: usize, len: usize) -> bool {
    if !ANY_OWNED.load(Relaxed) {
        return false;
    }
    let end = at.saturating_add(len.max(1));
    meeting(&owned_map(), at, end).next().is_some()
}

#[inline]
pub(crate) fn touches_taken(at: usize, len: usize) -> bool {
    if !ANY_TAKEN.load(Relaxed) {
        return false;
    }
    let end = at.saturating_add(len.max(1));
    meeting(&owned_map(), at, end).any(|r| r.2 == Owner::Taken)
}

pub(crate) fn in_taken(at: usize, len: usize) -> bool {
    if !ANY_TAKEN.load(Relaxed) {
        return false;
    }
    let end = at.saturating_add(len.max(1));
    owned_map()
        .range(..=at)
        .next_back()
        .is_some_and(|(_, v)| end <= v.0 && v.1 == Owner::Taken)
}

pub(crate) fn taken_meeting(at: usize, len: usize) -> Vec<usize> {
    if !ANY_TAKEN.load(Relaxed) {
        return Vec::new();
    }
    let end = at.saturating_add(len.max(1));
    meeting(&owned_map(), at, end)
        .filter(|r| r.2 == Owner::Taken)
        .map(|r| r.0)
        .collect()
}

pub(in crate::Graphics::MemoryManagement::Regions) fn taken_in_map(
    map: &BTreeMap<usize, (usize, Owner)>,
    from: usize,
    to: usize,
) -> Vec<(usize, usize)> {
    if from >= to {
        return Vec::new();
    }
    let mut ranges: Vec<(usize, usize)> = meeting(map, from, to)
        .filter(|r| r.2 == Owner::Taken)
        .map(|r| (r.0.max(from), r.1.min(to)))
        .collect();
    ranges.reverse();
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
    for (s, e) in ranges {
        if let Some(last) = merged.last_mut()
            && s <= last.1
        {
            last.1 = last.1.max(e);
        } else {
            merged.push((s, e));
        }
    }
    merged
}

pub(crate) fn taken_in(from: usize, to: usize) -> Vec<(usize, usize)> {
    if from >= to || !ANY_TAKEN.load(Relaxed) {
        return Vec::new();
    }
    taken_in_map(&owned_map(), from, to)
}

pub(in crate::Graphics::MemoryManagement::Regions) fn clamp_outside_taken_map(
    map: &BTreeMap<usize, (usize, Owner)>,
    address: usize,
    end: usize,
    start: usize,
    window_end: usize,
) -> Option<(usize, usize)> {
    let ask_end = end.max(address.saturating_add(1));
    if start > address || ask_end > window_end || start >= window_end {
        return None;
    }
    let mut lo = start;
    let mut hi = window_end;
    for (ts, te, owner) in meeting(map, start, window_end) {
        if owner != Owner::Taken {
            continue;
        }
        if ts < ask_end && te > address {
            return None;
        }
        if te <= address {
            lo = lo.max(te);
        } else {
            hi = hi.min(ts);
        }
    }

    let align_lo = |bound: usize, limit: usize| -> usize {
        for align in [64 << 10, 4 << 10] {
            let mask = align - 1;
            if let Some(added) = bound.checked_add(mask) {
                let a = added & !mask;
                if a <= limit {
                    return a;
                }
            }
        }
        bound
    };
    let align_hi = |bound: usize, limit: usize| -> usize {
        for align in [64 << 10, 4 << 10] {
            let a = bound & !(align - 1);
            if a >= limit {
                return a;
            }
        }
        bound
    };
    let lo = align_lo(lo, address);
    let hi = align_hi(hi, ask_end);
    (lo < hi).then_some((lo, hi))
}

pub(crate) fn clamp_outside_taken(
    address: usize,
    end: usize,
    start: usize,
    window_end: usize,
) -> Option<(usize, usize)> {
    if !ANY_TAKEN.load(Relaxed) {
        let ask_end = end.max(address.saturating_add(1));
        return (start <= address && ask_end <= window_end && start < window_end)
            .then_some((start, window_end));
    }
    clamp_outside_taken_map(&owned_map(), address, end, start, window_end)
}

pub(crate) fn take(start: usize, len: usize) -> bool {
    let Some(end) = start.checked_add(len).filter(|_| len > 0) else {
        return false;
    };
    let mut owned = OWNED.write().unwrap_or_else(|e| e.into_inner());
    if meeting(&owned, start, end).next().is_some() {
        return false;
    }
    owned.insert(start, (end, Owner::Taken));
    TAKEN_FRAME
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(start, crate::Graphics::Frame::current());
    ANY_OWNED.store(true, Relaxed);
    ANY_TAKEN.store(true, Relaxed);
    TAKEN_NOW[0].fetch_add(1, Relaxed);
    TAKEN_NOW[1].fetch_add(len as u64, Relaxed);
    true
}

pub(crate) fn untake(start: usize) -> bool {
    let mut owned = OWNED.write().unwrap_or_else(|e| e.into_inner());
    let Some(&(end, Owner::Taken)) = owned.get(&start) else {
        return false;
    };
    owned.remove(&start);
    TAKEN_FRAME
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&start);
    TAKEN_NOW[0].fetch_sub(1, Relaxed);
    TAKEN_NOW[1].fetch_sub((end - start) as u64, Relaxed);
    ANY_OWNED.store(!owned.is_empty(), Relaxed);
    true
}

pub(crate) fn taken_now() -> [u64; 2] {
    std::array::from_fn(|i| TAKEN_NOW[i].load(Relaxed))
}

pub(crate) fn pool_ranges() -> Vec<(usize, usize)> {
    owned_map()
        .iter()
        .filter(|(_, v)| v.1 == Owner::Pool)
        .map(|(&s, v)| (s, v.0))
        .collect()
}

pub(in crate::Graphics::MemoryManagement::Regions) static POOL_PLACEMENTS: AtomicU64 = AtomicU64::new(0);

pub(crate) fn pool_placements() -> u64 {
    POOL_PLACEMENTS.load(Relaxed)
}

pub(crate) fn pool_range_of(address: usize) -> Option<(usize, usize)> {
    owned_map()
        .range(..=address)
        .next_back()
        .filter(|(_, v)| v.1 == Owner::Pool && address < v.0)
        .map(|(&s, v)| (s, v.0))
}

pub(crate) fn pool_pages(from: usize, to: usize) -> Option<Vec<(usize, [usize; 2])>> {
    let mut pages = Vec::new();
    MAPPED_PAGES.get()?(from, to, &mut pages).then_some(pages)
}

pub type MappedPages = fn(from: usize, to: usize, out: &mut Vec<(usize, [usize; 2])>) -> bool;

pub(in crate::Graphics::MemoryManagement::Regions) static MAPPED_PAGES: std::sync::OnceLock<MappedPages> = std::sync::OnceLock::new();

pub fn mapped_pages_from(pages: MappedPages) {
    let _ = MAPPED_PAGES.set(pages);
}

pub(in crate::Graphics::MemoryManagement::Regions) fn own(base: usize, len: usize, kind: u32, flags: u64, protect: u32, title_placed: bool) {
    if title_placed && (kind, flags, protect) != POOL {
        return;
    }
    let mut owned = OWNED.write().unwrap_or_else(|e| e.into_inner());
    let end = base + len;
    if (kind, flags, protect) == POOL {
        POOL_PLACEMENTS.fetch_add(1, Relaxed);
        let held = owned
            .range(..=base)
            .next_back()
            .is_some_and(|(_, v)| end <= v.0);
        if !held {
            let gone: Vec<(usize, usize)> = owned
                .iter()
                .filter(|(_, v)| v.1 == Owner::Pool)
                .map(|(&b, v)| (b, v.0))
                .collect();
            for (b, e) in gone {
                owned.remove(&b);
                tracing::debug!(
                    base = format_args!("{b:#x}"),
                    len = format_args!("{:#x}", e - b),
                    "alias pool: a reservation of it was given back: the title reserved its next pool"
                );
            }
            owned.insert(base, (end, Owner::Pool));
            tracing::debug!(
                base = format_args!("{base:#x}"),
                len = format_args!("{len:#x}"),
                "alias pool: its reservation (its memory is the GPU's)"
            );
        }
    } else {
        let cut: Vec<(usize, usize)> = meeting(&owned, base, end)
            .filter(|r| r.2 == Owner::Pool)
            .map(|r| (r.0, r.1))
            .collect();
        for (b, e) in cut {
            tracing::debug!(
                base = format_args!("{b:#x}"),
                len = format_args!("{:#x}", e - b),
                by = format_args!("{base:#x}+{len:#x}"),
                "alias pool: a reservation of it was given back: another reservation lies over it"
            );
            owned.remove(&b);
            if b < base {
                owned.insert(b, (base, Owner::Pool));
            }
            if end < e {
                owned.insert(end, (e, Owner::Pool));
            }
        }
    }
    ANY_OWNED.store(!owned.is_empty(), Relaxed);
}

pub fn reserved(base: usize, len: usize, kind: u32, flags: u64, protect: u32, title_placed: bool) {
    if len == 0 {
        return;
    }
    RESERVED.fetch_add(1, Relaxed);
    own(base, len, kind, flags, protect, title_placed);
    wc_heap(base, len, kind, flags, protect);
    coherent(base, len, protect);
    committed_heap(base, len, kind, flags, protect);
    let mut regions = REGIONS.write().unwrap_or_else(|e| e.into_inner());
    if let Some(r) = regions.iter_mut().find(|r| r.base == base && r.len == len) {
        (r.kind, r.flags, r.protect) = (kind, flags, protect);
        return;
    }
    regions.push(Region {
        base,
        len,
        kind,
        flags,
        protect,
        counts: [const { AtomicU64::new(0) }; COUNTS],
    });
}
