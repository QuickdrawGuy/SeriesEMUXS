use super::*;

impl Host {
pub(in crate::Graphics::Host) fn submit<'a>(
        &'a self,
        runs: &[&HostList],
        late: bool,
        own: bool,
        queue: usize,
        after: [u64; 2],
    ) -> Option<(std::sync::MutexGuard<'a, [u64; 2]>, Sent)> {
        let queue = if late {
            queue
        } else {
            crate::Graphics::Queues::GRAPHICS
        };


        let _zones = crate::Graphics::SubmitZones::submission();

        let _phase = crate::Graphics::VmCalls::enter(crate::Graphics::VmCalls::Phase::Begin);

        crate::Graphics::SubmitZones::to(crate::Graphics::SubmitZones::Place::Sweep);
        sweep_outside_lock();
        crate::Graphics::SubmitZones::to(crate::Graphics::SubmitZones::Place::Lock);
        let mut submitted = self.submitted.lock().unwrap_or_else(|e| e.into_inner());
        crate::Graphics::SubmitZones::to(crate::Graphics::SubmitZones::Place::Plan);
        let was_working = working(true);
        submitting(1, runs.len());

        if late {
            plan_card_order(runs);
        } else {
            PLANNED.with(|p| p.borrow_mut().clear());
        }
        crate::Graphics::SubmitZones::to(crate::Graphics::SubmitZones::Place::Blocked);
        if !late {
            self.settle(&mut submitted, WHY_SYNC);
        } else if let Some(why) = late_blocked(runs) {
            if why == WHY_READ {

                relay_wait(why, |line| {
                    blocked_by(&line.written, &line.by_copy, runs, false).is_none()
                });
            } else {
                self.settle(&mut submitted, why);
            }
        }
        crate::Graphics::SubmitZones::to(crate::Graphics::SubmitZones::Place::Begin);
        let behind = late && flying();

        crate::Graphics::Descriptor::make_waiting();

        crate::Graphics::SlotFree::send();
        let this_submission = STARTED.fetch_add(1, Ordering::AcqRel) + 1;

        if queue == crate::Graphics::Queues::GRAPHICS {
            self.order(
                crate::Graphics::Queues::GRAPHICS,
                after[crate::Graphics::Queues::COMPUTE],
                crate::Graphics::Queues::WHY_TITLE,
            );
        }
        let floor = self.title_ordered(queue, after);
        crate::Graphics::Queues::submitted(queue);

        let setup = runs.iter().any(|r| r.repeat().syncs);
        for r in runs {
            let repeat = r.repeat();
            if repeat.again {
                crate::Graphics::Queues::repeated(queue, repeat.syncs, repeat.worked);
            }
        }
        if setup && queue == crate::Graphics::Queues::GRAPHICS {
            self.order(
                crate::Graphics::Queues::GRAPHICS,
                submitted[crate::Graphics::Queues::COMPUTE],
                crate::Graphics::Queues::WHY_SETUP,
            );
        }

        self.object_send(this_submission);

        crate::Graphics::Shadow::preparing(this_submission);
        let started = std::time::Instant::now();
        let mut lists: Vec<Option<ID3D12CommandList>> = Vec::with_capacity(2 * runs.len());

        let mut firsts = Vec::with_capacity(runs.len());
        let mut batch = Batch::default();

        let mut settled = std::time::Duration::ZERO;
        crate::Graphics::SubmitZones::to(crate::Graphics::SubmitZones::Place::AskOnce);
        crate::Graphics::VmCalls::set(crate::Graphics::VmCalls::Phase::AskOnce);

        {
            let mut spans: std::collections::HashMap<usize, (usize, usize)> =
                std::collections::HashMap::new();
            for list in runs {
                for step in &list.deferred().copies {
                    if let Step::Refresh(shadow, address, len, _) = step
                        && !shadow.unwatched()
                    {
                        let span = spans
                            .entry(std::sync::Arc::as_ptr(shadow) as usize)
                            .or_insert((*address, *address + *len));
                        *span = (span.0.min(*address), span.1.max(*address + *len));
                    }
                }
            }

            PLANNED.with(|p| {
                for planned in p.borrow().values() {
                    let pieces: Vec<(&std::sync::Arc<crate::Graphics::Shadow::Shadow>, usize, usize)> =
                        match planned {
                            Planned::Copy(source, _, src, len, _) => {
                                vec![(source, *src, *src + *len)]
                            }
                            Planned::Refresh(pieces) => {
                                pieces.iter().map(|(w, a, b)| (w, *a, *b)).collect()
                            }
                            Planned::Fill(shadow, _, _, _, _, from, to) => {
                                vec![(shadow, *from, *to)]
                            }
                            Planned::Wait(..) => Vec::new(),
                        };
                    for (shadow, a, b) in pieces {
                        if shadow.unwatched() {
                            continue;
                        }
                        let span = spans
                            .entry(std::sync::Arc::as_ptr(shadow) as usize)
                            .or_insert((a, b));
                        *span = (span.0.min(a), span.1.max(b));
                    }
                }
            });
            let ranges: Vec<(usize, usize)> = spans.into_values().collect();
            crate::Graphics::Watch::ask_once(&ranges);

            if late && recheck_plan() && late_blocked(runs) == Some(WHY_READ) {
                let settling = std::time::Instant::now();
                {
                    let _phase = crate::Graphics::VmCalls::enter(crate::Graphics::VmCalls::Phase::RelayWait);
                    relay_wait(WHY_READ, |line| {
                        blocked_by(&line.written, &line.by_copy, runs, false).is_none()
                    });
                }
                let waited = settling.elapsed();
                CARD_ORDER[7].fetch_add(waited.as_micros() as u64, Ordering::Relaxed);
                settled += waited;
                crate::Graphics::Watch::ask_once(&ranges);
            }

            if behind && stale_under_flights(runs) {
                let settling = std::time::Instant::now();
                self.settle(&mut submitted, WHY_STALE);
                settled += settling.elapsed();
                crate::Graphics::Watch::ask_once(&ranges);
            }
        }
        crate::Graphics::VmCalls::set(crate::Graphics::VmCalls::Phase::Refresh);
        let mut noted = PreludeNotes::default();

        let mut ends: Vec<usize> = Vec::new();
        let mut groups_of: Vec<usize> = Vec::with_capacity(runs.len());
        for (i, list) in runs.iter().enumerate() {
            crate::Graphics::SubmitZones::to(crate::Graphics::SubmitZones::Place::Steps);

            let waits: Vec<(usize, usize)> = PLANNED.with(|p| {
                p.borrow()
                    .values()
                    .filter_map(|v| match v {
                        &Planned::Wait(l, a, b) if l == i => Some((a, b)),
                        _ => None,
                    })
                    .collect()
            });
            if !waits.is_empty() {
                let met = |line: &Line| waits.iter().any(|&(a, b)| touches(&line.written, a, b));
                if met(&line()) {
                    let waiting = std::time::Instant::now();
                    {
                        let _phase =
                            crate::Graphics::VmCalls::enter(crate::Graphics::VmCalls::Phase::RelayWait);
                        relay_wait(WHY_READ, |line| !met(line));
                    }
                    let waited = waiting.elapsed();
                    FILL_LATE[1].fetch_add(1, Ordering::Relaxed);
                    FILL_LATE[2].fetch_add(waited.as_micros() as u64, Ordering::Relaxed);
                    settled += waited;
                }
            }
            list.run_deferred(&mut batch);
            crate::Graphics::SubmitZones::to(crate::Graphics::SubmitZones::Place::Preludes);
            firsts.push(lists.len());
            let repeat = list.repeat();
            if repeat.again
                && repeat.syncs
                && let Some(sync) = self.sync_list(this_submission)
            {
                lists.push(Some(sync));
            }
            if let Some(prelude) = list.prelude(&mut noted) {
                lists.push(Some(prelude));
            }
            crate::Graphics::CardZones::layers_before(i, queue);

            if list.released() {
                crate::Graphics::Allocators::skipped();
            } else {

                list.layouts_submitted();
                lists.push(list.list.cast().ok());

                crate::Graphics::Hudless::submitted(list.take_hudless());
            }

            groups_of.push(ends.len());
            if late && list.ends_at_write() {
                ends.push(lists.len());
            }
        }

        if !own {
            if let Some(behind) =
                crate::Graphics::CopyBack::behind(self, runs, this_submission, &mut noted.moves)
            {
                lists.push(Some(behind));
            }
        }
        crate::Graphics::SubmitZones::to(crate::Graphics::SubmitZones::Place::Flush);
        batch.flush();
        crate::Graphics::SubmitZones::to(crate::Graphics::SubmitZones::Place::Snapshots);
        crate::Graphics::Watch::ask_once_end();
        crate::Graphics::VmCalls::set(crate::Graphics::VmCalls::Phase::Snapshot);

        {
            crate::Graphics::Shadow::take_snapshots();
        }
        crate::Graphics::VmCalls::set(crate::Graphics::VmCalls::Phase::CardBefore);

        let flown = late;
        if flown && self.card_results_low() {
            let settling = std::time::Instant::now();

            {
                let _zone = crate::Profiling::zone!("settle: compare ring room");
                let _phase = crate::Graphics::VmCalls::enter(crate::Graphics::VmCalls::Phase::RelayWait);
                relay_wait(WHY_MOST, |line| {
                    !COMPARE_RING_LOW.load(Ordering::Acquire)
                        || (line.line.is_empty() && !line.settling)
                });
            }
            settled += settling.elapsed();
        }

        crate::Graphics::SubmitZones::to(crate::Graphics::SubmitZones::Place::TextureSend);
        self.texture_send(this_submission);

        for l in runs.iter() {
            let used = l.take_open_uses();
            for object in used.iter().filter(|o| o.in_class()) {
                crate::Graphics::BufferObjects::lock_event(object);
                if matches!(
                    crate::Graphics::Shadow::object_written(object),
                    crate::Graphics::BufferObjects::Closed::Sent
                ) {
                    crate::Graphics::BufferObjects::sent_at_submission(object.len as u64);
                }
            }
        }

        crate::Graphics::SubmitZones::to(crate::Graphics::SubmitZones::Place::SmallSend);
        self.batch_copy_sends(this_submission);
        {
            let _p = crate::Graphics::SubmitZones::part(9);
            self.signal_copies();
            crate::Graphics::Sparse::send(self);
        }
        crate::Graphics::SubmitZones::to(crate::Graphics::SubmitZones::Place::CardBefore);
        let card = self.card_before(runs, flown);
        if let Some(check) = card.as_ref().and_then(|c| c.check.clone()) {
            lists.push(Some(check));
        }
        self.sends_signal(&mut submitted, late);
        let prepared = std::time::Instant::now();

        let touch =
            late.then(|| Box::new(Touch::of(runs, card.as_ref(), &noted, submitted[queue])));
        if let Some(t) = &touch {
            if queue == crate::Graphics::Queues::GRAPHICS {
                self.graphics_lists(t, floor);
            } else {
                self.compute_lists(t, after[crate::Graphics::Queues::GRAPHICS], floor, setup);
            }
        }
        if late {
            crate::Graphics::SubmitZones::to(crate::Graphics::SubmitZones::Place::Execute);
            let signalled = crate::Graphics::SubmitZones::host(|| {
                let _order = (queue == crate::Graphics::Queues::COMPUTE).then(|| {
                    let order = QUEUE_ORDER.lock().unwrap_or_else(|e| e.into_inner());
                    self.behind_fetch();
                    order
                });

                ends.retain(|&end| end < lists.len());

                self.behind_copies(queue);
                self.send_groups(&mut submitted, queue, &lists, &ends)
            });
            self.card_sent(queue);
            crate::Graphics::SubmitZones::to(crate::Graphics::SubmitZones::Place::After);
            let (marks, fence) = match signalled {
                Ok(sent) => sent,
                Err(e) => fail(format_args!(
                    "a submission sent ahead could not be followed by a signal ({e})"
                )),
            };
            let back = declared_writes(runs);
            let closed = closed_ranges(runs);
            let backs: Vec<(usize, usize)> = runs
                .iter()
                .flat_map(|l| {
                    l.deferred()
                        .backs
                        .iter()
                        .filter(|&&(_, _, [row, rows, _])| row > 0 && rows > 0)
                        .map(|&(_, at, [row, rows, pitch])| {
                            let span = rows
                                .saturating_sub(1)
                                .saturating_mul(pitch)
                                .saturating_add(row);
                            (at, at.saturating_add(span))
                        })
                        .collect::<Vec<_>>()
                })
                .collect();

            let writes = runs
                .iter()
                .zip(&groups_of)
                .flat_map(|(l, &group)| {
                    let mark = marks.get(group).copied().unwrap_or(fence);
                    l.deferred()
                        .writes
                        .iter()
                        .map(|&(at, what, bytes)| (at, what, bytes, mark))
                        .collect::<Vec<_>>()
                })
                .collect();
            SUBMISSION_US[0].fetch_add(
                (prepared - started).saturating_sub(settled).as_micros() as u64,
                Ordering::Relaxed,
            );
            submitting(0, 0);
            let sent = Sent {
                number: this_submission,
                queue,
                fence,
                card,
                back,
                closed,
                backs,
                writes,
                touch,
                layers: crate::Graphics::CardZones::layers_sent(runs.len(), queue),
                sent_at: crate::Graphics::CardZones::sent_at(),
            };
            working(was_working);
            return Some((submitted, sent));
        }

        let groups = [&lists[..]];
        crate::Graphics::SubmitZones::to(crate::Graphics::SubmitZones::Place::Sync);
        submitting(2, runs.len());
        crate::Graphics::VmCalls::set(crate::Graphics::VmCalls::Phase::Card);

        self.behind_copies(crate::Graphics::Queues::GRAPHICS);
        for (i, group) in groups.iter().enumerate() {
            let _zone = crate::Profiling::zone!("synchronous submission: run and wait");
            let started = std::time::Instant::now();
            // SAFETY: closed lists; the fence and event are ours.
            unsafe {
                let waited = self
                    .send_lists(&mut submitted, crate::Graphics::Queues::GRAPHICS, group)
                    .and_then(|value| {
                        self.card_sent(crate::Graphics::Queues::GRAPHICS);
                        self.fences[crate::Graphics::Queues::GRAPHICS]
                            .SetEventOnCompletion(value, self.event)
                    });
                match waited {
                    Ok(()) => {
                        working(false);

                        {
                            let _waiting = crate::Graphics::SubmitZones::within(
                                crate::Graphics::SubmitZones::Kind::Landings,
                            );
                            WaitForSingleObject(self.event, INFINITE);
                        }
                        stood(started);
                        working(true);
                    }

                    Err(e) => fail(format_args!(
                        "a synchronous submission could not be sent and waited for ({e})"
                    )),
                }
            }


            let _ = (i, started);
        }
        let _ = &firsts;
        crate::Graphics::CardZones::layers_unread();
        FINISHED.store(this_submission, Ordering::Release);
        let gpu = prepared.elapsed();
        SUBMISSION_US[0].fetch_add((prepared - started).as_micros() as u64, Ordering::Relaxed);
        SUBMISSION_US[1].fetch_add(gpu.as_micros() as u64, Ordering::Relaxed);

        if gpu > std::time::Duration::from_millis(250) {
            let pipelines: std::collections::BTreeSet<String> = runs
                .iter()
                .flat_map(|l| {
                    l.pipelines
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .iter()
                        .map(|s| s.to_string())
                        .collect::<Vec<_>>()
                })
                .collect();
            tracing::warn!(
                ms = gpu.as_millis(),
                lists = runs.len(),
                ?pipelines,
                "host submission: slow, over 250 ms"
            );
        }
        // SAFETY: a plain query.
        if unsafe { self.device.GetDeviceRemovedReason() }.is_err() {
            for (n, run) in runs.iter().enumerate() {
                let pipelines = run
                    .pipelines
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone();
                tracing::error!(
                    "the submission at the removal, list {n} of {}: pipelines {pipelines:?}",
                    runs.len()
                );
            }
            fail(format_args!(
                "host GPU device removed after a submission of {} lists{}{}",
                runs.len(),
                self.removal_data(runs),
                last_notes(runs)
            ));
        }
        submitting(3, runs.len());
        crate::Graphics::VmCalls::set(crate::Graphics::VmCalls::Phase::Back);

        let copying = std::time::Instant::now();

        if let Some(card) = &card {
            self.card_back(card, &mut submitted, &mut std::collections::HashSet::new());
        }
        let back = declared_writes(runs);
        hand_back(&back);
        if let Some(card) = card {
            self.card_done(card);
        }

        COPY_BACK[0].fetch_add(copying.elapsed().as_micros() as u64, Ordering::Relaxed);
        for list in runs {
            read_backs(list);
            for &(at, what, bytes) in &list.deferred().writes {
                what.write(at as *mut u8, bytes);
            }
        }
        self.log_messages();
        submitting(0, 0);

        if crate::Graphics::Host::late() {
            crate::Graphics::Shadow::relay_fetched(
                *QUEUE_ORDER.lock().unwrap_or_else(|e| e.into_inner()),
            );
        }

        drop(submitted);
        bury(this_submission);
        working(was_working);
        None
    }

    
}
