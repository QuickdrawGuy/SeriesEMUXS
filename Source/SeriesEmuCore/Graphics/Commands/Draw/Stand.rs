use super::*;

impl State {
    #[allow(clippy::too_many_arguments)]
    pub(in crate::Graphics::Commands::Draw) fn stand(
        &mut self,
        list: &HostList,
        host: &crate::Graphics::Descriptor::Host::HostHeap,
        heap: &crate::Graphics::Descriptor::Heap,
        heap_key: usize,
        staged_here: bool,
        (table, first, described): (u64, u32, Described),
        now: Counts,
        reads: Reads<'_>,
        built: &mut Built,
        compute: bool,
    ) -> Option<()> {
        use crate::Graphics::TableFill::{self, N};
        let writes = match described {
            Described::Persistent(i) => TableFill::writes(i),
            _ => 0,
        };
        let list_id = list.id();
        let live_serial = self.live.serial();
        let stands = built.made
            && built.part == self.part
            && built.list == list_id
            && built.live == live_serial
            && built.heap == heap_key
            && built.writes == writes;

        let in_heap = entries_in(heap, table);
        let title = |k: u32| (k < in_heap).then_some(first + k);
        let handle = |k: u32| table + (u64::from(k) << 5);

        if !stands {
            crate::Graphics::CpuCost::stand_outcome(0);
            let layout = match described {
                Described::Transient(layout) => layout,
                _ => 0,
            };
            let mut from_before = std::mem::take(&mut built.prior)
                && layout != 0
                && built.layout == layout
                && built.part == self.part
                && built.list == list_id
                && built.live == live_serial
                && built.heap == heap_key
                && built.counts.moved == now.moved;
            let mut borrowed = false;
            if !from_before
                && layout != 0
                && let Some(i) = self.recent[usize::from(compute)].find(
                    layout,
                    self.part,
                    list_id,
                    live_serial,
                    heap_key,
                    now.moved,
                )
            {
                self.recent[usize::from(compute)].load(i, built);
                from_before = true;
                borrowed = true;
            }
            built.made = false;
            std::mem::swap(&mut built.entries, &mut built.before);
            std::mem::swap(&mut built.bytes, &mut built.before_bytes);
            built.entries.clear();
            built.bytes.clear();
            let count = TableFill::entries(described, &mut built.entries)?;
            const SHAPE: u32 = TableFill::INDEX | (3 << TableFill::CLASS_SHIFT);
            let from_before = from_before
                && count == built.count
                && built.entries.len() == built.before.len()
                && built
                    .entries
                    .iter()
                    .zip(&built.before)
                    .all(|(e, old)| ((e ^ old) & SHAPE) == 0);
            if !from_before {
                let target_len = count.max(1) as usize;
                built.words.clear();
                built.words.resize(target_len, host.title_null());
                built.at.clear();
                built.at.resize(target_len, 0);
                built.records.clear();
                built.records.resize(built.entries.len(), None);
            }

            let emptied =
                (built.counts.buffers, built.counts.textures) != (now.buffers, now.textures);
            let opened = built.counts.objects != now.objects;

            let mut changed = !from_before;
            let mut carried = 0u64;
            let mut next_bytes = 0usize;
            built.found.clear();
            if from_before {
                built.found.resize(built.words.len().div_ceil(64), 0);
            }

            for i in 0..built.entries.len() {
                let e = built.entries[i];
                let k = e & TableFill::INDEX;
                let k_usize = k as usize;
                let t = title(k);
                let h = handle(k);
                let (record, parsed) = match t {
                    Some(_) => {
                        let (words, parsed) =
                            crate::Graphics::Descriptor::staged_record_words(h);
                        (Some(words), parsed)
                    }
                    None => (None, None),
                };

                let before = (from_before && record.is_some() && built.records[i] == record)
                    .then(|| built.before[i]);
                let was_bytes = from_before && built.before_bytes.get(next_bytes) == Some(&k);
                next_bytes += usize::from(was_bytes);

                let carries = |old: u32| match Own::of(old) {
                    Own::None => true,
                    Own::Place if borrowed => was_bytes,
                    Own::Place => {
                        was_bytes
                            || (built.words[k_usize] & crate::ShaderIr::Emit::CONSTANTS_IN_HEAP)
                                != 0
                    }
                    Own::View | Own::Refused => false,
                };
                let kept = match before {
                    Some(old) if carries(old) => {
                        built.entries[i] = match Lasts::of(old) {
                            Lasts::Counts if emptied => old | OWED,
                            Lasts::Opening if opened => old | OWED,
                            _ => old,
                        };
                        if was_bytes {
                            built.bytes.push(k);
                        }
                        carried += 1;
                        continue;
                    }
                    Some(old) if !borrowed && Own::of(old) != Own::Place => {
                        Some((Own::of(old), built.words[k_usize]))
                    }
                    _ => None,
                };
                if from_before {
                    built.found[k_usize >> 6] |= 1u64 << (k & 63);
                }
                let entry = match t.and_then(|_| bytes_word(list, host, h, parsed)) {
                    Some(word) => {
                        built.bytes.push(k);
                        Entry {
                            word,
                            owed: false,
                            lasts: Lasts::List,
                            own: Own::Place,
                        }
                    }
                    None => self.list_entry(
                        list,
                        t,
                        host,
                        heap_key,
                        staged_here,
                        h,
                        parsed,
                        entry_kind(e),
                        reads.has(k),
                        kept,
                    )?,
                };
                changed |= entry.word != built.words[k_usize];
                built.words[k_usize] = entry.word;
                built.at[k_usize] = i as u16 + 1;
                built.records[i] = record;
                built.entries[i] = walked(e, &entry);
            }
            built.owe();
            if changed {
                (built.chunk, built.offset) = self.put(list, heap_key, host, &built.words)?;
            }
            (built.part, built.list, built.live, built.heap, built.writes) =
                (self.part, list_id, live_serial, heap_key, writes);
            (built.counts, built.count, built.layout, built.made) = (now, count, layout, true);
            built.seq = crate::Graphics::Descriptor::Stage::seq();
            built.other = crate::Graphics::Descriptor::Stage::other_moves();
            if layout != 0 {
                self.recent[usize::from(compute)].note(built);
            }
            TableFill::add(
                if matches!(described, Described::Persistent(_)) {
                    N::BuiltPersistent
                } else {
                    N::BuiltTransient
                },
                1,
            );
            TableFill::add(N::Entries, built.entries.len() as u64);
            TableFill::add(N::Bytes, built.bytes.len() as u64);
            if !from_before {
                return Some(());
            }
            TableFill::add(N::Carries, 1);
            TableFill::add(N::Carried, carried);
            TableFill::add(N::CarriesInPlace, u64::from(!changed));
        }

        if built.counts.moved != now.moved {
            crate::Graphics::CpuCost::stand_outcome(1);
            TableFill::add(N::Retaken, 1);
            let mut changed = false;
            let has_bytes = !built.bytes.is_empty();
            for e in &mut built.entries {
                let k = *e & TableFill::INDEX;
                if has_bytes && built.bytes.contains(&k) {
                    continue;
                }
                let word = &mut built.words[k as usize];
                let kept = match Own::of(*e) {
                    Own::None => None,
                    own => Some((own, *word)),
                };
                let h = handle(k);
                let entry = self.list_entry(
                    list,
                    title(k),
                    host,
                    heap_key,
                    staged_here,
                    h,
                    crate::Graphics::Descriptor::staged_record(h),
                    entry_kind(*e),
                    reads.has(k),
                    kept,
                );
                let Some(entry) = entry else {
                    built.made = false;
                    return None;
                };
                changed |= entry.word != *word;
                *word = entry.word;
                *e = walked(*e, &entry);
            }
            built.owe();
            if changed {
                let Some(place) = self.put(list, heap_key, host, &built.words) else {
                    built.made = false;
                    return None;
                };
                (built.chunk, built.offset) = place;
            }
            built.counts = now;
            built.seq = crate::Graphics::Descriptor::Stage::seq();
            built.other = crate::Graphics::Descriptor::Stage::other_moves();
            return Some(());
        }

        if built.counts != now {
            let emptied =
                (built.counts.buffers, built.counts.textures) != (now.buffers, now.textures);
            let opened = built.counts.objects != now.objects;
            if emptied {
                TableFill::add(N::Emptied, 1);
            }
            if opened {
                TableFill::add(N::Opened, 1);
            }
            for e in &mut built.entries {
                match Lasts::of(*e) {
                    Lasts::Counts if emptied => *e |= OWED,
                    Lasts::Opening if opened => *e |= OWED,
                    _ => {}
                }
            }
            built.owe();
            built.counts = now;
        }

        if built.owed == 0 {
            crate::Graphics::CpuCost::stand_outcome(2);
            built.found.clear();
            if stands {
                TableFill::add(N::Found, 1);
                TableFill::add(N::Skipped, 1);
            }
            return Some(());
        }

        let mut worked = 0u64;
        let mut work = |state: &mut Self, built: &mut Built, k: u32| {
            let k_usize = k as usize;
            let i = usize::from(built.at[k_usize]) - 1;
            let e = built.entries[i];
            worked += 1;
            if let Some(lasts) = state.read_entry(
                list,
                title(k),
                built.words[k_usize],
                handle(k),
                entry_kind(e),
            ) {
                built.entries[i] =
                    (e & !(OWED | (3 << LASTS_SHIFT))) | ((lasts as u32) << LASTS_SHIFT);
                built.owed -= 1;
                built.owing[k_usize >> 6] &= !(1u64 << (k & 63));
            }
        };
        let words_len = built.owing.len().min(reads.bits.len());
        for at in 0..words_len {
            let mut both =
                built.owing[at] & reads.bits[at] & !built.found.get(at).copied().unwrap_or(0);
            while both != 0 {
                work(self, built, ((at as u32) << 6) + both.trailing_zeros());
                both &= both - 1;
            }
        }
        for &k in reads.picks {
            if !reads.names(k)
                && built.owes(k)
                && !built
                    .found
                    .get((k as usize) >> 6)
                    .is_some_and(|w| (w & (1u64 << (k & 63))) != 0)
            {
                work(self, built, k);
            }
        }
        built.found.clear();
        if stands {
            if worked == 0 {
                TableFill::add(N::Found, 1);
            } else {
                TableFill::add(N::Worked, 1);
                TableFill::add(N::WorkedEntries, worked);
            }
        }
        Some(())
    }

    #[inline]
    pub(in crate::Graphics::Commands::Draw) fn read_entry(
        &mut self,
        list: &HostList,
        title: Option<u32>,
        word: u32,
        handle: u64,
        kind: ResourceType,
    ) -> Option<Lasts> {
        use crate::Graphics::Descriptor::Stage;
        if title.is_none() {
            return Some(Lasts::List);
        }
        if let Some(r) = crate::Graphics::Descriptor::staged_record(handle)
            && let Some(q) = Stage::quick(&r)
            && q.index == word
            && let Some(n) = Stage::numbered(word)
        {
            if self.seen.named.test(n)
                && let Some(lasts) = self.seen.ready(list, n, kind, q.texture)
            {
                count_view(Sight::Repeat);
                return Some(lasts);
            }
            if let Some(taken) = Stage::find(&r, &self.live)
                && taken.index() == word
            {
                return match readable(list, kind, taken.view(), Some(&taken)) {
                    Some(steady) if self.seen.named.test(n) => {
                        self.seen.made_ready(list, n, steady);
                        Some(steady.lasts())
                    }
                    _ => None,
                };
            }
        }
        match crate::Graphics::Descriptor::view(handle) {
            Some(View::Constant(..)) | None => Some(Lasts::List),
            Some(view) => readable(list, kind, &view, None).map(Steady::lasts),
        }
    }

    #[inline]
    pub(in crate::Graphics::Commands::Draw) fn built_mut(
        &mut self,
        compute: bool,
        at: At,
    ) -> &mut Box<Built> {
        match at {
            At::Slot(slot) => &mut self.table_slots[usize::from(compute)][usize::from(slot)].built,
            At::Persistent(i) => {
                let i = i as usize;
                if self.persistent.len() <= i {
                    self.persistent.resize_with(i + 1, Box::default);
                }
                &mut self.persistent[i]
            }
        }
    }

    #[inline(always)]
    pub(in crate::Graphics::Commands::Draw) fn built_ref(&self, compute: bool, at: At) -> &Built {
        match at {
            At::Slot(slot) => &self.table_slots[usize::from(compute)][usize::from(slot)].built,
            At::Persistent(i) => &self.persistent[i as usize],
        }
    }

    #[inline]
    pub(in crate::Graphics::Commands::Draw) fn place(
        &mut self,
        list: &HostList,
        heap_key: usize,
        host: &crate::Graphics::Descriptor::Host::HostHeap,
        n: usize,
    ) -> Option<(usize, u64, *mut u32)> {
        let Some((buffer, offset, _, to)) = list.scratch_view((n as u64) << 2) else {
            once!("draw: dropped, no scratch memory for a stage's table lists");
            return None;
        };
        let chunk = buffer.as_raw() as usize;
        if !self.list_views.contains_key(&(heap_key, chunk)) {
            let view = self.single(heap_key, host)?;
            // SAFETY: live D3D12 scratch buffer.
            let width = unsafe { buffer.GetDesc() }.Width;
            host.raw_at(view, &buffer, 0, width);
            self.list_views.insert((heap_key, chunk), view);
        }
        Some((chunk, offset, to.cast()))
    }

    #[inline]
    pub(in crate::Graphics::Commands::Draw) fn put(
        &mut self,
        list: &HostList,
        heap_key: usize,
        host: &crate::Graphics::Descriptor::Host::HostHeap,
        words: &[u32],
    ) -> Option<(usize, u64)> {
        let _put = PutTimer(crate::Graphics::CpuCost::started());
        let (chunk, offset, to) = self.place(list, heap_key, host, words.len())?;
        // SAFETY: `to` has room for `words.len()` dwords in scratch memory.
        unsafe { std::ptr::copy_nonoverlapping(words.as_ptr(), to, words.len()) };
        Some((chunk, offset))
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub(in crate::Graphics::Commands::Draw) fn list_entry(
        &mut self,
        list: &HostList,
        title: Option<u32>,
        host: &crate::Graphics::Descriptor::Host::HostHeap,
        heap_key: usize,
        staged_here: bool,
        handle: u64,
        record: Option<crate::Graphics::Descriptor::Record>,
        kind: ResourceType,
        read: bool,
        kept: Option<(Own, u32)>,
    ) -> Option<Entry> {
        let at = crate::Graphics::CpuCost::started();
        let out = self.list_entry_inner(
            list, title, host, heap_key, staged_here, handle, record, kind, read, kept,
        );
        crate::Graphics::CpuCost::ended(crate::Graphics::CpuCost::ENTRY, at);
        out
    }
}
