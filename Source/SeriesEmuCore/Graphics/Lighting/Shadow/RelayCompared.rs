use super::*;

impl Shadow {
    #[inline]
    pub(crate) fn relay_compared(&self, address: usize, len: usize) {
        let (from, to) = self.inside(address, len);
        self.compared(from, to);
    }

    pub(crate) fn relay_merge(
        &self,
        at: usize,
        n: usize,
        now: &mut Vec<u8>,
        title: &mut Vec<u8>,
    ) -> usize {
        let start = self.start as usize;
        if self.card.is_some() || self.owned || n == 0 || at + n > self.len as usize {
            return 0;
        }
        let mut snapshot = self.before.lock().unwrap_or_else(|e| e.into_inner());
        let Some(before) = snapshot.as_mut() else {
            let (id, start) = (self.id, self.start as usize);
            race(4, || {
                format!(
                    "copy {id}: merge of {:#x}+{n:#x} found no snapshot",
                    start + at
                )
            });
            return 0;
        };
        if self.mapped {
            mapped_read(3, n);
        }
        now.clear();
        now.reserve(n);
        // SAFETY: `at + n <= self.len` verified above; `now` has capacity `>= n`.
        unsafe {
            std::ptr::copy_nonoverlapping(self.data.add(at), now.as_mut_ptr(), n);
            now.set_len(n);
        }
        // SAFETY: snapshot covers `self.len`.
        let held = unsafe { std::slice::from_raw_parts_mut(before.as_mut_ptr().add(at), n) };
        let Some(first) = first_difference(now, held) else {
            return 0;
        };
        let last = last_difference(now, held).unwrap_or(first);
        let (at, n) = (at + first, last + 1 - first);
        let (now, held) = (&now[first..=last], &mut held[first..=last]);
        title.clear();
        title.resize(n, 0);

        if !crate::Graphics::Host::read_into((start + at) as *const u8, title) {
            let id = self.id;
            race(5, || {
                format!(
                    "copy {id}: merge of {:#x}+{n:#x} left, title memory not there",
                    start + at
                )
            });
            return 0;
        }
        let mut runs = Vec::new();
        merge_piece(now, held, title, 0, &mut runs);
        held.copy_from_slice(now);
        store_runs(start + at, title, &runs)
    }

    pub(crate) fn copy_back_done(&self, ranges: &[(usize, usize)]) {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        let free = self
            .flights
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .done(ranges);
        if free.len() <= 8 {
            pending.retain(|r| !free.contains(r));
        } else {
            let free: std::collections::HashSet<(usize, usize)> = free.into_iter().collect();
            pending.retain(|r| !free.contains(r));
        }
        if !pending.is_empty() || self.card.is_some() {
            return;
        }
        let mut before = self.before.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(bytes) = before.take() {
            drop(before);
            {
                let (lo, hi) = (
                    bytes.as_ptr() as usize,
                    bytes.as_ptr() as usize + bytes.capacity(),
                );
                let snaps = SNAPS.lock().unwrap_or_else(|e| e.into_inner());
                let noted = snaps
                    .iter()
                    .filter(|&&(_, to, _)| to >= lo && to < hi)
                    .count();
                if noted > 0 {
                    let (id, start) = (self.id, self.start);
                    race(2, || {
                        format!(
                            "copy {id} at {start:#x}: snapshot given back with {noted} parts noted, {} ranges released now",
                            ranges.len()
                        )
                    });
                }
            }
            give_back(bytes);
        }
    }

    #[inline]
    pub(crate) fn writes_pending(&self) -> bool {
        !self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty()
    }

    pub(crate) fn stale_why(&self, address: usize, len: usize) -> Option<usize> {
        let (start, end) = (self.start as usize, (self.start + self.len) as usize);
        let (from, to) = (address.max(start), (address + len).min(end));
        if from >= to {
            return None;
        }
        let busy: Vec<(usize, usize)> = self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|&&(a, e)| a < to && e > from)
            .map(|&(a, e)| (a.max(from), e.min(to)))
            .collect();
        if busy.is_empty() {
            return None;
        }
        if self.watched.load(Ordering::Relaxed) == NOT_WATCHED {
            return Some(0);
        }
        let base = start / PAGE;
        let copied = self.copied.lock().unwrap_or_else(|e| e.into_inner());
        busy.into_iter()
            .find_map(|(a, e)| match crate::Graphics::Watch::asked(a, e) {
                Some((_, written)) => written
                    .into_iter()
                    .any(|(page, write)| {
                        page >= base
                            && copied
                                .get(page - base)
                                .is_none_or(|&at| at == 0 || write > at)
                    })
                    .then_some(2),
                None => Some(1),
            })
    }

    pub(crate) fn merge_under_writes(
        &self,
        address: usize,
        len: usize,
        runs_left: &mut usize,
    ) -> bool {
        let (start, end) = (self.start as usize, (self.start + self.len) as usize);
        let (from, to) = (address.max(start), (address + len).min(end));
        if from >= to || self.owned {
            return false;
        }

        let busy: Vec<(usize, usize)> = {
            let pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            pending
                .iter()
                .filter(|&&(a, e)| a < to && e > from && !pending.closed(&(a, e)))
                .map(|&(a, e)| (a.max(from), e.min(to)))
                .collect()
        };
        if busy.is_empty() {
            return false;
        }
        if self.watched.load(Ordering::Relaxed) == NOT_WATCHED {
            MERGE_SETTLES[0].fetch_add(1, Ordering::Relaxed);
            return true;
        }
        let base = start / PAGE;
        let mut title = vec![0u8; PAGE];
        for (a, e) in busy {
            let Some((now, written)) = crate::Graphics::Watch::writes(a, e) else {
                MERGE_SETTLES[1].fetch_add(1, Ordering::Relaxed);
                return true;
            };
            let stale: Vec<usize> = {
                let copied = self.copied.lock().unwrap_or_else(|e| e.into_inner());
                written
                    .into_iter()
                    .filter(|&(page, write)| {
                        page >= base
                            && copied
                                .get(page - base)
                                .is_none_or(|&at| at == 0 || write > at)
                    })
                    .map(|(page, _)| page)
                    .collect()
            };
            for page in stale {
                let (lo, hi) = ((page * PAGE).max(a), ((page + 1) * PAGE).min(e));
                if lo >= hi {
                    continue;
                }
                let n = hi - lo;
                let title = &mut title[..n];

                let mut before = self.before.lock().unwrap_or_else(|e| e.into_inner());
                if !crate::Graphics::Host::read_into(lo as *const u8, title) {
                    continue;
                }
                MERGED[0].fetch_add(1, Ordering::Relaxed);
                let at = lo - start;
                if self.card.is_some() {
                    // SAFETY: inside CPU-side mapping of card copy.
                    let held = unsafe { std::slice::from_raw_parts_mut(self.data.add(at), n) };
                    let runs = changed_runs(title, held);
                    if runs.len() > *runs_left {
                        MERGE_SETTLES[3].fetch_add(1, Ordering::Relaxed);
                        return true;
                    }
                    *runs_left -= runs.len();
                    let mut merged_bytes = 0u64;
                    let merged_runs = runs.len() as u64;
                    for (r, m) in runs {
                        held[r..r + m].copy_from_slice(&title[r..r + m]);
                        self.card_changed(at + r, at + r + m);
                        merged_bytes += m as u64;
                    }
                    if merged_runs != 0 {
                        MERGED[1].fetch_add(merged_runs, Ordering::Relaxed);
                        MERGED[2].fetch_add(merged_bytes, Ordering::Relaxed);
                    }
                } else {
                    let Some(snapshot) = before.as_mut() else {
                        MERGE_SETTLES[2].fetch_add(1, Ordering::Relaxed);
                        return true;
                    };
                    // SAFETY: snapshot covers `self.len`.
                    let held =
                        unsafe { std::slice::from_raw_parts_mut(snapshot.as_mut_ptr().add(at), n) };
                    let runs = changed_runs(title, held);
                    let mut merged_bytes = 0u64;
                    let merged_runs = runs.len() as u64;
                    for (r, m) in runs {
                        // SAFETY: within mapped copy.
                        unsafe {
                            std::ptr::copy_nonoverlapping(
                                title.as_ptr().add(r),
                                self.data.add(at + r),
                                m,
                            );
                        }
                        held[r..r + m].copy_from_slice(&title[r..r + m]);
                        merged_bytes += m as u64;
                    }
                    if merged_runs != 0 {
                        MERGED[1].fetch_add(merged_runs, Ordering::Relaxed);
                        MERGED[2].fetch_add(merged_bytes, Ordering::Relaxed);
                    }
                }
                drop(before);

                if (page * PAGE).max(start) >= a && ((page + 1) * PAGE).min(end) <= e {
                    let mut copied = self.copied.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(at) = copied.get_mut(page - base) {
                        *at = now;
                    }
                }
            }
        }
        false
    }

    pub(crate) fn update(&self, address: usize, len: usize) -> usize {
        let _zone = crate::Profiling::zone_fine!("mirror: bring a range up to date");
        if self.owned {
            return 0;
        }
        let (start, end) = (self.start as usize, (self.start + self.len) as usize);
        let (from, to) = (address.max(start), (address + len).min(end));
        if from >= to {
            return 0;
        }
        let mut busy: Vec<(usize, usize)> = self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .copied()
            .filter(|&(a, e)| a < to && e > from)
            .collect();

        if crate::Graphics::Finals::touches(from, to) {
            if let Some(bytes) = self.update_final(&outside(from, to, busy.clone())) {
                return bytes;
            }
        }
        if !busy.is_empty() {
            busy.sort_unstable();
            let mut at = from;
            let mut bytes = 0usize;
            for (a, e) in busy {
                if a > at {
                    bytes += self.update_free(at, a);
                }
                at = at.max(e);
            }
            if at < to {
                bytes += self.update_free(at, to);
            }
            return bytes;
        }
        self.update_free(from, to)
    }

    pub(in crate::Graphics::Lighting::Shadow) fn update_final(
        &self,
        gaps: &[(usize, usize)],
    ) -> Option<usize> {
        let mut any = false;
        let mut bytes = 0;
        let mut pieces: Vec<(usize, usize, (usize, usize))> = Vec::with_capacity(gaps.len());
        for &(from, to) in gaps {
            let once = |a: usize, b: usize| self.copy(a, b);
            match crate::Graphics::Finals::refresh(
                &self.held,
                from,
                to,
                crate::Graphics::Finals::Path::Refresh,
                once,
            ) {
                Some((plain, copied)) => {
                    any = true;
                    bytes += copied;
                    pieces.extend(plain.into_iter().map(|(a, b)| (a, b, (from, to))));
                }
                None => pieces.push((from, to, (from, to))),
            }
        }
        if !any {
            return None;
        }
        Some(bytes + self.update_pieces(&pieces))
    }

    pub(in crate::Graphics::Lighting::Shadow) fn update_pieces(
        &self,
        pieces: &[(usize, usize, (usize, usize))],
    ) -> usize {
        let mut bytes = 0;
        let mut group: Vec<(usize, usize)> = Vec::new();
        let mut i = 0;
        while i < pieces.len() {
            let span = pieces[i].2;
            let mut k = i + 1;
            while k < pieces.len()
                && pieces[k].2 == span
                && pieces[k].0 / PAGE <= (pieces[k - 1].1 - 1) / PAGE + 1
            {
                k += 1;
            }
            group.clear();
            group.extend(pieces[i..k].iter().map(|&(a, b, _)| (a, b)));
            i = k;
            let (first, last) = (group[0].0, group[group.len() - 1].1);
            if self.watched.load(Ordering::Relaxed) != NOT_WATCHED {
                if let Some((now, written)) = crate::Graphics::Watch::writes(first, last) {
                    self.watched.store(1, Ordering::Relaxed);
                    bytes += self.copy_stale_pieces(&group, span, now, &written);
                    continue;
                }
                self.watched.store(NOT_WATCHED, Ordering::Relaxed);
            }
            for &(a, b) in &group {
                bytes += self.update_free(a, b);
            }
        }
        bytes
    }

    pub(in crate::Graphics::Lighting::Shadow) fn copy_stale_pieces(
        &self,
        pieces: &[(usize, usize)],
        span: (usize, usize),
        now: u64,
        written: &[(usize, u64)],
    ) -> usize {
        let base = self.start as usize / PAGE;
        let (start, end) = (self.start as usize, (self.start + self.len) as usize);
        let first = pieces[0].0 / PAGE;
        let last = (pieces[pieces.len() - 1].1 - 1) / PAGE;
        let mut copied = self.copied.lock().unwrap_or_else(|e| e.into_inner());
        let mut writes = written.iter().skip_while(|&&(p, _)| p < first).peekable();

        let mut stale: Vec<bool> = Vec::with_capacity(last + 1 - first);
        for page in first..=last {
            let write = match writes.peek() {
                Some(&&(p, w)) if p == page => {
                    writes.next();
                    w
                }
                _ => 0,
            };
            let at = &mut copied[page - base];
            if *at == 0 || write > *at {
                stale.push(true);
                if (page * PAGE).max(start) >= span.0 && ((page + 1) * PAGE).min(end) <= span.1 {
                    *at = now;
                }
            } else {
                stale.push(false);
            }
        }
        let mut bytes = 0;
        for &(a, b) in pieces {
            let mut run: Option<usize> = None;
            let (lo, hi) = (a / PAGE, (b - 1) / PAGE);
            for page in lo..=hi + 1 {
                let is_stale = page <= hi && stale[page - first];
                if is_stale {
                    run.get_or_insert(page);
                } else if let Some(r) = run.take() {
                    bytes += self.copy((r * PAGE).max(a), (page * PAGE).min(b));
                }
            }
        }
        bytes
    }

    #[inline]
    pub(in crate::Graphics::Lighting::Shadow) fn update_free(&self, from: usize, to: usize) -> usize {
        if self.watched.load(Ordering::Relaxed) != NOT_WATCHED {
            if let Some((now, written)) = crate::Graphics::Watch::writes(from, to) {
                self.watched.store(1, Ordering::Relaxed);
                return self.copy_stale(from, to, now, &written);
            }
            self.watched.store(NOT_WATCHED, Ordering::Relaxed);
        }
        self.copy(from, to);
        to - from
    }

    pub(in crate::Graphics::Lighting::Shadow) fn copy_stale(
        &self,
        from: usize,
        to: usize,
        now: u64,
        written: &[(usize, u64)],
    ) -> usize {
        let base = self.start as usize / PAGE;
        let (start, end) = (self.start as usize, (self.start + self.len) as usize);
        let mut copied = self.copied.lock().unwrap_or_else(|e| e.into_inner());
        let mut writes = written.iter().peekable();
        let (mut bytes, mut run) = (0, None);
        let last = (to - 1) / PAGE;
        for page in from / PAGE..=last {
            let write = match writes.peek() {
                Some(&&(p, w)) if p == page => {
                    writes.next();
                    w
                }
                _ => 0,
            };
            let at = &mut copied[page - base];
            if *at == 0 || write > *at {
                if (page * PAGE).max(start) >= from && ((page + 1) * PAGE).min(end) <= to {
                    *at = now;
                }
                run.get_or_insert(page);
            } else if let Some(first) = run.take() {
                bytes += self.copy((first * PAGE).max(from), (page * PAGE).min(to));
            }
        }
        if let Some(first) = run {
            bytes += self.copy((first * PAGE).max(from), ((last + 1) * PAGE).min(to));
        }
        bytes
    }

    #[inline]
    pub(in crate::Graphics::Lighting::Shadow) fn copy_piece(
        &self,
        start: usize,
        from: usize,
        to: usize,
    ) -> usize {
        if from >= to {
            return 0;
        }
        // SAFETY: `from..to` lies inside the mapped buffer.
        let at = unsafe { self.data.add(from - start) };
        crate::Graphics::Host::copy_mapped(at, from as *const u8, to - from, false);
        self.card_changed(from - start, to - start);
        to - from
    }

    pub(in crate::Graphics::Lighting::Shadow) fn copy(&self, from: usize, to: usize) -> usize {
        let (start, end) = (self.start as usize, (self.start + self.len) as usize);
        let (from, to) = (from.max(start), to.min(end));
        if from >= to {
            return 0;
        }
        if !self.owned
            && self.skip_taken
            && crate::Graphics::Regions::touches_taken(from, to - from)
        {
            let taken = crate::Graphics::Regions::taken_in(from, to);
            let mut copied = 0;
            let mut cursor = from;
            for (ts, te) in taken {
                if cursor < ts {
                    copied += self.copy_piece(start, cursor, ts);
                }
                cursor = cursor.max(te);
            }
            if cursor < to {
                copied += self.copy_piece(start, cursor, to);
            }
            return copied;
        }
        self.copy_piece(start, from, to)
    }

    pub(crate) fn take_exact(&self, ranges: &[(usize, usize)]) -> (usize, usize, usize) {
        if self.owned {
            return (0, 0, 0);
        }
        let ranges = self.cut(ranges);
        let (Some(&(from, _)), Some(&(_, to))) = (ranges.first(), ranges.last()) else {
            return (0, 0, 0);
        };
        let busy = self.busy(from, to);
        let free: Vec<(usize, usize)> = ranges
            .iter()
            .flat_map(|&(lo, hi)| outside(lo, hi, busy.clone()))
            .collect();
        let mut copied = 0;
        for &(lo, hi) in &free {
            let once = |a: usize, b: usize| {
                crate::Graphics::Regions::why(a, b, crate::Graphics::Regions::Why::Final);
                self.copy(a, b)
            };
            let plain = match crate::Graphics::Finals::refresh(
                &self.held,
                lo,
                hi,
                crate::Graphics::Finals::Path::BySize,
                once,
            ) {
                Some((plain, bytes)) => {
                    copied += bytes;
                    plain
                }
                None => vec![(lo, hi)],
            };
            for (a, b) in plain {
                crate::Graphics::Regions::why(a, b, crate::Graphics::Regions::Why::BySize);
                copied += self.copy(a, b);
            }
        }
        let asked: usize = ranges.iter().map(|r| r.1 - r.0).sum();
        let free_bytes: usize = free.iter().map(|r| r.1 - r.0).sum();
        (ranges.len(), copied, asked - free_bytes)
    }
}
