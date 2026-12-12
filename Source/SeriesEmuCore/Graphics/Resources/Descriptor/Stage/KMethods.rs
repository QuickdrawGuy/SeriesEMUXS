use super::*;

use std::collections::hash_map::Entry as HashEntry;

impl Hasher for KeyHasher {
    #[inline(always)]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(u64::from(b));
        }
    }

    #[inline(always)]
    fn write_u64(&mut self, x: u64) {
        let h = (self.0 ^ x ^ (x >> 32)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        self.0 = h ^ (h >> 29);
    }

    #[inline(always)]
    fn write_usize(&mut self, x: usize) {
        self.write_u64(x as u64);
    }

    #[inline(always)]
    fn write_u32(&mut self, x: u32) {
        self.write_u64(u64::from(x));
    }

    #[inline(always)]
    fn write_u8(&mut self, x: u8) {
        self.write_u64(u64::from(x));
    }
}

pub(crate) struct Kept {
    pub(in crate::Graphics::Resources::Descriptor::Stage) staged: Staged,
    pub(in crate::Graphics::Resources::Descriptor::Stage) view: View,
    pub(in crate::Graphics::Resources::Descriptor::Stage) key: u64,
    pub(in crate::Graphics::Resources::Descriptor::Stage) range: Option<(u64, u64)>,
    pub(in crate::Graphics::Resources::Descriptor::Stage) stamp: u64,
    pub(in crate::Graphics::Resources::Descriptor::Stage) met: AtomicBool,
    pub(in crate::Graphics::Resources::Descriptor::Stage) resolved: Option<Resolved>,
    pub(in crate::Graphics::Resources::Descriptor::Stage) texture:
        Option<super::super::Host::TextureUse>,
    pub(in crate::Graphics::Resources::Descriptor::Stage) used: AtomicU64,
}

#[derive(Default)]
pub(in crate::Graphics::Resources::Descriptor::Stage) struct Entry {
    pub(in crate::Graphics::Resources::Descriptor::Stage) key: AtomicU64,
    pub(in crate::Graphics::Resources::Descriptor::Stage) used: AtomicU64,
    pub(in crate::Graphics::Resources::Descriptor::Stage) kept: Mutex<Option<Arc<Kept>>>,
    pub(in crate::Graphics::Resources::Descriptor::Stage) view: AtomicPtr<Kept>,
    pub(in crate::Graphics::Resources::Descriptor::Stage) generation: AtomicU32,
}

pub(in crate::Graphics::Resources::Descriptor::Stage) const PAGE: usize = 1 << 12;
const PAGE_SHIFT: u32 = PAGE.trailing_zeros();

pub(in crate::Graphics::Resources::Descriptor::Stage) const PAGES: usize = 1 << 10;

pub(in crate::Graphics::Resources::Descriptor::Stage) struct Table(
    pub(in crate::Graphics::Resources::Descriptor::Stage) [OnceLock<Box<[Entry]>>; PAGES],
);

#[cold]
#[inline(never)]
fn alloc_entry_page() -> Box<[Entry]> {
    (0..PAGE).map(|_| Entry::default()).collect()
}

impl Table {
    #[inline]
    pub(in crate::Graphics::Resources::Descriptor::Stage) fn entry(&self, i: u32) -> Option<&Entry> {
        let idx = i as usize;
        let slot = self.0.get(idx >> PAGE_SHIFT)?;
        let page = match slot.get() {
            Some(page) => page,
            None => slot.get_or_init(alloc_entry_page),
        };
        page.get(idx & (PAGE - 1))
    }

    #[inline(always)]
    pub(in crate::Graphics::Resources::Descriptor::Stage) fn made(&self, i: u32) -> Option<&Entry> {
        let idx = i as usize;
        self.0
            .get(idx >> PAGE_SHIFT)?
            .get()?
            .get(idx & (PAGE - 1))
    }
}

pub(in crate::Graphics::Resources::Descriptor::Stage) static TABLE: Table =
    Table([const { OnceLock::new() }; PAGES]);

pub(in crate::Graphics::Resources::Descriptor::Stage) static PLACED_TABLE: Table =
    Table([const { OnceLock::new() }; PAGES]);

pub(in crate::Graphics::Resources::Descriptor::Stage) const TEXTURE: u32 = 1 << 31;

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor::Stage) fn entry(i: u32) -> Option<&'static Entry> {
    TABLE.entry(i)
}

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor::Stage) fn entry_made(
    i: u32,
) -> Option<&'static Entry> {
    TABLE.made(i)
}

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor::Stage) fn answers(
    key: u64,
    generation: u32,
) -> bool {
    key != 0 && (((key >> 32) as u32) & !TEXTURE) == generation
}

pub(in crate::Graphics::Resources::Descriptor::Stage) struct Ranged<K, T> {
    pub(in crate::Graphics::Resources::Descriptor::Stage) by_id:
        HashMap<K, (T, u64, u64), BuildHasherDefault<KeyHasher>>,
    pub(in crate::Graphics::Resources::Descriptor::Stage) by_start: Vec<BTreeSet<(u64, K)>>,
    pub(in crate::Graphics::Resources::Descriptor::Stage) near:
        HashMap<(usize, u64), u32, BuildHasherDefault<KeyHasher>>,
}

impl<K, T> Default for Ranged<K, T> {
    fn default() -> Self {
        Ranged {
            by_id: HashMap::default(),
            by_start: Vec::new(),
            near: HashMap::default(),
        }
    }
}

impl<K: Copy + Ord + std::hash::Hash + Default, T> Ranged<K, T> {
    #[inline(always)]
    pub(in crate::Graphics::Resources::Descriptor::Stage) fn class(from: u64, to: u64) -> usize {
        (u64::BITS - to.saturating_sub(from).max(1).leading_zeros()) as usize
    }

    #[inline(always)]
    pub(in crate::Graphics::Resources::Descriptor::Stage) fn blocks(
        class: usize,
        from: u64,
        to: u64,
    ) -> (u64, u64) {
        let shift = class as u32;
        let first = from.checked_shr(shift).unwrap_or(0);
        let last = to.saturating_sub(1).max(from).checked_shr(shift).unwrap_or(0);
        (first, last)
    }

    pub(in crate::Graphics::Resources::Descriptor::Stage) fn insert(
        &mut self,
        id: K,
        with: T,
        from: u64,
        to: u64,
    ) -> Option<T> {
        let was = self.remove(id);
        let class = Self::class(from, to);
        if self.by_start.len() <= class {
            self.by_start.resize_with(class + 1, BTreeSet::new);
        }
        self.by_start[class].insert((from, id));
        let (first, last) = Self::blocks(class, from, to);
        for block in first..=last {
            *self.near.entry((class, block)).or_default() += 1;
        }
        self.by_id.insert(id, (with, from, to));
        was
    }

    pub(in crate::Graphics::Resources::Descriptor::Stage) fn remove(&mut self, id: K) -> Option<T> {
        let (with, from, to) = self.by_id.remove(&id)?;
        let class = Self::class(from, to);
        self.by_start[class].remove(&(from, id));
        let (first, last) = Self::blocks(class, from, to);
        for block in first..=last {
            if let HashEntry::Occupied(mut occ) = self.near.entry((class, block)) {
                let count = occ.get_mut();
                *count -= 1;
                if *count == 0 {
                    occ.remove();
                }
            }
        }
        Some(with)
    }

    pub(in crate::Graphics::Resources::Descriptor::Stage) fn meeting(
        &self,
        start: u64,
        end: u64,
        mut f: impl FnMut(K, &T),
    ) -> (u64, u64) {
        if self.by_id.is_empty() {
            return (0, 0);
        }
        const FEW: u64 = 4;
        let mut looked = 0u64;
        let mut searched = 0u64;
        for (class, starts) in self.by_start.iter().enumerate() {
            if starts.is_empty() {
                continue;
            }
            let (first, last) = Self::blocks(class, start, end);
            if last - first < FEW
                && (first..=last).all(|block| !self.near.contains_key(&(class, block)))
            {
                continue;
            }
            searched += 1;
            let reach = 1u64.checked_shl(class as u32).map_or(u64::MAX, |b| b - 1);
            for &(_, id) in
                starts.range((start.saturating_sub(reach), K::default())..(end, K::default()))
            {
                looked += 1;
                if let Some((with, _, to)) = self.by_id.get(&id)
                    && start < *to
                {
                    f(id, with);
                }
            }
        }
        (looked, searched)
    }
}

pub(in crate::Graphics::Resources::Descriptor::Stage) static RANGED: Mutex<
    Option<Ranged<u32, u32>>,
> = Mutex::new(None);

pub(in crate::Graphics::Resources::Descriptor::Stage) static RANGED_ENTRIES: Mutex<
    Option<Ranged<u32, u32>>,
> = Mutex::new(None);

#[derive(Default)]
pub(in crate::Graphics::Resources::Descriptor::Stage) struct Named {
    pub(in crate::Graphics::Resources::Descriptor::Stage) by_record: Map<(u32, u32)>,
    pub(in crate::Graphics::Resources::Descriptor::Stage) by_place:
        std::collections::BTreeMap<u64, Vec<(u32, u64)>>,
    pub(in crate::Graphics::Resources::Descriptor::Stage) free: Vec<u32>,
    pub(in crate::Graphics::Resources::Descriptor::Stage) next: u32,
}

pub(in crate::Graphics::Resources::Descriptor::Stage) static NAMED: Mutex<Option<Named>> =
    Mutex::new(None);

static HAS_NAMED: AtomicBool = AtomicBool::new(false);

pub(in crate::Graphics::Resources::Descriptor::Stage) fn named(
    key: u64,
    place: u64,
) -> Option<(u32, u32)> {
    let mut guard = NAMED.lock().unwrap_or_else(|e| e.into_inner());
    let named = guard.get_or_insert_with(Named::default);
    if let Some(&found) = named.by_record.get(&key) {
        count(N::NamedAgain);
        return Some(found);
    }
    let (i, e) = match named.free.pop() {
        Some(i) => (i, PLACED_TABLE.entry(i)?),
        None => {
            let i = named.next;
            let e = PLACED_TABLE.entry(i)?;
            named.next += 1;
            (i, e)
        }
    };

    let generation = e.generation.load(Acquire).max(1);
    e.generation.store(generation, Release);
    named.by_record.insert(key, (i, generation));
    named.by_place.entry(place).or_default().push((i, key));
    HAS_NAMED.store(true, Release);
    count(N::Named);
    Some((i, generation))
}

pub(crate) fn left(start: u64, end: u64) {
    if !HAS_NAMED.load(Acquire) || end <= start {
        return;
    }
    let mut guard = NAMED.lock().unwrap_or_else(|e| e.into_inner());
    let Some(named) = guard.as_mut() else { return };

    let mut stack_places = [0u64; 16];
    let mut stack_len = 0usize;
    let mut heap_places: Vec<u64> = Vec::new();
    for (&place, _) in named.by_place.range(start..end) {
        if heap_places.is_empty() && stack_len < stack_places.len() {
            stack_places[stack_len] = place;
            stack_len += 1;
        } else {
            if heap_places.is_empty() {
                heap_places.reserve(stack_len * 2);
                heap_places.extend_from_slice(&stack_places[..stack_len]);
            }
            heap_places.push(place);
        }
    }

    let places: &[u64] = if heap_places.is_empty() {
        &stack_places[..stack_len]
    } else {
        &heap_places
    };
    if places.is_empty() {
        return;
    }

    let mut moved = 0u64;
    let mut ended = 0u64;
    for &place in places {
        if let Some(entries) = named.by_place.remove(&place) {
            for (i, key) in entries {
                named.by_record.remove(&key);
                if let Some(e) = PLACED_TABLE.made(i) {
                    let generation = e.generation.load(Acquire);
                    e.generation.store(
                        if generation >= super::super::GENERATIONS {
                            1
                        } else {
                            generation + 1
                        },
                        Release,
                    );
                    if e.key.swap(0, AcqRel) != 0 {
                        moved += 1;
                    }
                }
                named.free.push(i);
                ended += 1;
            }
        }
    }

    if named.by_place.is_empty() {
        HAS_NAMED.store(false, Release);
    }
    drop(guard);

    if moved != 0 {
        MOVED.fetch_add(moved, Release);
        MOVED_OTHER.fetch_add(moved, Release);
    }
    if ended != 0 {
        count_n(N::NamedEnded, ended);
    }
}

pub(in crate::Graphics::Resources::Descriptor::Stage) const SHARDS: usize = 64;

pub(in crate::Graphics::Resources::Descriptor::Stage) type Map<T> =
    HashMap<u64, T, BuildHasherDefault<KeyHasher>>;

/// Cache-line-isolated shards preventing false sharing across concurrent workers.
pub(in crate::Graphics::Resources::Descriptor::Stage) static SHARED: [Apart<
    Mutex<Option<Map<Arc<Kept>>>>,
>; SHARDS] = [const { Apart(Mutex::new(None)) }; SHARDS];

pub(in crate::Graphics::Resources::Descriptor::Stage) static RANGED_PLACED: Mutex<
    Option<Ranged<u64, Arc<Kept>>>,
> = Mutex::new(None);

#[inline]
pub(in crate::Graphics::Resources::Descriptor::Stage) fn unranged(key: u64) -> Option<Arc<Kept>> {
    if !HAS_RANGED_PLACED.load(Acquire) {
        return None;
    }
    let mut guard = RANGED_PLACED.lock().unwrap_or_else(|e| e.into_inner());
    let ranged = guard.as_mut()?;
    let removed = ranged.remove(key);
    if ranged.by_id.is_empty() {
        HAS_RANGED_PLACED.store(false, Release);
    }
    removed
}

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor::Stage) fn shard(
    key: u64,
) -> &'static Mutex<Option<Map<Arc<Kept>>>> {
    const _: () = assert!(SHARDS.is_power_of_two());
    let mut h = KeyHasher::default();
    h.write_u64(key);
    &SHARED[((h.finish() >> 40) as usize) & (SHARDS - 1)]
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor::Stage) fn within(
    runs: &[(u64, u64)],
    start: u64,
    end: u64,
) -> bool {
    runs.iter().any(|&(from, to)| start >= from && end <= to)
}

#[derive(Clone, Copy)]
pub(crate) struct Quick {
    pub(crate) index: u32,
    pub(crate) texture: bool,
    pub(crate) carried: bool,
}

#[inline]
pub(crate) fn quick(r: &Record) -> Option<Quick> {
    match r.generation >> KIND_SHIFT {
        0 => {
            let key = entry_made(r.i)?.key.load(Acquire);
            let flags = (key >> 32) as u32;
            answers(key, r.generation).then_some(Quick {
                index: key as u32,
                texture: (flags & TEXTURE) != 0,
                carried: false,
            })
        }
        PLACED | MIP => {
            if (r.generation >> KIND_SHIFT) == PLACED
                && let Some(c) = carried(r)
            {
                return Some(Quick {
                    index: c.index,
                    texture: false,
                    carried: true,
                });
            }
            let (i, generation) = carried_entry(r)?;
            let key = PLACED_TABLE.made(i)?.key.load(Acquire);
            let flags = (key >> 32) as u32;
            answers(key, generation).then_some(Quick {
                index: key as u32,
                texture: (flags & TEXTURE) != 0,
                carried: false,
            })
        }
        _ => None,
    }
}

pub(in crate::Graphics::Resources::Descriptor::Stage) struct Carried {
    pub(in crate::Graphics::Resources::Descriptor::Stage) index: u32,
    pub(in crate::Graphics::Resources::Descriptor::Stage) slot: u32,
    pub(in crate::Graphics::Resources::Descriptor::Stage) serial: u64,
    pub(in crate::Graphics::Resources::Descriptor::Stage) position: u32,
}

#[inline(always)]
fn carried_check(r: &Record, slot: u32, serial: u64, position: u32) -> u32 {
    let lo = serial as u32;
    let hi = (serial >> 32) as u32;
    let mut h = KeyHasher::default();
    h.write_u64((u64::from(r.generation) << 32) | u64::from(r.i));
    h.write_u64(u64::from(slot) | (u64::from(lo) << 32));
    h.write_u64(u64::from(hi) | (u64::from(position) << 32));
    ((h.finish() >> 32) as u32) | 1
}

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor::Stage) fn carried_words(
    r: &Record,
    c: &Carried,
) -> [u32; 5] {
    [
        c.slot,
        c.serial as u32,
        (c.serial >> 32) as u32,
        c.position,
        carried_check(r, c.slot, c.serial, c.position),
    ]
}

pub(in crate::Graphics::Resources::Descriptor::Stage) const ENTRY: u32 = 0xFFFF_FE00;

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor::Stage) fn entry_words(
    r: &Record,
    i: u32,
    generation: u32,
) -> [u32; 5] {
    carried_words(
        r,
        &Carried {
            index: 0,
            slot: i,
            serial: u64::from(generation),
            position: ENTRY,
        },
    )
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor::Stage) fn carried_entry(
    r: &Record,
) -> Option<(u32, u32)> {
    let [i, generation, hi, position, check] = r.carried;
    if check == 0 || position != ENTRY || hi != 0 {
        return None;
    }
    (carried_check(r, i, u64::from(generation), ENTRY) == check).then_some((i, generation))
}

pub(in crate::Graphics::Resources::Descriptor::Stage) const BYTES: u32 = 0xFFFF_FD00;

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor::Stage) fn bytes_words(
    r: &Record,
    at: u64,
    len: u32,
) -> [u32; 5] {
    carried_words(
        r,
        &Carried {
            index: 0,
            slot: len,
            serial: at,
            position: BYTES,
        },
    )
}

#[inline]
pub(crate) fn carried_bytes(r: &Record) -> Option<(u64, u32)> {
    let [len, lo, hi, position, check] = r.carried;
    if check == 0 || position != BYTES {
        return None;
    }
    let at = u64::from(lo) | (u64::from(hi) << 32);
    (carried_check(r, len, at, BYTES) == check).then_some((at, len))
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor::Stage) fn carried(r: &Record) -> Option<Carried> {
    let [slot, lo, hi, position, check] = r.carried;
    if check == 0 || position == ENTRY || position == BYTES {
        return None;
    }
    let serial = u64::from(lo) | (u64::from(hi) << 32);
    if serial == 0 || carried_check(r, slot, serial, position) != check {
        return None;
    }
    let heap = heap()?;
    let index = heap.base.checked_add(slot)?;
    (heap.owner.get(slot as usize)?.load(Acquire) == serial).then_some(Carried {
        index,
        slot,
        serial,
        position,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Found {
    Table,
    Carried,
    Fallback,
}

pub(crate) struct Taken {
    pub(in crate::Graphics::Resources::Descriptor::Stage) shows: Shows,
    pub(crate) found: Found,
    pub(crate) made: bool,
}

pub(in crate::Graphics::Resources::Descriptor::Stage) enum Shows {
    Kept(*const Kept),
    Framed(*const Framed),
}

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor::Stage) fn live_ref<'a, T>(p: *const T) -> &'a T {
    // SAFETY: staged views remain pinned until all live lists using them call `Live::end`.
    unsafe { &*p }
}

impl Taken {
    #[inline(always)]
    pub(in crate::Graphics::Resources::Descriptor::Stage) fn kept(
        kept: &Arc<Kept>,
        found: Found,
        made: bool,
    ) -> Self {
        Taken {
            shows: Shows::Kept(Arc::as_ptr(kept)),
            found,
            made,
        }
    }

    #[inline(always)]
    pub(in crate::Graphics::Resources::Descriptor::Stage) fn framed(
        framed: *const Framed,
        found: Found,
        made: bool,
    ) -> Self {
        Taken {
            shows: Shows::Framed(framed),
            found,
            made,
        }
    }

    #[inline(always)]
    pub(crate) fn index(&self) -> u32 {
        match &self.shows {
            Shows::Kept(k) => live_ref(*k).staged.index,
            Shows::Framed(f) => live_ref(*f).index,
        }
    }

    #[inline(always)]
    pub(crate) fn view(&self) -> &View {
        match &self.shows {
            Shows::Kept(k) => &live_ref(*k).view,
            Shows::Framed(f) => &live_ref(*f).view,
        }
    }

    #[inline]
    pub(crate) fn answer(&self) -> Option<Answer<'_>> {
        #[inline(always)]
        fn unpack((copy, at, len): &Resolved) -> (&Arc<crate::Graphics::Shadow::Shadow>, u64, u64) {
            (copy, *at, *len)
        }
        match &self.shows {
            Shows::Kept(k) => {
                let k: &Kept = live_ref(*k);
                k.resolved
                    .as_ref()
                    .zip(k.range)
                    .map(|(c, range)| (unpack(c), k.stamp, range))
            }
            Shows::Framed(f) => {
                let f: &Framed = live_ref(*f);
                f.resolved.as_ref().map(|c| (unpack(c), f.stamp, f.range))
            }
        }
    }

    #[inline(always)]
    pub(crate) fn texture(&self) -> Option<&super::super::Host::TextureUse> {
        match &self.shows {
            Shows::Kept(k) => live_ref(*k).texture.as_ref(),
            Shows::Framed(_) => None,
        }
    }
}

pub(crate) enum Got {
    Staged(Taken),
    Direct(View),
    Refused(View),
    Gone,
    Other(View),
}

#[inline]
pub(crate) fn take(r: &Record, live: &Live) -> Got {
    debug_assert!(
        live.serial() != 0,
        "a staged view taken for a list not live"
    );
    match r.generation >> KIND_SHIFT {
        0 => take_kept(r.i, r.generation),
        PLACED => {
            if let Some(c) = carried(r)
                && let Some(taken) = take_carried(&c)
            {
                return Got::Staged(taken);
            }
            take_entry(r, true)
        }
        MIP => take_entry(r, true),
        _ => Got::Gone,
    }
}
