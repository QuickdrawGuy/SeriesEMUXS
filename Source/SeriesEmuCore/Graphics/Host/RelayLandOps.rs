use super::*;

impl Host {
    pub(in crate::Graphics::Host) fn relay_land(
        &self,
        items: Vec<Late>,
        fetch: &mut Option<RelayFetch>,
    ) {
        let _zone = crate::Profiling::zone!("relay: land flights");
        let landing = std::time::Instant::now();
        let _phase = crate::Graphics::VmCalls::enter(crate::Graphics::VmCalls::Phase::RelayLand);
        {
            let flights: Vec<&Flight> = items
                .iter()
                .filter_map(|l| match l {
                    Late::Run(flight) => Some(flight),
                    _ => None,
                })
                .collect();
            if !flights.is_empty() {
                // SAFETY: plain device status query.
                if unsafe { self.device.GetDeviceRemovedReason() }.is_err() {
                    say_flights(&flights, "landing at the removal", 3, true);
                    let runs: Vec<&HostList> = flights
                        .iter()
                        .flat_map(|f| f.order.iter().map(|&i| f.lists[i].host()))
                        .collect();
                    fail(format_args!(
                        "host GPU device removed after {} submissions sent ahead of {} lists{}{}",
                        flights.len(),
                        runs.len(),
                        self.removal_data(&runs),
                        last_notes(&runs)
                    ));
                }
                let plans: Vec<&CardPlan> =
                    flights.iter().filter_map(|f| f.card.as_ref()).collect();
                self.relay_card_back(&plans, fetch);
                let mut back: Vec<Declared> = Vec::new();
                for flight in &flights {
                    for (shadow, ranges) in &flight.back {
                        match back
                            .iter_mut()
                            .find(|(s, _)| std::sync::Arc::ptr_eq(s, shadow))
                        {
                            Some((_, all)) => {
                                for range in ranges {
                                    if !all.contains(range) {
                                        all.push(*range);
                                    }
                                }
                            }
                            None => back.push((std::sync::Arc::clone(shadow), ranges.clone())),
                        }
                    }
                }
                relay_hand_back(&back);

                for flight in &flights {
                    release(flight);
                }
                COPY_BACK[0].fetch_add(landing.elapsed().as_micros() as u64, Ordering::Relaxed);
                RELAY_STATS[0].fetch_add(1, Ordering::Relaxed);
                RELAY_STATS[1].fetch_add(flights.len() as u64, Ordering::Relaxed);
            }
        }

        let mut last = 0;
        let mut landed = Vec::new();
        for item in items {
            match item {
                Late::Run(mut flight) => {
                    last = flight.number;
                    for (run, &i) in flight.order.iter().enumerate() {
                        crate::Graphics::CardZones::layers_landed(
                            &mut flight.layers,
                            run,
                            flight.sent_at,
                        );
                        read_backs(flight.lists[i].host());
                        crate::Graphics::CardZones::landed(
                            flight.queue,
                            flight.lists[i].host(),
                            flight.sent_at,
                        );
                    }
                    crate::Graphics::CardZones::layers_landed(
                        &mut flight.layers,
                        usize::MAX,
                        flight.sent_at,
                    );
                    if let Some(card) = flight.card {
                        self.card_done(card);
                    }
                    landed.push((flight.lists, flight.order));
                }
                Late::Write(at, what, bytes, _) => what.write(at as *mut u8, bytes),
                Late::Signal(fence, value) => {
                    crate::Graphics::Fence::set(fence as crate::Graphics::ComObjects::This, value)
                }
            }
        }
        if last > 0 {
            FINISHED.store(last, Ordering::Release);
            presents_landed(last);
        }
        self.log_messages();
        {
            let mut line = line();
            let Line {
                line: items,
                written,
                by_copy,
                lists,
                settling,
                poke,
                landed: kept,
                in_hand,
                ..
            } = &mut *line;
            if !landed.is_empty() {
                let at = std::time::Instant::now();
                kept.extend(landed.into_iter().map(|(lists, order)| (at, lists, order)));
                let waiting: usize = kept.iter().map(|(_, lists, _)| lists.len()).sum();
                LAND_STATS[0].fetch_max(waiting as u64, Ordering::Relaxed);
            }
            in_hand.clear();

            written.clear();
            by_copy.clear();
            *lists = 0;
            for item in items.iter() {
                if let Late::Run(flight) = item {
                    *lists += flight.order.len().max(1);
                    for (shadow, r) in &flight.back {
                        let owner = std::sync::Arc::as_ptr(shadow) as usize;
                        for &(a, b) in r {
                            if a < b {
                                written.push((a, b));
                                by_copy.push((owner, a, b));
                            }
                        }
                    }
                    for &(a, b) in &flight.backs {
                        if a < b {
                            written.push((a, b));
                            by_copy.push((0, a, b));
                        }
                    }
                    for (owner, a, b) in closed_in_line(&flight.closed) {
                        if a < b {
                            written.push((a, b));
                            by_copy.push((owner, a, b));
                        }
                    }
                }
            }
            join_ranges(written, std::iter::empty());
            join_copy_ranges(by_copy, std::iter::empty());
            in_air_changed(written, by_copy);
            *settling = false;
            *poke = true;
        }
        LINE_MOVED.notify_all();
        LINE_LANDED.notify_all();

        if last > 0 {
            bury(last);
        }
        RELAY_STATS[4].fetch_add(landing.elapsed().as_micros() as u64, Ordering::Relaxed);
    }

    pub(in crate::Graphics::Host) fn card_back(
        &self,
        plan: &CardPlan,
        submitted: &mut [u64; 2],
        seen: &mut std::collections::HashSet<(usize, usize, usize)>,
    ) {
        let _zone = crate::Profiling::zone!("card copies back");
        if plan.ranges.is_empty() {
            return;
        }
        let mut work = CARD_WORK.lock().unwrap_or_else(|e| e.into_inner());
        let Some(work) = work.as_mut() else {
            return;
        };
        // SAFETY: compare results mapping written by completed GPU pass.
        let differs = unsafe {
            std::slice::from_raw_parts(work.differs.1 as *const u32, (work.differs.2 >> 2) as usize)
        };

        let mut pieces: Vec<(usize, usize, usize, u64)> = Vec::new();
        let mut total = 0u64;
        let mut checked_pieces = 0u64;
        for (i, r) in plan.ranges.iter().enumerate() {
            let shadow_ptr = std::sync::Arc::as_ptr(&r.shadow) as usize;
            for p in 0..r.span.pieces {
                if r.compared && differs[(r.at + p) as usize] == 0 {
                    continue;
                }
                let (lo, hi) = r.shadow.card_piece(&r.span, p);
                if lo < hi && seen.insert((shadow_ptr, lo, hi)) {
                    pieces.push((i, lo, hi, total));
                    total += (hi - lo) as u64;
                }
            }
            checked_pieces += u64::from(r.span.pieces);
        }
        if checked_pieces != 0 {
            crate::Graphics::Shadow::CARD_STATS[2].fetch_add(checked_pieces, Ordering::Relaxed);
        }

        let mut total_written = 0u64;
        if !pieces.is_empty() {
            if work.fetched.as_ref().is_none_or(|f| f.2 < total) {
                let size = total.next_multiple_of(16 << 20);
                work.fetched = self
                    .shared_buffer(Pool::ReadBack, size)
                    .map(|(buffer, data)| (buffer, data as usize, size));
            }
            let Some((fetched, data, _)) = &work.fetched else {
                fail(format_args!(
                    "no memory to fetch what shaders wrote to the card's memory ({total} bytes)"
                ));
            };
            let waiting = std::time::Instant::now();
            let (allocator, list) = &work.fetch;
            // SAFETY: fetch list's last run completed; live buffers and valid ranges.
            let ran = unsafe {
                (|| -> windows::core::Result<()> {
                    allocator.Reset()?;
                    list.Reset(allocator, None)?;
                    for &(i, lo, hi, at) in &pieces {
                        list.CopyBufferRegion(
                            fetched,
                            at,
                            &plan.ranges[i].shadow.buffer,
                            lo as u64,
                            (hi - lo) as u64,
                        );
                    }
                    list.Close()?;
                    self.queues[crate::Graphics::Queues::GRAPHICS]
                        .ExecuteCommandLists(&[Some(list.cast()?)]);
                    self.card_sent(crate::Graphics::Queues::GRAPHICS);
                    let value = self.signal(submitted, crate::Graphics::Queues::GRAPHICS)?;
                    self.fences[crate::Graphics::Queues::GRAPHICS]
                        .SetEventOnCompletion(value, self.event)?;
                    let was_working = working(false);
                    wait_card(self.event, "a submission waited for at once");
                    stood(waiting);
                    working(was_working);
                    Ok(())
                })()
            };
            if let Err(e) = ran {
                fail(format_args!(
                    "what shaders wrote to the card's memory could not be fetched ({e})"
                ));
            }
            {
                use crate::Graphics::Shadow::CARD_STATS;
                CARD_STATS[3].fetch_add(pieces.len() as u64, Ordering::Relaxed);
                CARD_STATS[4].fetch_add(total, Ordering::Relaxed);
                CARD_STATS[5].fetch_add(1, Ordering::Relaxed);
                CARD_STATS[6].fetch_add(waiting.elapsed().as_micros() as u64, Ordering::Relaxed);
            }

            for chunk in pieces.chunk_by(|a, b| a.0 == b.0) {
                plan.ranges[chunk[0].0]
                    .shadow
                    .opening(chunk.iter().map(|&(_, lo, hi, _)| (lo, hi - lo)));
            }
            let mut title = Vec::new();
            for &(i, lo, hi, at) in &pieces {
                // SAFETY: mapped readback slice `[at, at + (hi - lo))`.
                let gpu = unsafe {
                    std::slice::from_raw_parts((*data + at as usize) as *const u8, hi - lo)
                };
                total_written += plan.ranges[i].shadow.card_merge(lo, gpu, &mut title) as u64;
            }
        }
        if total_written != 0 {
            COPY_BACK[1].fetch_add(total_written, Ordering::Relaxed);
        }
    }

    #[inline]
    pub(crate) fn execute(&self, runs: &[&HostList]) {
        let _ = self.submit(runs, false, false, crate::Graphics::Queues::GRAPHICS, [0; 2]);
    }

    pub(in crate::Graphics::Host) fn order(&self, queue: usize, value: u64, why: usize) -> bool {
        let mut waited = self.waited.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: plain fence query.
        if value <= waited[queue]
            || unsafe {
                self.fences[crate::Graphics::Queues::other(queue)].GetCompletedValue()
            } >= value
        {
            return false;
        }
        // SAFETY: our queue waiting on the other queue's fence.
        if let Err(e) = unsafe {
            self.queues[queue].Wait(&self.fences[crate::Graphics::Queues::other(queue)], value)
        } {
            fail(format_args!(
                "a host queue could not be told to wait for the other ({e})"
            ));
        }
        waited[queue] = value;
        crate::Graphics::Queues::waited(queue, why);
        crate::Graphics::CardZones::behind(queue, crate::Graphics::CardZones::WAIT_OTHER);

        if let Some(clock) = self.card_clock() {
            let mut state = clock.state.lock().unwrap_or_else(|e| e.into_inner());
            let before = state.sent[queue];
            state.waits[queue].push_back((before, value));
            drop(state);
            clock.waits[queue].notify_one();
        }
        true
    }

    pub(crate) fn queue_clock(&self, queue: usize) -> Option<(u64, u64)> {
        let (mut card, mut ours) = (0, 0);
        // SAFETY: plain queries on our command queue.
        unsafe {
            self.queues[queue]
                .GetClockCalibration(&mut card, &mut ours)
                .ok()?;
            Some((card, self.queues[queue].GetTimestampFrequency().ok()?))
        }
    }

    #[inline]
    pub(in crate::Graphics::Host) fn signal(
        &self,
        submitted: &mut [u64; 2],
        queue: usize,
    ) -> windows::core::Result<u64> {
        submitted[queue] += 1;
        let value = submitted[queue];
        // SAFETY: our command queue and its fence.
        unsafe { self.queues[queue].Signal(&self.fences[queue], value) }?;
        self.signalled[queue].store(value, Ordering::Release);
        Ok(value)
    }

    #[inline]
    pub(in crate::Graphics::Host) fn send_lists(
        &self,
        submitted: &mut [u64; 2],
        queue: usize,
        lists: &[Option<ID3D12CommandList>],
    ) -> windows::core::Result<u64> {
        if !lists.is_empty() {
            crate::Graphics::CardZones::sending(self, queue);
            // SAFETY: closed lists submitted to our queue.
            unsafe { self.queues[queue].ExecuteCommandLists(lists) };
        }
        crate::Graphics::Queues::sent(queue, false);
        self.signal(submitted, queue)
    }

    pub(in crate::Graphics::Host) fn send_groups(
        &self,
        submitted: &mut [u64; 2],
        queue: usize,
        lists: &[Option<ID3D12CommandList>],
        ends: &[usize],
    ) -> windows::core::Result<(Vec<u64>, u64)> {
        let mut marks = Vec::with_capacity(ends.len());
        let mut start = 0;
        for &end in ends {
            crate::Graphics::CardZones::sending(self, queue);
            // SAFETY: closed lists submitted to our queue.
            unsafe { self.queues[queue].ExecuteCommandLists(&lists[start..end]) };
            marks.push(self.signal(submitted, queue)?);
            crate::Graphics::Queues::marked(queue);
            start = end;
        }
        let last = self.send_lists(submitted, queue, &lists[start..])?;
        Ok((marks, last))
    }

    pub(in crate::Graphics::Host) fn flights<R>(
        &self,
        of: usize,
        floor: u64,
        f: impl FnOnce(&[(u64, Option<&Touch>)], u64) -> R,
    ) -> Option<R> {
        let latest = self.signalled[of].load(Ordering::Acquire);
        if latest <= floor {
            return None;
        }
        // SAFETY: plain fence query.
        let done = unsafe { self.fences[of].GetCompletedValue() };
        let floor = floor.max(done);
        if latest <= floor {
            return None;
        }
        let waited = self.waited.lock().unwrap_or_else(|e| e.into_inner())
            [crate::Graphics::Queues::other(of)];
        let line = line();
        let flights: Vec<(u64, Option<&Touch>)> = line
            .line
            .iter()
            .filter_map(|item| match item {
                Late::Run(flight) if flight.queue == of && flight.fence > floor => {
                    Some((flight.fence, flight.touch.as_deref()))
                }
                _ => None,
            })
            .collect();
        if flights.is_empty() {
            return None;
        }
        Some(f(&flights, waited))
    }

    pub(in crate::Graphics::Host) fn graphics_send(
        &self,
        kind: usize,
        touches: impl Fn(&Touch) -> bool,
    ) {
        self.sends_made.store(true, Ordering::Relaxed);
        let decided = self.flights(crate::Graphics::Queues::COMPUTE, 0, |flights, waited| {
            let mut latest = 0u64;
            let mut any = false;
            let mut named = false;
            for &(fence, t) in flights {
                if fence <= waited {
                    continue;
                }
                any = true;
                latest = fence;
                if !named && t.is_none_or(&touches) {
                    named = true;
                }
            }
            any.then_some((latest, named))
        });
        if let Some(Some((latest, named))) = decided {
            let why = if named {
                crate::Graphics::Queues::WHY_SEND
            } else {
                crate::Graphics::Queues::WHY_UNTOLD
            };
            if self.order(crate::Graphics::Queues::GRAPHICS, latest, why) && !named {
                crate::Graphics::Queues::untold_send(kind);
            }
        }
    }

    #[inline]
    pub(in crate::Graphics::Host) fn sends_signal(&self, submitted: &mut [u64; 2], late: bool) {
        if !late
            || !self.sends_made.load(Ordering::Relaxed)
            || !self.sends_made.swap(false, Ordering::Relaxed)
        {
            return;
        }
        match self.signal(submitted, crate::Graphics::Queues::GRAPHICS) {
            Ok(value) => self.sends_at.store(value, Ordering::Release),
            Err(e) => fail(format_args!(
                "the sends to the graphics queue could not be followed by a signal ({e})"
            )),
        }
    }

    #[inline]
    pub(crate) fn tiles_send(&self, unmaps: bool, send: impl FnOnce(&ID3D12CommandQueue)) {
        if unmaps {
            self.graphics_send(crate::Graphics::Queues::SEND_TILES, |_| false);
        } else {
            self.sends_made.store(true, Ordering::Relaxed);
        }
        /*GPU-wait for in-flight copy_queue writes before mutating tile mappings on the graphics queue (fixes D3D12 ERROR ID=1047).*/
        self.behind_copies(crate::Graphics::Queues::GRAPHICS);
        crate::Graphics::SubmitZones::host(|| {
            send(&self.queues[crate::Graphics::Queues::GRAPHICS])
        });
    }

    pub(crate) fn geometry_tiles_sent(&self) {
        let value = self.tiles_sent.load(Ordering::Relaxed) + 1;
        // SAFETY: our graphics queue and tiles fence.
        if let Err(e) = unsafe {
            self.queues[crate::Graphics::Queues::GRAPHICS].Signal(&self.tiles_fence, value)
        } {
            fail(format_args!(
                "the tile mappings' fence could not be signalled on the graphics queue ({e})"
            ));
        }
        self.tiles_sent.store(value, Ordering::Relaxed);
    }

    #[inline]
    pub(in crate::Graphics::Host) fn copies_behind_tiles(&self) {
        let value = self.tiles_sent.load(Ordering::Relaxed);
        if value <= self.tiles_waited.load(Ordering::Relaxed) {
            return;
        }
        self.tiles_waited.store(value, Ordering::Relaxed);
        // SAFETY: plain fence query.
        if unsafe { self.tiles_fence.GetCompletedValue() } >= value {
            return;
        }
        // SAFETY: our copy queue waiting on already-signalled tiles fence.
        if let Err(e) = unsafe { self.copy_queue.Wait(&self.tiles_fence, value) } {
            fail(format_args!(
                "the copy queue could not be told to wait for the tile mappings ({e})"
            ));
        }
        crate::Graphics::Pieces::copies_waited();
    }

    /*GPU-wait copy_queue behind the latest signalled GRAPHICS and COMPUTE fences before overwriting tiled pieces buffers (eliminates D3D12 ERROR ID=1047).*/
    #[inline]
    pub(in crate::Graphics::Host) fn copies_behind_graphics(&self)
    {
        for queue in [crate::Graphics::Queues::GRAPHICS, crate::Graphics::Queues::COMPUTE]
        {
            let value = self.signalled[queue].load(Ordering::Acquire);
            if value == 0
            {
                continue;
            }
            // SAFETY: plain fence query.
            if unsafe { self.fences[queue].GetCompletedValue() } >= value
            {
                continue;
            }
            // SAFETY: our copy queue waiting on an already-signalled graphics/compute fence.
            if let Err(e) = unsafe { self.copy_queue.Wait(&self.fences[queue], value) }
            {
                fail(format_args!(
                    "the copy queue could not be told to wait for queue {queue} ({e})"
                ));
            }
        }
    }

    #[inline]
    pub(in crate::Graphics::Host) fn title_ordered(&self, queue: usize, after: [u64; 2]) -> u64 {
        let other = after[crate::Graphics::Queues::other(queue)];
        self.ordered[queue]
            .fetch_max(other, Ordering::AcqRel)
            .max(other)
    }

    pub(in crate::Graphics::Host) fn graphics_lists(&self, g: &Touch, floor: u64) {
        use crate::Graphics::Queues::{COMPUTE, GRAPHICS};
        let Some((shared, untold)) = self.flights(COMPUTE, floor, |flights, waited| {
            across(GRAPHICS, g, flights, waited, floor)
        }) else {
            return;
        };
        self.order(GRAPHICS, shared, crate::Graphics::Queues::WHY_SHARED);
        if let Some((latest, found)) = untold {
            let waited = self.order(GRAPHICS, latest, crate::Graphics::Queues::WHY_UNTOLD);
            crate::Graphics::Queues::untold_textures(GRAPHICS, found, waited);
        }
    }

    pub(in crate::Graphics::Host) fn compute_lists(
        &self,
        c: &Touch,
        title: u64,
        floor: u64,
        setup: bool,
    ) {
        use crate::Graphics::Queues::{COMPUTE, GRAPHICS};
        let mut need = (title, crate::Graphics::Queues::WHY_TITLE);
        let mut raise = |value: u64, why: usize| {
            if value > need.0 {
                need = (value, why);
            }
        };
        if setup {
            raise(
                self.signalled[GRAPHICS].load(Ordering::Acquire),
                crate::Graphics::Queues::WHY_SETUP,
            );
        }
        raise(
            self.sends_at.load(Ordering::Acquire),
            crate::Graphics::Queues::WHY_SEND,
        );
        let mut found = [0; 2];
        if let Some((shared, untold)) = self.flights(GRAPHICS, floor, |flights, waited| {
            across(COMPUTE, c, flights, waited, floor)
        }) {
            raise(shared, crate::Graphics::Queues::WHY_SHARED);
            if let Some((latest, textures)) = untold {
                raise(latest, crate::Graphics::Queues::WHY_UNTOLD);
                found = textures;
            }
        }
        let (value, why) = need;
        let waited = self.order(COMPUTE, value, why) && why == crate::Graphics::Queues::WHY_UNTOLD;
        if found != [0; 2] {
            crate::Graphics::Queues::untold_textures(COMPUTE, found, waited);
        }
    }
}
