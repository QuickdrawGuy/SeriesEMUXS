use super::*;

use std::mem::MaybeUninit;

pub(in crate::Graphics::Resources::Descriptor::Stage) const BLOCK: u32 = 256;

pub(in crate::Graphics::Resources::Descriptor::Stage) const IDLE_FRAMES: u64 = 4;

pub(in crate::Graphics::Resources::Descriptor::Stage) const SWEEP_FRAMES: u64 = 4;

pub(in crate::Graphics::Resources::Descriptor::Stage) const FRAMED_MOST: usize = 1 << 15;

pub(in crate::Graphics::Resources::Descriptor::Stage) const LOG: usize = 1 << 16;

pub(in crate::Graphics::Resources::Descriptor::Stage) const MET_SCAN: usize = 4096;

pub(in crate::Graphics::Resources::Descriptor::Stage) const BUFFER: u32 = 1;

#[repr(align(64))]
pub(in crate::Graphics::Resources::Descriptor::Stage) struct Apart<T>(
    pub(in crate::Graphics::Resources::Descriptor::Stage) T,
);

impl<T> std::ops::Deref for Apart<T> {
    type Target = T;

    #[inline(always)]
    fn deref(&self) -> &T {
        &self.0
    }
}

pub(in crate::Graphics::Resources::Descriptor::Stage) struct Heap {
    pub(in crate::Graphics::Resources::Descriptor::Stage) _heap: ID3D12DescriptorHeap,
    pub(in crate::Graphics::Resources::Descriptor::Stage) cpu: usize,
    pub(in crate::Graphics::Resources::Descriptor::Stage) step: usize,
    pub(in crate::Graphics::Resources::Descriptor::Stage) base: u32,
    pub(in crate::Graphics::Resources::Descriptor::Stage) slots: u32,
    pub(in crate::Graphics::Resources::Descriptor::Stage) next: Apart<AtomicU32>,
    pub(in crate::Graphics::Resources::Descriptor::Stage) shifts:
        Option<Arc<super::super::Host::Shifts>>,
    pub(in crate::Graphics::Resources::Descriptor::Stage) free: Apart<Mutex<Vec<u32>>>,
    pub(in crate::Graphics::Resources::Descriptor::Stage) owner: Box<[AtomicU64]>,
    pub(in crate::Graphics::Resources::Descriptor::Stage) framed: Box<[AtomicPtr<Framed>]>,
}

// SAFETY: D3D12 descriptor heaps and atomics are safe to share across threads.
unsafe impl Send for Heap {}
// SAFETY: as above.
unsafe impl Sync for Heap {}

pub(in crate::Graphics::Resources::Descriptor::Stage) static REGION: Apart<OnceLock<Heap>> =
    Apart(OnceLock::new());

pub(crate) fn use_region(
    heap: &ID3D12DescriptorHeap,
    cpu: usize,
    step: u32,
    base: u32,
    slots: u32,
    shifts: Option<Arc<super::super::Host::Shifts>>,
) {
    let made = REGION.set(Heap {
        _heap: heap.clone(),
        cpu: cpu + base as usize * step as usize,
        step: step as usize,
        next: Apart(AtomicU32::new(0)),
        shifts,
        free: Apart(Mutex::new(Vec::new())),
        base,
        slots,
        owner: (0..slots).map(|_| AtomicU64::new(0)).collect(),
        framed: (0..slots)
            .map(|_| AtomicPtr::new(std::ptr::null_mut()))
            .collect(),
    });
    if made.is_err() {
        tracing::warn!(
            "staged views: a second shader-visible view heap, the lists of its tables name single slots, not staged views"
        );
    }
}

#[inline]
pub(crate) fn region_in(heap: &ID3D12DescriptorHeap) -> bool {
    REGION.get().is_some_and(|r| {
        windows::core::Interface::as_raw(&r._heap) == windows::core::Interface::as_raw(heap)
    })
}

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor::Stage) fn heap() -> Option<&'static Heap> {
    REGION.get()
}

#[inline(always)]
pub(crate) fn numbered(index: u32) -> Option<usize> {
    let heap = heap()?;
    index
        .checked_sub(heap.base)
        .filter(|&n| n < heap.slots)
        .map(|n| n as usize)
}

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor::Stage) fn cpu(
    heap: &Heap,
    slot: u32,
) -> D3D12_CPU_DESCRIPTOR_HANDLE {
    D3D12_CPU_DESCRIPTOR_HANDLE {
        ptr: heap.cpu + slot as usize * heap.step,
    }
}

pub(crate) struct Staged {
    pub(in crate::Graphics::Resources::Descriptor::Stage) slot: u32,
    pub(in crate::Graphics::Resources::Descriptor::Stage) index: u32,
    pub(in crate::Graphics::Resources::Descriptor::Stage) resource: Option<ID3D12Resource>,
}

// SAFETY: D3D12 resources are free-threaded.
unsafe impl Send for Staged {}
// SAFETY: as above.
unsafe impl Sync for Staged {}

impl Drop for Staged {
    fn drop(&mut self) {
        if let Some(heap) = heap() {
            heap.free
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(self.slot);
        }
        if let Some(resource) = self.resource.take() {
            crate::Graphics::Host::retire(resource);
        }
    }
}

pub(crate) struct FrameSet {
    pub(in crate::Graphics::Resources::Descriptor::Stage) serial: u64,
    pub(in crate::Graphics::Resources::Descriptor::Stage) inner: Mutex<SetInner>,
}

// SAFETY: D3D12 resources are free-threaded.
unsafe impl Send for FrameSet {}
// SAFETY: as above.
unsafe impl Sync for FrameSet {}

#[derive(Default)]
pub(in crate::Graphics::Resources::Descriptor::Stage) struct SetInner {
    pub(in crate::Graphics::Resources::Descriptor::Stage) slots: Vec<u32>,
    pub(in crate::Graphics::Resources::Descriptor::Stage) resources: Vec<ID3D12Resource>,
    pub(in crate::Graphics::Resources::Descriptor::Stage) framed: Vec<Arc<Framed>>,
}

pub(in crate::Graphics::Resources::Descriptor::Stage) static SETS: [AtomicU64; 4] =
    [const { AtomicU64::new(0) }; 4];

pub(in crate::Graphics::Resources::Descriptor::Stage) static SERIALS: AtomicU64 =
    AtomicU64::new(1);

pub(in crate::Graphics::Resources::Descriptor::Stage) static OPEN_SETS: Mutex<
    Vec<Weak<FrameSet>>,
> = Mutex::new(Vec::new());

pub(in crate::Graphics::Resources::Descriptor::Stage) static FRAMED_FROM: AtomicU64 =
    AtomicU64::new(u64::MAX);

pub(in crate::Graphics::Resources::Descriptor::Stage) static FRAMED_TO: AtomicU64 =
    AtomicU64::new(0);

impl FrameSet {
    pub(in crate::Graphics::Resources::Descriptor::Stage) fn new() -> Arc<Self> {
        SETS[0].fetch_add(1, Relaxed);
        let set = Arc::new(FrameSet {
            serial: SERIALS.fetch_add(1, Relaxed),
            inner: Mutex::default(),
        });
        let mut open = OPEN_SETS.lock().unwrap_or_else(|e| e.into_inner());
        open.retain(|s| s.strong_count() > 0);
        open.push(Arc::downgrade(&set));
        set
    }

    pub(in crate::Graphics::Resources::Descriptor::Stage) fn add(
        &self,
        heap: &Heap,
        framed: Framed,
        resource: Option<ID3D12Resource>,
    ) -> (Arc<Framed>, u32) {
        use windows::core::Interface;
        let slot = framed.slot;

        if framed.range.0 < FRAMED_FROM.load(SeqCst) {
            FRAMED_FROM.fetch_min(framed.range.0, SeqCst);
        }
        if framed.range.1 > FRAMED_TO.load(SeqCst) {
            FRAMED_TO.fetch_max(framed.range.1, SeqCst);
        }
        let framed = Arc::new(framed);
        heap.framed[slot as usize].store(Arc::as_ptr(&framed).cast_mut(), Release);
        heap.owner[slot as usize].store(self.serial, Release);
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.slots.push(slot);
        if let Some(resource) = resource {
            let raw = resource.as_raw();
            if !inner.resources.iter().any(|r| r.as_raw() == raw) {
                inner.resources.push(resource);
            }
        }
        let pos = inner.framed.len() as u32;
        inner.framed.push(Arc::clone(&framed));
        (framed, pos)
    }
}

impl Drop for FrameSet {
    fn drop(&mut self) {
        let inner = std::mem::take(self.inner.get_mut().unwrap_or_else(|e| e.into_inner()));
        SETS[0].fetch_sub(1, Relaxed);
        if let Some(heap) = heap() {
            for &slot in &inner.slots {
                heap.owner[slot as usize].store(0, Release);
            }
        }
        retire(Ended::Set(inner));
    }
}

pub(crate) struct Framed {
    pub(in crate::Graphics::Resources::Descriptor::Stage) view: View,
    pub(in crate::Graphics::Resources::Descriptor::Stage) slot: u32,
    pub(in crate::Graphics::Resources::Descriptor::Stage) index: u32,
    pub(in crate::Graphics::Resources::Descriptor::Stage) range: (u64, u64),
    pub(in crate::Graphics::Resources::Descriptor::Stage) stamp: u64,
    pub(in crate::Graphics::Resources::Descriptor::Stage) resolved: Option<Resolved>,
}

pub(in crate::Graphics::Resources::Descriptor::Stage) struct Order {
    pub(in crate::Graphics::Resources::Descriptor::Stage) serial: u64,
    pub(in crate::Graphics::Resources::Descriptor::Stage) live: BTreeSet<u64>,
    pub(in crate::Graphics::Resources::Descriptor::Stage) ended: VecDeque<(u64, Ended)>,
}

pub(in crate::Graphics::Resources::Descriptor::Stage) static ORDER: Mutex<Order> =
    Mutex::new(Order {
        serial: 0,
        live: BTreeSet::new(),
        ended: VecDeque::new(),
    });

impl Order {
    #[inline]
    pub(in crate::Graphics::Resources::Descriptor::Stage) fn ready_into(&mut self, out: &mut Vec<Ended>) {
        if self.ended.is_empty() {
            return;
        }
        let oldest = self.live.first().copied().unwrap_or(u64::MAX);
        if self.ended.front().is_none_or(|(stamp, _)| *stamp >= oldest) {
            return;
        }
        while self.ended.front().is_some_and(|(stamp, _)| *stamp < oldest) {
            if let Some((_, ended)) = self.ended.pop_front() {
                out.push(ended);
            }
        }
        if self.ended.is_empty() && self.ended.capacity() > 1024 {
            self.ended.shrink_to(256);
        }
    }
}

pub(in crate::Graphics::Resources::Descriptor::Stage) enum Ended {
    Kept(#[allow(dead_code)] Arc<Kept>),
    Set(SetInner),
}

// SAFETY: D3D12 resources are free-threaded.
unsafe impl Send for Ended {}

impl Drop for Ended {
    fn drop(&mut self) {
        let Ended::Set(inner) = self else { return };
        let SetInner {
            slots,
            resources,
            framed,
        } = std::mem::take(inner);
        SETS[2].fetch_add(1, Relaxed);
        if !slots.is_empty() {
            SETS[3].fetch_add(slots.len() as u64, Relaxed);
            if let Some(heap) = heap() {
                for &slot in &slots {
                    heap.framed[slot as usize].store(std::ptr::null_mut(), Relaxed);
                }
                heap.free
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .extend(slots);
            }
        }
        drop(framed);
        for resource in resources {
            crate::Graphics::Host::retire(resource);
        }
    }
}

#[cold]
#[inline(never)]
fn warn_waiting_most(waiting: usize, age: u64) {
    tracing::warn!(
        waiting,
        lists = age,
        "staged views: ended views and sets wait for a list made live that many lists ago, their slots \
         are not given back while it is live"
    );
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor::Stage) fn retire(ended: Ended) {
    retire_all(std::iter::once(ended));
}

pub(in crate::Graphics::Resources::Descriptor::Stage) fn retire_all(
    ended: impl IntoIterator<Item = Ended>,
) {
    let mut iter = ended.into_iter();
    let Some(first) = iter.next() else {
        return;
    };
    thread_local! {
        static READY_SCRATCH: std::cell::RefCell<Vec<Ended>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    READY_SCRATCH.with_borrow_mut(|ready| {
        ready.clear();
        {
            let mut order = ORDER.lock().unwrap_or_else(|e| e.into_inner());
            let stamp = order.serial;
            let push_one = |order: &mut Order, item: Ended| {
                count(match item {
                    Ended::Kept(_) => N::EndedViews,
                    Ended::Set(_) => N::EndedSets,
                });
                order.ended.push_back((stamp, item));
            };
            push_one(&mut order, first);
            for item in iter {
                push_one(&mut order, item);
            }
            order.ready_into(ready);

            if order.ended.len() > WAITING_MOST {
                static ONCE: std::sync::Once = std::sync::Once::new();
                if !ONCE.is_completed() {
                    let waiting = order.ended.len();
                    let age = order.serial - order.live.first().copied().unwrap_or(order.serial);
                    ONCE.call_once(|| warn_waiting_most(waiting, age));
                }
            }
        }
        ready.clear();
    });
}

pub(in crate::Graphics::Resources::Descriptor::Stage) const WAITING_MOST: usize = 1 << 16;

#[derive(Default)]
pub(crate) struct Live(pub(in crate::Graphics::Resources::Descriptor::Stage) u64);

impl Live {
    #[inline]
    pub(crate) fn begin(&mut self) -> u64 {
        if self.0 == 0 {
            let mut order = ORDER.lock().unwrap_or_else(|e| e.into_inner());
            order.serial += 1;
            let serial = order.serial;
            self.0 = serial;
            order.live.insert(serial);
        }
        self.0
    }

    #[inline(always)]
    pub(crate) fn serial(&self) -> u64 {
        self.0
    }

    #[inline]
    pub(crate) fn end(&mut self) {
        if self.0 == 0 {
            return;
        }
        let serial = self.0;
        self.0 = 0;
        thread_local! {
            static END_READY_SCRATCH: std::cell::RefCell<Vec<Ended>> = const { std::cell::RefCell::new(Vec::new()) };
        }
        END_READY_SCRATCH.with_borrow_mut(|ready| {
            ready.clear();
            {
                let mut order = ORDER.lock().unwrap_or_else(|e| e.into_inner());
                order.live.remove(&serial);
                order.ready_into(ready);
            }
            ready.clear();
        });
    }
}

impl Drop for Live {
    #[inline]
    fn drop(&mut self) {
        self.end();
    }
}

pub(in crate::Graphics::Resources::Descriptor::Stage) static SEQ: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Resources::Descriptor::Stage) static CHANGES: Mutex<
    VecDeque<(u64, u64, u64)>,
> = Mutex::new(VecDeque::new());

/// Fast-path empty indicators avoiding mutex acquisitions in [`changed`] when a map is empty.
pub(in crate::Graphics::Resources::Descriptor::Stage) static HAS_RANGED: AtomicBool =
    AtomicBool::new(false);
pub(in crate::Graphics::Resources::Descriptor::Stage) static HAS_RANGED_ENTRIES: AtomicBool =
    AtomicBool::new(false);
pub(in crate::Graphics::Resources::Descriptor::Stage) static HAS_RANGED_PLACED: AtomicBool =
    AtomicBool::new(false);

pub(crate) fn changed(start: u64, end: u64) {
    if end <= start {
        return;
    }
    {
        let mut log = CHANGES.lock().unwrap_or_else(|e| e.into_inner());
        let seq = SEQ.fetch_add(1, SeqCst) + 1;
        if log.len() == LOG {
            log.pop_front();
        }
        log.push_back((seq, start, end));
    }

    let mut moved_total = 0u64;

    if HAS_RANGED.load(Acquire) {
        let mut cleared = 0u64;
        if let Some(ranged) = RANGED.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            let (looked, searched) = ranged.meeting(start, end, |i, &generation| {
                if let Some(e) = entry_made(i) {
                    let key = e.key.load(Acquire);
                    if answers(key, generation)
                        && e.key.compare_exchange(key, 0, AcqRel, Relaxed).is_ok()
                    {
                        cleared += 1;
                    }
                }
            });
            count_n(N::Looked, looked);
            count_n(N::Searched, searched);
        }
        if cleared != 0 {
            moved_total += cleared;
            count_n(N::Cleared, cleared);
        }
    }

    if HAS_RANGED_ENTRIES.load(Acquire) {
        let mut cleared = 0u64;
        if let Some(ranged) = RANGED_ENTRIES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            let (looked, searched) = ranged.meeting(start, end, |i, &generation| {
                if let Some(e) = PLACED_TABLE.made(i) {
                    let key = e.key.load(Acquire);
                    if answers(key, generation)
                        && e.key.compare_exchange(key, 0, AcqRel, Relaxed).is_ok()
                    {
                        cleared += 1;
                    }
                }
            });
            count_n(N::LookedPlaced, looked);
            count_n(N::Searched, searched);
        }
        if cleared != 0 {
            moved_total += cleared;
            count_n(N::Cleared, cleared);
        }
    }

    if HAS_RANGED_PLACED.load(Acquire) {
        let mut met = 0u64;
        if let Some(ranged) = RANGED_PLACED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            let (looked, searched) = ranged.meeting(start, end, |_, kept| {
                if !kept.met.load(Relaxed) && !kept.met.swap(true, AcqRel) {
                    met += 1;
                }
            });
            count_n(N::LookedPlaced, looked);
            count_n(N::Searched, searched);
        }
        if met != 0 {
            moved_total += met;
            count_n(N::MetPlaced, met);
        }
    }

    if FRAMED_FROM.load(SeqCst) >= end || FRAMED_TO.load(SeqCst) <= start {
        if moved_total != 0 {
            MOVED.fetch_add(moved_total, Release);
        }
        count(N::PastFrames);
        return;
    }

    if let Some(heap) = heap() {
        const INLINE_SETS: usize = 16;
        let mut stack_sets: [MaybeUninit<Arc<FrameSet>>; INLINE_SETS] =
            [const { MaybeUninit::uninit() }; INLINE_SETS];
        let mut stack_len = 0usize;
        let mut heap_sets: Vec<Arc<FrameSet>> = Vec::new();
        {
            let open = OPEN_SETS.lock().unwrap_or_else(|e| e.into_inner());
            for weak in open.iter() {
                let Some(set) = weak.upgrade() else {
                    continue;
                };
                if heap_sets.is_empty() && stack_len < INLINE_SETS {
                    stack_sets[stack_len].write(set);
                    stack_len += 1;
                } else {
                    if heap_sets.is_empty() {
                        heap_sets.reserve(open.len());
                        for slot in &mut stack_sets[..stack_len] {
                            // SAFETY: `stack_sets[..stack_len]` were initialized above.
                            heap_sets.push(unsafe { slot.assume_init_read() });
                        }
                        stack_len = 0;
                    }
                    heap_sets.push(set);
                }
            }
        }

        let mut framed_cleared = 0u64;
        let scan_set = |set: &Arc<FrameSet>, framed_cleared: &mut u64| {
            let inner = set.inner.lock().unwrap_or_else(|e| e.into_inner());
            count_n(N::LookedFramed, inner.framed.len() as u64);
            for f in &inner.framed {
                if f.range.0 < end
                    && start < f.range.1
                    && heap.owner[f.slot as usize]
                        .compare_exchange(set.serial, 0, AcqRel, Relaxed)
                        .is_ok()
                {
                    *framed_cleared += 1;
                }
            }
        };

        if heap_sets.is_empty() {
            for slot in &mut stack_sets[..stack_len] {
                // SAFETY: `stack_sets[..stack_len]` were initialized and are dropped once here.
                let set = unsafe { slot.assume_init_read() };
                scan_set(&set, &mut framed_cleared);
            }
        } else {
            for set in &heap_sets {
                scan_set(set, &mut framed_cleared);
            }
        }

        if framed_cleared != 0 {
            moved_total += framed_cleared;
            count_n(N::Cleared, framed_cleared);
        }
    }

    if moved_total != 0 {
        MOVED.fetch_add(moved_total, Release);
    }
}

pub(in crate::Graphics::Resources::Descriptor::Stage) static MOVED: AtomicU64 = AtomicU64::new(0);

/// Records an untracked placement invalidation (no written memory range available).
#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor::Stage) fn moved_other() {
    MOVED.fetch_add(1, Release);
    MOVED_OTHER.fetch_add(1, Release);
}

pub(in crate::Graphics::Resources::Descriptor::Stage) static MOVED_OTHER: AtomicU64 =
    AtomicU64::new(0);

/// Returns how many placements moved without an associated written range.
#[inline(always)]
pub(crate) fn other_moves() -> u64 {
    MOVED_OTHER.load(Acquire)
}

#[inline(always)]
pub(crate) fn moved() -> u64 {
    MOVED.load(Acquire)
}

#[inline(always)]
pub(crate) fn seq() -> u64 {
    SEQ.load(SeqCst)
}

pub(crate) fn changes_in_into(after: u64, upto: u64, out: &mut Vec<(u64, u64)>) -> bool {
    out.clear();
    if upto <= after {
        return true;
    }
    let log = CHANGES.lock().unwrap_or_else(|e| e.into_inner());
    if log.front().is_none_or(|c| c.0 > after + 1) {
        return false;
    }
    let cap = (upto - after).min(log.len() as u64) as usize;
    out.reserve(cap);
    for &(seq, start, end) in log.iter().rev() {
        if seq > upto {
            continue;
        }
        if seq <= after {
            break;
        }
        out.push((start, end));
    }
    true
}

#[allow(dead_code)]
pub(crate) fn changes_in(after: u64, upto: u64) -> Option<Vec<(u64, u64)>> {
    let mut out = Vec::new();
    changes_in_into(after, upto, &mut out).then_some(out)
}

pub(crate) type Resolved = (Arc<crate::Graphics::Shadow::Shadow>, u64, u64);

pub(crate) type Answer<'a> = (
    (&'a Arc<crate::Graphics::Shadow::Shadow>, u64, u64),
    u64,
    (u64, u64),
);

pub(crate) fn met_since(stamp: u64, (start, end): (u64, u64)) -> bool {
    if SEQ.load(Acquire) <= stamp {
        return false;
    }
    let log = CHANGES.lock().unwrap_or_else(|e| e.into_inner());
    if log
        .get(log.len().saturating_sub(MET_SCAN))
        .is_some_and(|c| c.0 > stamp + 1)
    {
        return true;
    }
    for &(seq, a, b) in log.iter().rev().take(MET_SCAN) {
        if seq <= stamp {
            break;
        }
        if a < end && start < b {
            return true;
        }
    }
    false
}

#[derive(Default)]
pub(crate) struct KeyHasher(pub(in crate::Graphics::Resources::Descriptor::Stage) u64);
