use super::*;

impl Host {
    pub(in crate::Graphics::Host) fn card_before(
        &self,
        runs: &[&HostList],
        flown: bool,
    ) -> Option<CardPlan> {
        let _zone = crate::Profiling::zone!("card_before: copies in the card's memory up");
        use std::sync::Arc;

        let mut declared: Vec<(Arc<crate::Graphics::Shadow::Shadow>, Vec<(usize, usize)>)> =
            Vec::new();
        let mut add_declared = |shadow: &Arc<crate::Graphics::Shadow::Shadow>, range: (usize, usize)| {
            match declared.iter_mut().find(|(s, _)| Arc::ptr_eq(s, shadow)) {
                Some((_, ranges)) => {
                    if !ranges.contains(&range) {
                        ranges.push(range);
                    }
                }
                None => declared.push((Arc::clone(shadow), vec![range])),
            }
        };

        for list in runs {
            for step in &list.deferred().copies {
                if let Step::GpuWrite(shadow, address, len) = step
                    && shadow.carded()
                {
                    add_declared(shadow, (*address, *address + *len));
                }
            }
            for (shadow, address, len) in list
                .card_declared
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
            {
                if shadow.carded() {
                    add_declared(shadow, (*address, *address + *len));
                }
            }
        }

        let air = self
            .flights(crate::Graphics::Queues::COMPUTE, 0, |flights, waited| {
                let mut latest = 0u64;
                let mut any = false;
                let mut named: Option<FastSet<usize>> = Some(FastSet::default());
                for &(fence, t) in flights {
                    if fence <= waited {
                        continue;
                    }
                    any = true;
                    latest = fence;
                    match (t, named.as_mut()) {
                        (Some(t), Some(n)) => n.extend(
                            t.held
                                .iter()
                                .chain(t.reads.keys())
                                .chain(t.writes.keys())
                                .chain(t.steps.keys())
                                .chain(t.card.iter())
                                .copied(),
                        ),
                        _ => named = None,
                    }
                }
                any.then_some((latest, named))
            })
            .flatten();

        let mut order = late().then(|| QUEUE_ORDER.lock().unwrap_or_else(|e| e.into_inner()));
        let sent_as = match order.as_mut() {
            Some(order) => {
                **order += 1;
                **order
            }
            None => 0,
        };
        let mut dirty = crate::Graphics::Shadow::card_dirty(sent_as);

        let copies = CARD_COPIES.with(|c| std::mem::take(&mut *c.borrow_mut()));
        if declared.is_empty() && dirty.is_empty() && copies.is_empty() {
            return None;
        }
        let mut work = CARD_WORK.lock().unwrap_or_else(|e| e.into_inner());
        let work = work.as_mut()?;

        let mut whole: Vec<Arc<crate::Graphics::Shadow::Shadow>> = Vec::new();
        for (shadow, _) in &declared {
            if shadow.card_make_before(|size| {
                let before =
                    self.uav_buffer(Pool::Copies, crate::Graphics::Shadow::card_hash_bytes(size))?;
                name(&before, || {
                    "title buffer on the card, hashes of its pieces".into()
                });
                Some(before)
            }) {
                whole.push(Arc::clone(shadow));
                if !dirty.iter().any(|(s, _)| Arc::ptr_eq(s, shadow)) {
                    dirty.push((Arc::clone(shadow), Vec::new()));
                }
            }
        }

        if !dirty.is_empty() || !copies.is_empty() {
            self.sends_made.store(true, Ordering::Relaxed);
        }
        if let Some((latest, named)) = &air
            && (!dirty.is_empty() || !copies.is_empty())
        {
            let key = |s: &Arc<crate::Graphics::Shadow::Shadow>| Arc::as_ptr(s) as usize;
            let touches = named.as_ref().is_none_or(|n| {
                dirty.iter().map(|(s, _)| key(s)).any(|k| n.contains(&k))
                    || copies
                        .iter()
                        .any(|c| n.contains(&key(&c.src)) || n.contains(&key(&c.dst)))
            });
            let why = if touches {
                crate::Graphics::Queues::WHY_SEND
            } else {
                crate::Graphics::Queues::WHY_UNTOLD
            };
            if self.order(crate::Graphics::Queues::GRAPHICS, *latest, why) && !touches {
                crate::Graphics::Queues::untold_send(crate::Graphics::Queues::SEND_COPIES);
            }
        }

        if !copies.is_empty() {
            self.behind_copies(crate::Graphics::Queues::GRAPHICS);
        }
        let mut used: Vec<(bool, Prelude)> = Vec::with_capacity(3);
        if !dirty.is_empty() {
            let Some(sync) = work.sync.pop().or_else(|| self.own_pair()) else {
                fail(format_args!(
                    "no host list to bring host copies in the card's memory up to date"
                ));
            };
            let (allocator, list) = &sync;
            // SAFETY: previous run of `sync` completed before being returned to `work.sync`.
            let recorded = unsafe {
                (|| -> windows::core::Result<()> {
                    crate::Graphics::SubmitZones::host(|| -> windows::core::Result<()> {
                        allocator.Reset()?;
                        list.Reset(allocator, None)
                    })?;
                    crate::Graphics::CardZones::layer(
                        list,
                        true,
                        "layer: card copies brought up to date",
                    );

                    let mut copied_bytes = 0u64;
                    let mut copied_ranges = 0u64;
                    let mut barriers = Vec::with_capacity(dirty.len());
                    for (shadow, ranges) in &dirty {
                        let Some((staging, before, _)) = shadow.card_sides() else {
                            continue;
                        };
                        for &(a, b) in ranges {
                            let len = (b - a) as u64;
                            list.CopyBufferRegion(&shadow.buffer, a as u64, staging, a as u64, len);
                            copied_bytes += len;
                        }
                        copied_ranges += ranges.len() as u64;
                        if before.is_some() && !ranges.is_empty() {
                            barriers.push(transition(
                                &shadow.buffer,
                                D3D12_RESOURCE_STATE_COPY_DEST,
                                D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
                            ));
                        }
                    }
                    if copied_bytes != 0 {
                        crate::Graphics::Shadow::CARD_STATS[0]
                            .fetch_add(copied_bytes, Ordering::Relaxed);
                    }
                    if copied_ranges != 0 {
                        crate::Graphics::Shadow::CARD_STATS[1]
                            .fetch_add(copied_ranges, Ordering::Relaxed);
                    }
                    if !barriers.is_empty() {
                        list.ResourceBarrier(&barriers);
                    }

                    let mut bound_compute = false;
                    let mut pass_runs = 0u64;
                    let mut pass_pieces = 0u64;
                    for (shadow, ranges) in &dirty {
                        let Some((_, Some(before), size)) = shadow.card_sides() else {
                            continue;
                        };
                        if !bound_compute {
                            list.SetComputeRootSignature(&work.root);
                            list.SetPipelineState(&work.pso);
                            list.SetComputeRootUnorderedAccessView(
                                3,
                                work.differs.0.GetGPUVirtualAddress(),
                            );
                            bound_compute = true;
                        }
                        list.SetComputeRootShaderResourceView(
                            1,
                            shadow.buffer.GetGPUVirtualAddress(),
                        );
                        list.SetComputeRootUnorderedAccessView(2, before.GetGPUVirtualAddress());
                        if whole.iter().any(|s| Arc::ptr_eq(s, shadow)) {
                            let run = shadow.card_run(0, usize::MAX);
                            let constants = [run.first, run.skew, size as u32, run.pieces, 0, 0];
                            list.SetComputeRoot32BitConstants(0, 6, constants.as_ptr().cast(), 0);
                            list.Dispatch(run.pieces, 1, 1);
                            pass_runs += 1;
                            pass_pieces += u64::from(run.pieces);
                        } else {
                            for &(a, b) in ranges {
                                let run = shadow.card_run(a, b);
                                let constants =
                                    [run.first, run.skew, size as u32, run.pieces, 0, 0];
                                list.SetComputeRoot32BitConstants(
                                    0,
                                    6,
                                    constants.as_ptr().cast(),
                                    0,
                                );
                                list.Dispatch(run.pieces, 1, 1);
                                pass_runs += 1;
                                pass_pieces += u64::from(run.pieces);
                            }
                        }
                    }
                    if pass_runs != 0 {
                        CARD_PASSES[0].fetch_add(pass_runs, Ordering::Relaxed);
                        CARD_PASSES[1].fetch_add(pass_pieces, Ordering::Relaxed);
                    }
                    crate::Graphics::CardZones::layer_close(list);
                    crate::Graphics::SubmitZones::host(|| -> windows::core::Result<()> {
                        list.Close()?;
                        self.queues[crate::Graphics::Queues::GRAPHICS]
                            .ExecuteCommandLists(&[Some(list.cast()?)]);
                        Ok(())
                    })?;
                    Ok(())
                })()
            };
            if let Err(e) = recorded {
                fail(format_args!(
                    "host copies in the card's memory could not be brought up to date ({e})"
                ));
            }
            self.card_sent(crate::Graphics::Queues::GRAPHICS);
            used.push((false, sync));
        }

        if !copies.is_empty() {
            let Some(sync) = work.sync.pop().or_else(|| self.own_pair()) else {
                fail(format_args!(
                    "no host list for copies between host copies on the card"
                ));
            };
            let (allocator, list) = &sync;
            // SAFETY: previous run completed; buffer ranges were validated during planning.
            let recorded = unsafe {
                (|| -> windows::core::Result<()> {
                    crate::Graphics::SubmitZones::host(|| -> windows::core::Result<()> {
                        allocator.Reset()?;
                        list.Reset(allocator, None)
                    })?;
                    crate::Graphics::CardZones::layer(
                        list,
                        true,
                        "layer: copies between card copies",
                    );
                    for c in &copies {
                        list.CopyBufferRegion(&c.dst.buffer, c.to, &c.src.buffer, c.from, c.len);
                    }
                    crate::Graphics::CardZones::layer_close(list);
                    crate::Graphics::SubmitZones::host(|| -> windows::core::Result<()> {
                        list.Close()?;
                        self.queues[crate::Graphics::Queues::GRAPHICS]
                            .ExecuteCommandLists(&[Some(list.cast()?)]);
                        Ok(())
                    })?;
                    Ok(())
                })()
            };
            if let Err(e) = recorded {
                fail(format_args!(
                    "copies between host copies on the card could not be sent ({e})"
                ));
            }
            self.card_sent(crate::Graphics::Queues::GRAPHICS);
            used.push((false, sync));
        }

        let mut synced = Vec::with_capacity(dirty.len() + copies.len() * 2);
        for (shadow, _) in dirty {
            synced.push(shadow);
        }
        for c in copies {
            synced.push(c.src);
            synced.push(c.dst);
        }
        drop(order);

        let mut plan = CardPlan {
            ranges: Vec::with_capacity(declared.len()),
            check: None,
            _synced: synced,
            lists: used,
            sent_as,
            inflight: false,
            inflight_landed: 0,
            ring_id: 0,
        };

        let (start, limit) = work.ring.next_window();
        let mut at = start;
        let mut any_compared = false;
        for (shadow, mut ranges) in declared {
            if ranges.len() > 1 {
                ranges.sort_unstable();
                let mut write = 0usize;
                for read in 1..ranges.len() {
                    let (from, to) = ranges[read];
                    if from <= ranges[write].1 {
                        ranges[write].1 = ranges[write].1.max(to);
                    } else {
                        write += 1;
                        ranges[write] = (from, to);
                    }
                }
                ranges.truncate(write + 1);
            }
            let twin = shadow
                .card_sides()
                .is_some_and(|(_, before, _)| before.is_some());
            for (from, to) in ranges {
                let Some(span) = shadow.card_span(from, to) else {
                    continue;
                };
                let compared = twin && at.checked_add(span.pieces).is_some_and(|end| end <= limit);
                plan.ranges.push(CardRange {
                    shadow: Arc::clone(&shadow),
                    declared: (from, to),
                    span,
                    at,
                    compared,
                });
                if compared {
                    at += span.pieces;
                    any_compared = true;
                }
            }
        }
        plan.ring_id = work.ring.commit(start, at);
        COMPARE_RING_LOW.store(work.ring.is_low(), Ordering::Release);

        if any_compared {
            let Some(check) = work.check.pop().or_else(|| self.own_pair()) else {
                fail(format_args!(
                    "no host list for the compare of host copies in the card's memory"
                ));
            };
            let (allocator, list) = &check;
            // SAFETY: previous run of `check` completed before being returned to `work.check`.
            let recorded = unsafe {
                (|| -> windows::core::Result<ID3D12CommandList> {
                    allocator.Reset()?;
                    list.Reset(allocator, None)?;
                    crate::Graphics::CardZones::layer(list, false, "layer: compare of card copies");

                    list.ResourceBarrier(&[D3D12_RESOURCE_BARRIER {
                        Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
                        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
                        Anonymous: D3D12_RESOURCE_BARRIER_0 {
                            UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER {
                                pResource: std::mem::ManuallyDrop::new(None),
                            }),
                        },
                    }]);
                    list.SetComputeRootSignature(&work.root);
                    list.SetPipelineState(&work.pso);
                    list.SetComputeRootUnorderedAccessView(
                        3,
                        work.differs.0.GetGPUVirtualAddress(),
                    );
                    let mut compared_dispatches = 0u64;
                    let mode = if flown { 2 } else { 1 };
                    for r in plan.ranges.iter().filter(|r| r.compared) {
                        let Some((_, Some(before), size)) = r.shadow.card_sides() else {
                            continue;
                        };
                        let constants = [
                            r.span.first,
                            r.span.skew,
                            size as u32,
                            r.span.pieces,
                            r.at * 4,
                            mode,
                        ];
                        list.SetComputeRoot32BitConstants(0, 6, constants.as_ptr().cast(), 0);
                        list.SetComputeRootShaderResourceView(
                            1,
                            r.shadow.buffer.GetGPUVirtualAddress(),
                        );
                        list.SetComputeRootUnorderedAccessView(2, before.GetGPUVirtualAddress());
                        list.Dispatch(r.span.pieces, 1, 1);
                        compared_dispatches += 1;
                    }
                    if compared_dispatches != 0 {
                        CARD_PASSES[2].fetch_add(compared_dispatches, Ordering::Relaxed);
                    }

                    if flown && let Some(inflight) = &work.inflight {
                        list.ResourceBarrier(&[D3D12_RESOURCE_BARRIER {
                            Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
                            Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
                            Anonymous: D3D12_RESOURCE_BARRIER_0 {
                                UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER {
                                    pResource: std::mem::ManuallyDrop::new(None),
                                }),
                            },
                        }]);
                        list.SetComputeRootSignature(&inflight.root);
                        list.SetPipelineState(&inflight.pso);
                        list.SetComputeRootUnorderedAccessView(
                            2,
                            work.differs.0.GetGPUVirtualAddress(),
                        );
                        list.SetComputeRootUnorderedAccessView(
                            3,
                            inflight.table.0.GetGPUVirtualAddress(),
                        );
                        list.SetComputeRootUnorderedAccessView(
                            4,
                            inflight.fetched.0.GetGPUVirtualAddress(),
                        );
                        let mut every = true;
                        for r in plan.ranges.iter().filter(|r| r.compared) {
                            let Some((_, Some(_), size)) = r.shadow.card_sides() else {
                                every = false;
                                continue;
                            };
                            let groups = r.span.pieces.clamp(1, 65535);
                            let constants = [
                                r.span.first,
                                r.span.skew,
                                size as u32,
                                r.span.pieces,
                                r.at * 4,
                                inflight.landed,
                                inflight.fetched.2,
                                groups,
                            ];
                            list.SetComputeRoot32BitConstants(0, 8, constants.as_ptr().cast(), 0);
                            list.SetComputeRootShaderResourceView(
                                1,
                                r.shadow.buffer.GetGPUVirtualAddress(),
                            );
                            list.Dispatch(groups, 1, 1);
                        }
                        plan.inflight = every;
                        plan.inflight_landed = inflight.landed;
                    }
                    crate::Graphics::CardZones::layer_close(list);
                    list.Close()?;
                    list.cast()
                })()
            };
            match recorded {
                Ok(list) => plan.check = Some(list),
                Err(e) => fail(format_args!(
                    "the compare of host copies in the card's memory could not be recorded ({e})"
                )),
            }
            plan.lists.push((true, check));
        }
        Some(plan)
    }

    #[inline(always)]
    pub(in crate::Graphics::Host) fn card_results_low(&self) -> bool {
        COMPARE_RING_LOW.load(Ordering::Acquire)
    }

    pub(in crate::Graphics::Host) fn card_done(&self, plan: CardPlan) {
        let mut work = CARD_WORK.lock().unwrap_or_else(|e| e.into_inner());
        let Some(work) = work.as_mut() else {
            return;
        };
        for (check, list) in plan.lists {
            if check {
                work.check.push(list);
            } else {
                work.sync.push(list);
            }
        }
        work.ring.retire(plan.ring_id, late());
        COMPARE_RING_LOW.store(work.ring.is_low(), Ordering::Release);
    }

    pub(in crate::Graphics::Host) fn make_relay_fetch(&self) -> Option<RelayFetch> {
        let list = self.own_pair()?;
        // SAFETY: plain D3D12 fence and Win32 event creation.
        unsafe {
            let fence: ID3D12Fence = self.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).ok()?;
            let event = CreateEventW(None, false, false, None).ok()?;
            Some(RelayFetch {
                list,
                fence,
                event,
                sent: 0,
                buffer: None,
            })
        }
    }
}
