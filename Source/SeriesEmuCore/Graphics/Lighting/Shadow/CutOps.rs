use super::*;

impl Shadow {
pub(in crate::Graphics::Lighting::Shadow) fn cut(&self, ranges: &[(usize, usize)]) -> Vec<(usize, usize)> {
        let (start, end) = (self.start as usize, (self.start + self.len) as usize);
        joined(
            ranges
                .iter()
                .map(|&(a, b)| (a.max(start), b.min(end)))
                .filter(|r| r.0 < r.1)
                .collect(),
        )
    }

    pub(in crate::Graphics::Lighting::Shadow) fn busy(&self, from: usize, to: usize) -> Vec<(usize, usize)> {
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|&&(a, e)| a < to && e > from)
            .map(|&(a, e)| (a.max(from), e.min(to)))
            .collect()
    }

    pub(crate) fn carded(&self) -> bool {
        self.card.is_some()
    }

    pub(in crate::Graphics::Lighting::Shadow) fn card_changed(&self, from: usize, to: usize) {
        let Some(card) = &self.card else {
            return;
        };
        if from >= to {
            return;
        }
        let mut dirty = card.dirty.lock().unwrap_or_else(|e| e.into_inner());
        match dirty.last_mut() {
            Some(last) if from <= last.1 && to >= last.0 => {
                *last = (last.0.min(from), last.1.max(to))
            }
            _ => dirty.push((from, to)),
        }
    }

    pub(crate) fn card_sides(&self) -> Option<(&ID3D12Resource, Option<ID3D12Resource>, u64)> {
        let card = self.card.as_ref()?;
        let before = card
            .before
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        Some((&card.staging, before, card.size))
    }

    pub(crate) fn card_make_before(
        &self,
        make: impl FnOnce(u64) -> Option<ID3D12Resource>,
    ) -> bool {
        let Some(card) = &self.card else {
            return false;
        };
        let mut before = card.before.lock().unwrap_or_else(|e| e.into_inner());
        if before.is_some() {
            return false;
        }
        *before = make(card.size);
        if before.is_some() {
            CARD_BYTES[1].fetch_add(card_hash_bytes(card.size), Ordering::Relaxed);
        }
        before.is_some()
    }

    pub(crate) fn card_span(&self, address: usize, end: usize) -> Option<CardSpan> {
        let (from, to) = self.inside(address, end.saturating_sub(address));
        (from < to).then(|| card_span_of(self.start as usize, from, to))
    }

    pub(crate) fn card_run(&self, from: usize, to: usize) -> CardSpan {
        let to = to.min(self.len as usize);
        card_span_of(self.start as usize, from.min(to.saturating_sub(1)), to)
    }

    pub(crate) fn card_piece(&self, span: &CardSpan, i: u32) -> (usize, usize) {
        card_piece_of(self.start as usize, self.len as usize, span, i)
    }

    pub(crate) fn opening(&self, pieces: impl Iterator<Item = (usize, usize)>) {
        let start = self.start as usize;
        crate::Graphics::Watch::opening(pieces.map(|(at, n)| (start + at, n)));
    }

    pub(crate) fn card_merge(&self, at: usize, gpu: &[u8], title: &mut Vec<u8>) -> usize {
        let start = self.start as usize;
        if self.card.is_none() || at + gpu.len() > self.len as usize {
            return 0;
        }
        // SAFETY: inside the mapping (checked above); only the submitting

        let old = unsafe { std::slice::from_raw_parts_mut(self.data.add(at), gpu.len()) };
        let Some(first) = first_difference(gpu, old) else {
            return 0;
        };
        let last = last_difference(gpu, old).unwrap_or(first);
        let (at, n) = (at + first, last + 1 - first);
        let (gpu, old) = (&gpu[first..=last], &mut old[first..=last]);
        title.clear();
        title.resize(n, 0);
        let mut written = 0;
        if crate::Graphics::Host::read_into((start + at) as *const u8, title) {
            let mut runs = Vec::new();
            merge_piece(gpu, old, title, 0, &mut runs);
            old.copy_from_slice(title);
            written = store_runs(start + at, title, &runs);
        } else {
            old.copy_from_slice(gpu);
        }

        self.card_changed(at, at + n);
        written
    }

    pub(crate) fn card_merge_relay(
        &self,
        at: usize,
        gpu: &[u8],
        fetched_after: u64,
        title: &mut Vec<u8>,
    ) -> usize {
        let start = self.start as usize;
        let Some(card) = &self.card else {
            return 0;
        };
        if at + gpu.len() > self.len as usize {
            return 0;
        }
        let _side = self.before.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: inside the mapping (checked above). The offsets are in a

        let held = unsafe { std::slice::from_raw_parts_mut(self.data.add(at), gpu.len()) };
        let Some(first) = first_difference(gpu, held) else {
            return 0;
        };
        let last = last_difference(gpu, held).unwrap_or(first);
        let (at, n) = (at + first, last + 1 - first);
        let (gpu, held) = (&gpu[first..=last], &mut held[first..=last]);
        let skip: Vec<(usize, usize)> = {
            let dirty = card.dirty.lock().unwrap_or_else(|e| e.into_inner());
            let sent = card.sent.lock().unwrap_or_else(|e| e.into_inner());
            dirty
                .iter()
                .copied()
                .chain(
                    sent.iter()
                        .filter(|s| s.2 > fetched_after)
                        .map(|s| (s.0, s.1)),
                )
                .filter(|&(a, b)| a < at + n && b > at)
                .collect()
        };
        title.clear();
        title.resize(n, 0);
        let mapped = crate::Graphics::Host::read_into((start + at) as *const u8, title);
        let mut runs = Vec::new();
        for (a, b) in outside(at, at + n, skip) {
            let (a, b) = (a - at, b - at);

            merge_piece(&gpu[a..b], &held[a..b], &mut title[a..b], a, &mut runs);
            held[a..b].copy_from_slice(&gpu[a..b]);
        }
        if !mapped && !runs.is_empty() {
            let id = self.id;
            race(5, || {
                format!(
                    "copy {id} (card): merge of {:#x}+{n:#x} into its CPU side only, title memory not there",
                    start + at
                )
            });
        }
        if !mapped {
            return 0;
        }
        store_runs(start + at, title, &runs)
    }
}

pub(in crate::Graphics::Lighting::Shadow) struct Entry {
    pub(in crate::Graphics::Lighting::Shadow) end: u64,
    pub(in crate::Graphics::Lighting::Shadow) shadow: Option<Arc<Shadow>>,

    pub(in crate::Graphics::Lighting::Shadow) taken: bool,

    pub(in crate::Graphics::Lighting::Shadow) upload: bool,

    pub(in crate::Graphics::Lighting::Shadow) object: Option<Arc<crate::Graphics::BufferObjects::Object>>,
}

pub(in crate::Graphics::Lighting::Shadow) struct BufferIndex {
    pub(in crate::Graphics::Lighting::Shadow) keys: Vec<(u64, usize)>,
    pub(in crate::Graphics::Lighting::Shadow) ends: Vec<u64>,
    pub(in crate::Graphics::Lighting::Shadow) size: usize,
}

impl BufferIndex {
    pub(in crate::Graphics::Lighting::Shadow) fn of(map: &BTreeMap<(u64, usize), Entry>) -> Self {
        let size = map.len().next_power_of_two().max(1);
        let mut ends = vec![0u64; 2 * size];
        let mut keys = Vec::with_capacity(map.len());
        for (at, (key, entry)) in map.iter().enumerate() {
            keys.push(*key);
            ends[size + at] = entry.end;
        }
        for node in (1..size).rev() {
            ends[node] = ends[2 * node].max(ends[2 * node + 1]);
        }
        Self { keys, ends, size }
    }

    pub(in crate::Graphics::Lighting::Shadow) fn range_max(&self, mut l: usize, mut r: usize) -> u64 {
        let mut best = 0u64;
        l += self.size;
        r += self.size;
        while l < r {
            if l & 1 == 1 {
                best = best.max(self.ends[l]);
                l += 1;
            }
            if r & 1 == 1 {
                r -= 1;
                best = best.max(self.ends[r]);
            }
            l >>= 1;
            r >>= 1;
        }
        best
    }

    pub(in crate::Graphics::Lighting::Shadow) fn find_idx(&self, address: u64, end: u64) -> Option<(usize, usize)> {
        let below = self
            .keys
            .partition_point(|key| *key <= (address, usize::MAX));
        let mut node = self.size + below.checked_sub(1)?;
        if self.ends[node] < end {
            loop {
                if node == 1 {
                    return None;
                }
                if node & 1 == 1 && self.ends[node - 1] >= end {
                    node -= 1;
                    break;
                }
                node >>= 1;
            }
            while node < self.size {
                node = if self.ends[2 * node + 1] >= end {
                    2 * node + 1
                } else {
                    2 * node
                };
            }
        }
        let idx = node - self.size;
        (idx < self.keys.len()).then_some((idx, below))
    }

    pub(in crate::Graphics::Lighting::Shadow) fn find(&self, address: u64, end: u64) -> Option<(u64, usize)> {
        let (idx, _) = self.find_idx(address, end)?;
        Some(self.keys[idx])
    }

    pub(in crate::Graphics::Lighting::Shadow) fn find_span(&self, address: u64, end: u64) -> Option<((u64, usize), u64, u64)> {
        let (idx, below) = self.find_idx(address, end)?;
        let from = self.keys[below - 1].0;
        let passed = self.range_max(idx + 1, below);
        let until = self.keys.get(below).map_or(u64::MAX, |k| k.0);
        Some((self.keys[idx], from.max(passed), until))
    }
}

pub(in crate::Graphics::Lighting::Shadow) struct Buffers {
    pub(in crate::Graphics::Lighting::Shadow) map: BTreeMap<(u64, usize), Entry>,
    pub(in crate::Graphics::Lighting::Shadow) index: std::sync::OnceLock<BufferIndex>,
}

impl Buffers {
    pub(in crate::Graphics::Lighting::Shadow) const fn new() -> Self {
        Self {
            map: BTreeMap::new(),
            index: std::sync::OnceLock::new(),
        }
    }

    pub(in crate::Graphics::Lighting::Shadow) fn index(&self) -> &BufferIndex {
        self.index.get_or_init(|| BufferIndex::of(&self.map))
    }

    pub(in crate::Graphics::Lighting::Shadow) fn invalidate(&mut self) {
        self.index = std::sync::OnceLock::new();
    }

    pub(in crate::Graphics::Lighting::Shadow) fn insert(&mut self, key: (u64, usize), entry: Entry) -> Option<Entry> {
        self.invalidate();
        self.map.insert(key, entry)
    }

    pub(in crate::Graphics::Lighting::Shadow) fn remove(&mut self, key: &(u64, usize)) -> Option<Entry> {
        self.invalidate();
        self.map.remove(key)
    }

    pub(in crate::Graphics::Lighting::Shadow) fn get_mut(&mut self, key: &(u64, usize)) -> Option<&mut Entry> {
        self.map.get_mut(key)
    }

    pub(in crate::Graphics::Lighting::Shadow) fn range_mut<R: std::ops::RangeBounds<(u64, usize)>>(
        &mut self,
        range: R,
    ) -> std::collections::btree_map::RangeMut<'_, (u64, usize), Entry> {
        self.map.range_mut(range)
    }
}

impl std::ops::Deref for Buffers {
    type Target = BTreeMap<(u64, usize), Entry>;

    fn deref(&self) -> &Self::Target {
        &self.map
    }
}

pub(in crate::Graphics::Lighting::Shadow) static BUFFERS: RwLock<Buffers> = RwLock::new(Buffers::new());

pub(in crate::Graphics::Lighting::Shadow) fn buffers() -> std::sync::RwLockReadGuard<'static, Buffers> {
    BUFFERS.read().unwrap_or_else(|e| e.into_inner())
}

pub(in crate::Graphics::Lighting::Shadow) fn buffers_mut() -> std::sync::RwLockWriteGuard<'static, Buffers> {
    let map = BUFFERS.write().unwrap_or_else(|e| e.into_inner());
    // The interval index holds only the keys and each entry's end, and an
    // entry's end is set once, when it is inserted: only `insert` and
    // `remove` change what it answers, and they drop it themselves. Dropping
    // it at every write lock as well rebuilt it over every buffer (O(n)) after
    // writes that change neither, about 2 % of the title's busy threads
    // (profiled 10 Dec).
    OPENED.fetch_add(1, Ordering::Release);
    map
}

pub(in crate::Graphics::Lighting::Shadow) static OPENED: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Lighting::Shadow) struct Kept {
    pub(in crate::Graphics::Lighting::Shadow) opened: u64,
    pub(in crate::Graphics::Lighting::Shadow) from: u64,
    pub(in crate::Graphics::Lighting::Shadow) until: u64,
    pub(in crate::Graphics::Lighting::Shadow) end: u64,
    pub(in crate::Graphics::Lighting::Shadow) copy: std::rc::Rc<Arc<Shadow>>,
}

pub(crate) enum Found {
    Kept(std::rc::Rc<Arc<Shadow>>),
    Shared(Arc<Shadow>),
}

impl std::ops::Deref for Found {
    type Target = Arc<Shadow>;

    fn deref(&self) -> &Arc<Shadow> {
        match self {
            Found::Kept(copy) => copy,
            Found::Shared(copy) => copy,
        }
    }
}

impl Found {
    pub(crate) fn shared(self) -> Arc<Shadow> {
        match self {
            Found::Kept(copy) => Arc::clone(&copy),
            Found::Shared(copy) => copy,
        }
    }
}

pub(in crate::Graphics::Lighting::Shadow) const KEPT: usize = 4;

pub(in crate::Graphics::Lighting::Shadow) fn kept<R>(address: u64, end: u64, f: impl FnOnce(&std::rc::Rc<Arc<Shadow>>) -> R) -> Option<R> {
    let opened = OPENED.load(Ordering::Acquire);
    KEPT_ANSWERS.with_borrow(|(kept, _)| {
        kept.iter()
            .find(|k| k.opened == opened && k.from <= address && address < k.until && end <= k.end)
            .map(|k| f(&k.copy))
    })
}

pub(in crate::Graphics::Lighting::Shadow) fn keep(answer: Kept) {
    KEPT_ANSWERS.with_borrow_mut(|(kept, next)| {
        kept.retain(|k| k.opened == answer.opened);
        if kept.len() < KEPT {
            kept.push(answer);
        } else {
            *next %= KEPT;
            kept[*next] = answer;
            *next = (*next + 1) % KEPT;
        }
    });
}

pub(crate) enum Registered {
    Mirrored,

    Taken(bool),

    Uploaded(Arc<crate::Graphics::BufferObjects::Object>),
}

pub(crate) fn register(resource: usize, start: u64, len: u64) {
    let class = crate::Graphics::Wcheap::registering(start as usize, len as usize);
    insert(resource, start, len, class);
}

pub(crate) fn register_object(object: Arc<crate::Graphics::BufferObjects::Object>) {
    let (start, len) = (object.start as u64, object.len as u64);
    insert(0, start, len, Registered::Uploaded(object));
}

pub(crate) fn meets_registered(start: usize, len: usize) -> bool {
    let (start, end) = (start as u64, (start + len.max(1)) as u64);
    buffers()
        .range(..(end, 0))
        .rev()
        .take(256)
        .any(|(_, e)| e.end > start)
}

pub(in crate::Graphics::Lighting::Shadow) fn insert(resource: usize, start: u64, len: u64, class: Registered) {
    let end = start + len;
    let take = match class {
        Registered::Taken(data) => Some(data),
        _ => None,
    };
    let uploaded = matches!(class, Registered::Uploaded(_));
    let mut stale: Vec<Arc<Shadow>> = Vec::new();

    let mut told = end;
    {
        let mut map = buffers_mut();

        if !uploaded
            && crate::Graphics::BufferObjects::any()
            && map
                .range(..(end, 0))
                .rev()
                .take(256)
                .any(|(_, e)| e.end > start && e.object.as_ref().is_some_and(|o| o.in_class()))
        {
            crate::Graphics::BufferObjects::registered_over(start as usize, len as usize);
        }
        if take.is_some() || uploaded {
            let over: Vec<(u64, usize)> = map
                .range(..(end, 0))
                .rev()
                .take(256)
                .filter(|(k, e)| e.end > start && (k.1 != resource || uploaded))
                .map(|(k, _)| *k)
                .collect();
            for key in over {
                let gone = map.remove(&key);
                if let Some(entry) = &gone {
                    crate::Graphics::Descriptor::Stage::changed(key.0, entry.end);
                }
                let gone = gone.and_then(|e| e.shadow);
                if take.is_some() {
                    crate::Graphics::Wcheap::stale_entry(gone.is_some());
                }
                stale.extend(gone);
            }
        }
        let (taken, upload, object) = match class {
            Registered::Mirrored => (false, false, None),
            Registered::Taken(data) => (true, data, None),
            Registered::Uploaded(object) => (false, false, Some(object)),
        };
        if let Some(old) = map.insert(
            (start, resource),
            Entry {
                end,
                shadow: None,
                taken,
                upload,
                object,
            },
        ) {
            told = told.max(old.end);
        }

        crate::Graphics::Descriptor::Stage::changed(start, told);
    }
    for shadow in stale {
        crate::Graphics::Host::retire(shadow);
    }
    if take.is_some() {
        let windows = {
            let loose = LOOSE.lock().unwrap_or_else(|e| e.into_inner());
            loose
                .range((start.saturating_sub(WINDOW), 0)..(end, 0))
                .filter(|(k, _)| k.0 + k.1 > start)
                .count()
        };
        for _ in 0..windows {
            crate::Graphics::Regions::refused(
                crate::Graphics::Regions::Refused::WindowBefore,
                start as usize,
                len as usize,
            );
        }
    }
}

pub(crate) fn let_go_object(object: &Arc<crate::Graphics::BufferObjects::Object>) {
    let start = object.start as u64;
    let gone: Vec<Arc<Shadow>> = {
        let mut map = buffers_mut();
        let keys: Vec<(u64, usize)> = map
            .range((start, 0)..=(start, usize::MAX))
            .filter(|(_, e)| e.object.as_ref().is_some_and(|o| Arc::ptr_eq(o, object)))
            .map(|(k, _)| *k)
            .collect();
        keys.into_iter()
            .filter_map(|k| map.remove(&k))
            .filter_map(|e| {
                crate::Graphics::Descriptor::Stage::changed(start, e.end);
                e.shadow
            })
            .collect()
    };
    for shadow in gone {
        crate::Graphics::Host::retire(shadow);
    }
}
