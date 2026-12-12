use super::*;

#[cold]
#[inline(never)]
fn warn_staged_region_full(slots: u32) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        tracing::warn!(
            slots,
            "staged views: the staged region is full; views are made at single slots of their lists"
        );
    });
}

impl Mine {
    #[inline]
    pub(in crate::Graphics::Resources::Descriptor::Stage) fn begin(&mut self) {
        let frame = crate::Graphics::Frame::current();
        if frame != self.framed_in || self.made >= FRAMED_MOST {
            self.next_set(frame);
        }
        let told = crate::Graphics::Regions::told();
        if told != self.heap_told {
            self.refresh_heap(told);
        }
    }

    #[cold]
    #[inline(never)]
    fn refresh_heap(&mut self, told: u64) {
        self.heap_told = told;
        self.heap = crate::Graphics::Regions::graphics_heap();
    }

    #[inline]
    pub(in crate::Graphics::Resources::Descriptor::Stage) fn next_set(&mut self, frame: u64) {
        self.framed_in = frame;
        if self.made == 0 {
            return;
        }
        self.made = 0;
        self.fallback.clear();
        self.set = FrameSet::new();
        count(N::Sets);
    }

    pub(in crate::Graphics::Resources::Descriptor::Stage) fn frame(
        &mut self,
        heap: &Heap,
        view: View,
        range: (u64, u64),
    ) -> Result<(Arc<Framed>, u32), Got> {
        let Some(slot) = self.slot(heap) else {
            count(N::Direct);
            return Err(Got::Direct(view));
        };

        let stamp = SEQ.load(SeqCst);
        let Some((resource, shift)) = super::super::Host::make(&view, cpu(heap, slot)) else {
            self.slots.push(slot);
            count(N::Refused + refused_kind(&view));
            return Err(Got::Refused(view));
        };
        super::super::Host::write_shift(heap.shifts.as_deref(), heap.base + slot, shift);

        let resolved = super::super::Host::buffer_copy_by(&view)
            .filter(|(_, (at, len))| *at >= range.0 && at.saturating_add((*len).max(1)) <= range.1)
            .map(|((copy, at, len), _)| (copy.shared(), at, len));
        let framed = Framed {
            view,
            slot,
            index: heap.base + slot,
            range,
            stamp,
            resolved,
        };
        let (framed, position) = self.set.add(heap, framed, resource);
        self.made += 1;

        if SEQ.load(SeqCst) != stamp && met_since(stamp, range) {
            if heap.owner[slot as usize]
                .compare_exchange(self.set.serial, 0, AcqRel, Relaxed)
                .is_ok()
            {
                moved_other();
            }
            count(N::MetWhileMade);
        }
        Ok((framed, position))
    }

    #[inline(always)]
    pub(in crate::Graphics::Resources::Descriptor::Stage) fn slot(
        &mut self,
        heap: &Heap,
    ) -> Option<u32> {
        if let Some(slot) = self.slots.pop() {
            return Some(slot);
        }
        self.refill_slots(heap)
    }

    #[cold]
    #[inline(never)]
    fn refill_slots(&mut self, heap: &Heap) -> Option<u32> {
        {
            let mut free = heap.free.lock().unwrap_or_else(|e| e.into_inner());
            let n = free.len().min(BLOCK as usize);
            if n != 0 {
                let at = free.len() - n;
                self.slots.extend(free.drain(at..));
            }
        }
        if self.slots.is_empty() {
            let first = heap.next.fetch_add(BLOCK, Relaxed);
            if first.checked_add(BLOCK).is_none_or(|end| end > heap.slots) {
                heap.next.fetch_sub(BLOCK, Relaxed);
                warn_staged_region_full(heap.slots);
                return None;
            }
            self.slots.extend(first..first + BLOCK);
        }
        self.slots.pop()
    }
}

#[inline]
pub(crate) fn forgot(i: u32, generation: u32) {
    count(N::Releases);
    if let Some(e) = entry_made(i) {
        let key = e.key.load(Acquire);
        if answers(key, generation) && e.key.compare_exchange(key, 0, AcqRel, Relaxed).is_ok() {
            moved_other();
            count(N::Cleared);
        }
    }
}

#[inline(always)]
pub(crate) fn of_nothing(view: &View) -> bool {
    matches!(view, View::Shader(0, _) | View::Unordered(0, ..))
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor::Stage) fn refused_kind(view: &View) -> usize {
    let buffer =
        |r: &usize| usize::from(crate::Graphics::Resource::buffer_bytes(*r as This).is_some());
    match view {
        View::Shader(r, _) => buffer(r),
        View::Unordered(r, ..) => 2 + buffer(r),
        View::Placed(_, resource, _) if resource[0] == BUFFER => 4,
        _ => 5,
    }
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor::Stage) fn range(view: &View) -> Option<(u64, u64)> {
    match view {
        View::Placed(false, resource, desc) if resource[0] != BUFFER => {
            let address = u64::from(desc[10]) | (u64::from(desc[11]) << 32);
            Some((address, address.saturating_add(1)))
        }
        View::Placed(_, resource, desc) if resource[0] == BUFFER => {
            let len = u64::from(resource[4]) | (u64::from(resource[5]) << 32);
            let address = u64::from(desc[10]) | (u64::from(desc[11]) << 32);
            Some((address, address.saturating_add(len.max(1))))
        }
        View::Shader(r, _) | View::Unordered(r, _, _) => {
            let (data, len) = crate::Graphics::Resource::buffer_bytes(*r as This)?;
            Some((data as u64, (data as u64).saturating_add(len.max(1))))
        }
        _ => None,
    }
}

pub(crate) fn sweep() {
    static SWEPT: AtomicU64 = AtomicU64::new(0);
    let frame = crate::Graphics::Frame::current();
    let last = SWEPT.load(Relaxed);
    if frame < last + SWEEP_FRAMES
        || SWEPT
            .compare_exchange(last, frame, Relaxed, Relaxed)
            .is_err()
    {
        return;
    }

    let now = frame + 1;
    let mut to_retire: Vec<Ended> = Vec::new();
    let mut moved_total = 0u64;

    for (table, ranged, has_ranged, let_go) in [
        (&TABLE, &RANGED, &HAS_RANGED, N::LetGo),
        (
            &PLACED_TABLE,
            &RANGED_ENTRIES,
            &HAS_RANGED_ENTRIES,
            N::LetGoPlaced,
        ),
    ] {
        for (p, page_lock) in table.0.iter().enumerate() {
            let Some(page) = page_lock.get() else {
                continue;
            };
            for (n, e) in page.iter().enumerate() {
                let used = e.used.load(Relaxed);
                if used == 0 {
                    continue;
                }
                let key = e.key.load(Acquire);
                if key != 0
                    && (used + IDLE_FRAMES >= now
                        || e.key.compare_exchange(key, 0, AcqRel, Relaxed).is_err())
                {
                    continue;
                }
                if key != 0 {
                    moved_total += 1;
                }
                let Ok(mut held) = e.kept.try_lock() else {
                    continue;
                };
                if e.key.load(Acquire) != 0 {
                    continue;
                }
                e.used.store(0, Relaxed);
                e.view.store(std::ptr::null_mut(), Release);
                if let Some(kept) = held.take() {
                    count(let_go);
                    to_retire.push(Ended::Kept(kept));
                }
                // Keep range removal under the entry lock to serialize with concurrent makers.
                if has_ranged.load(Acquire)
                    && let Some(ranged_map) =
                        ranged.lock().unwrap_or_else(|e| e.into_inner()).as_mut()
                {
                    ranged_map.remove((p * PAGE + n) as u32);
                    if ranged_map.by_id.is_empty() {
                        has_ranged.store(false, Release);
                    }
                }
            }
        }
    }

    if moved_total != 0 {
        MOVED.fetch_add(moved_total, Release);
    }

    let mut idle_keys: Vec<u64> = Vec::new();
    let mut gone: Vec<Arc<Kept>> = Vec::new();
    let mut unindexed: Vec<Arc<Kept>> = Vec::new();

    for shared_shard in &SHARED {
        idle_keys.clear();
        gone.clear();
        unindexed.clear();

        if let Some(shared) = shared_shard
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_mut()
        {
            if !shared.is_empty() {
                for (&key, view) in shared.iter() {
                    if view.used.load(Relaxed) + IDLE_FRAMES < now {
                        idle_keys.push(key);
                    }
                }
                if !idle_keys.is_empty() {
                    let mut any_ranged = false;
                    for &key in &idle_keys {
                        if let Some(view) = shared.remove(&key) {
                            any_ranged |= view.range.is_some();
                            gone.push(view);
                        }
                    }
                    if any_ranged
                        && HAS_RANGED_PLACED.load(Acquire)
                        && let Some(ranged) = RANGED_PLACED
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .as_mut()
                    {
                        for view in &gone {
                            if view.range.is_some()
                                && let Some(old) = ranged.remove(view.key)
                            {
                                unindexed.push(old);
                            }
                        }
                        if ranged.by_id.is_empty() {
                            HAS_RANGED_PLACED.store(false, Release);
                        }
                    }
                    count_n(N::LetGoPlaced, gone.len() as u64);
                }
            }
        }

        if !gone.is_empty() {
            to_retire.extend(gone.drain(..).map(Ended::Kept));
        }
        unindexed.clear();
    }

    if !to_retire.is_empty() {
        retire_all(to_retire);
    }

    let mines: Vec<Arc<Mutex<Mine>>> = MINES.lock().unwrap_or_else(|e| e.into_inner()).clone();
    for mine in mines {
        let Ok(mut mine) = mine.try_lock() else {
            continue;
        };
        if frame >= mine.framed_in + 4 * SWEEP_FRAMES {
            mine.next_set(frame);
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Way {
    Bytes,
    Typed,
    Unordered,
    Outside,
}

#[derive(Clone, Copy)]
#[allow(dead_code)]
pub(in crate::Graphics::Resources::Descriptor::Stage) enum N {
    Made = 0,
    Nulls = 4,
    Direct = 5,
    Refused = 6,
    Gone = 12,
    Stale = 13,
    Releases = 14,
    Cleared = 15,
    MetWhileMade = 16,
    LetGo = 17,
    LetGoPlaced = 18,
    Carried = 19,
    FallbackFound = 20,
    FallbackMade = 21,
    Sets = 22,
    PlacedClass = 23,
    CarriedClass = 26,
    Looked = 29,
    LookedFramed = 30,
    PastFrames = 31,
    LookedPlaced = 32,
    Searched = 33,
    Named = 34,
    NamedAgain = 35,
    NamedEnded = 36,
    NamedGone = 37,
    NamedPieces = 38,
    EndedViews = 39,
    EndedSets = 40,
    MetPlaced = 41,
    End = 42,
}

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor::Stage) fn count(n: impl Into<usize>) {
    count_n(n, 1);
}

#[inline(always)]
#[allow(unused_variables)]
pub(in crate::Graphics::Resources::Descriptor::Stage) fn count_n(n: impl Into<usize>, by: u64) {}

impl From<N> for usize {
    #[inline(always)]
    fn from(n: N) -> usize {
        n as usize
    }
}

impl std::ops::Add<usize> for N {
    type Output = usize;

    #[inline(always)]
    fn add(self, k: usize) -> usize {
        self as usize + k
    }
}
