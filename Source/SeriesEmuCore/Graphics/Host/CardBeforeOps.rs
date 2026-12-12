use super::*;

impl Host {
pub(in crate::Graphics::Host) fn card_before(&self, runs: &[&HostList], flown: bool) -> Option<CardPlan> {
        let _zone = crate::Profiling::zone!("card_before: copies in the card's memory up");
        use std::sync::Arc;

        let mut declared: Vec<(Arc<crate::Graphics::Shadow::Shadow>, Vec<(usize, usize)>)> = Vec::new();
        for list in runs {
            for step in &list.deferred().copies {
                if let Step::GpuWrite(shadow, address, len) = step
                    && shadow.carded()
                {
                    let range = (*address, *address + *len);
                    match declared.iter_mut().find(|(s, _)| Arc::ptr_eq(s, shadow)) {
                        Some((_, ranges)) => {
                            if !ranges.contains(&range) {
                                ranges.push(range);
                            }
                        }
                        None => declared.push((shadow.clone(), vec![range])),
                    }
                }
            }

            for (shadow, address, len) in list
                .card_declared
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
            {
                if !shadow.carded() {
                    continue;
                }
                let range = (*address, *address + *len);
                match declared.iter_mut().find(|(s, _)| Arc::ptr_eq(s, shadow)) {
                    Some((_, ranges)) => {
                        if !ranges.contains(&range) {
                            ranges.push(range);
                        }
                    }
                    None => declared.push((shadow.clone(), vec![range])),
                }
            }
        }

        let air = self
            .flights(crate::Graphics::Queues::COMPUTE, 0, |flights, waited| {
                let live: Vec<_> = flights.iter().filter(|f| f.0 > waited).collect();
                let latest = live.last()?.0;
                let mut named: Option<FastSet<usize>> = Some(FastSet::default());
                for (_, t) in &live {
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
                Some((latest, named))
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
                whole.push(shadow.clone());
                if !dirty.iter().any(|(s, _)| Arc::ptr_eq(s, shadow)) {
                    dirty.push((shadow.clone(), Vec::new()));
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
        let mut used: Vec<(bool, Prelude)> = Vec::new();
        if !dirty.is_empty() {
            let Some(sync) = work.sync.pop().or_else(|| self.own_pair()) else {
                fail(format_args!(
                    "no host list to bring host copies in the card's memory up to date"
                ));
            };
            let (allocator, list) = &sync;
            // SAFETY: the list's last run finished (it ran ahead of a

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
                    let copies = |shadow: &crate::Graphics::Shadow::Shadow,
                                  staging: &ID3D12Resource,
                                  ranges: &[(usize, usize)]| {
                        for &(a, b) in ranges {
                            list.CopyBufferRegion(
                                &shadow.buffer,
                                a as u64,
                                staging,
                                a as u64,
                                (b - a) as u64,
                            );
                            crate::Graphics::Shadow::CARD_STATS[0]
                                .fetch_add((b - a) as u64, Ordering::Relaxed);
                        }
                        crate::Graphics::Shadow::CARD_STATS[1]
                            .fetch_add(ranges.len() as u64, Ordering::Relaxed);
                    };

                    let mut barriers = Vec::new();
                    for (shadow, ranges) in &dirty {
                        let Some((staging, before, _)) = shadow.card_sides() else {
                            continue;
                        };
                        copies(shadow, staging, ranges);
                        if before.is_some() && !ranges.is_empty() {
                            barriers.push(transition(
                                &shadow.buffer,
                                D3D12_RESOURCE_STATE_COPY_DEST,
                                D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
                            ));
                        }
                    }
                    if !barriers.is_empty() {
                        list.ResourceBarrier(&barriers);
                    }
                    for (shadow, ranges) in &dirty {
                        let Some((_, before, size)) = shadow.card_sides() else {
                            continue;
                        };
                        let Some(before) = before else {
                            continue;
                        };

                        list.SetComputeRootSignature(&work.root);
                        list.SetPipelineState(&work.pso);
                        list.SetComputeRootShaderResourceView(
                            1,
                            shadow.buffer.GetGPUVirtualAddress(),
                        );
                        list.SetComputeRootUnorderedAccessView(2, before.GetGPUVirtualAddress());
                        list.SetComputeRootUnorderedAccessView(
                            3,
                            work.differs.0.GetGPUVirtualAddress(),
                        );
                        let runs: Vec<crate::Graphics::Shadow::CardSpan> =
                            if whole.iter().any(|s| Arc::ptr_eq(s, shadow)) {
                                vec![shadow.card_run(0, usize::MAX)]
                            } else {
                                ranges.iter().map(|&(a, b)| shadow.card_run(a, b)).collect()
                            };
                        CARD_PASSES[0].fetch_add(runs.len() as u64, Ordering::Relaxed);
                        CARD_PASSES[1].fetch_add(
                            runs.iter().map(|r| u64::from(r.pieces)).sum::<u64>(),
                            Ordering::Relaxed,
                        );
                        for run in runs {
                            let constants = [run.first, run.skew, size as u32, run.pieces, 0, 0];
                            list.SetComputeRoot32BitConstants(0, 6, constants.as_ptr().cast(), 0);
                            list.Dispatch(run.pieces, 1, 1);
                        }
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
            // SAFETY: as for the send-up's list; the ranges lie in the

            let recorded = unsafe {
                (|| -> windows::core::Result<()> {
                    crate::Graphics::SubmitZones::host(|| -> windows::core::Result<()> {
                        allocator.Reset()?;
                        list.Reset(allocator, None)
                    })?;
                    crate::Graphics::CardZones::layer(list, true, "layer: copies between card copies");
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

        let held: Vec<Arc<crate::Graphics::Shadow::Shadow>> =
            copies.into_iter().flat_map(|c| [c.src, c.dst]).collect();
        drop(order);
        let mut plan = CardPlan {
            ranges: Vec::new(),
            check: None,
            _synced: dirty
                .into_iter()
                .map(|(shadow, _)| shadow)
                .chain(held)
                .collect(),
            lists: used,
            sent_as,
            inflight: false,
            inflight_landed: 0,
            ring_id: 0,
        };

        let (start, limit) = work.ring.next_window();
        let mut at = start;
        for (shadow, ranges) in &declared {
            let mut sorted = ranges.clone();
            sorted.sort_unstable();
            let mut spans: Vec<(usize, usize)> = Vec::new();
            for (from, to) in sorted {
                match spans.last_mut() {
                    Some(last) if from <= last.1 => last.1 = last.1.max(to),
                    _ => spans.push((from, to)),
                }
            }
            let twin = shadow
                .card_sides()
                .is_some_and(|(_, before, _)| before.is_some());
            for (from, to) in spans {
                let Some(span) = shadow.card_span(from, to) else {
                    continue;
                };
                let compared = twin && at.checked_add(span.pieces).is_some_and(|end| end <= limit);
                plan.ranges.push(CardRange {
                    shadow: shadow.clone(),
                    declared: (from, to),
                    span,
                    at,
                    compared,
                });
                if compared {
                    at += span.pieces;
                }
            }
        }
        plan.ring_id = work.ring.commit(start, at);
        COMPARE_RING_LOW.store(work.ring.is_low(), Ordering::Release);
        if plan.ranges.iter().any(|r| r.compared) {
            let Some(check) = work.check.pop().or_else(|| self.own_pair()) else {
                fail(format_args!(
                    "no host list for the compare of host copies in the card's memory"
                ));
            };
            let (allocator, list) = &check;
            // SAFETY: the list's last run finished (its submission was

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
                    for r in plan.ranges.iter().filter(|r| r.compared) {
                        let Some((_, Some(before), size)) = r.shadow.card_sides() else {
                            continue;
                        };
                        let store = flown;
                        let constants = [
                            r.span.first,
                            r.span.skew,
                            size as u32,
                            r.span.pieces,
                            r.at * 4,
                            if store { 2 } else { 1 },
                        ];
                        list.SetComputeRoot32BitConstants(0, 6, constants.as_ptr().cast(), 0);
                        list.SetComputeRootShaderResourceView(
                            1,
                            r.shadow.buffer.GetGPUVirtualAddress(),
                        );
                        list.SetComputeRootUnorderedAccessView(2, before.GetGPUVirtualAddress());
                        list.Dispatch(r.span.pieces, 1, 1);
                        CARD_PASSES[2].fetch_add(1, Ordering::Relaxed);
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
                work.check.push(list)
            } else {
                work.sync.push(list)
            }
        }
        work.ring.retire(plan.ring_id, late());
        COMPARE_RING_LOW.store(work.ring.is_low(), Ordering::Release);
    }

    pub(in crate::Graphics::Host) fn make_relay_fetch(&self) -> Option<RelayFetch> {
        let list = self.own_pair()?;
        // SAFETY: plain objects of our own.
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
