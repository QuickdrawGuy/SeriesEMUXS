use super::*;

impl Host {
pub(crate) fn read_now(
        &self,
        texture: &ID3D12Resource,
        parts: &[(u32, D3D12_PLACED_SUBRESOURCE_FOOTPRINT)],
        total: u64,
    ) -> Option<Vec<u8>> {
        struct Own {
            list: Prelude,
            fence: ID3D12Fence,
            event: HANDLE,
            sent: u64,
        }
        // SAFETY: D3D12 objects and an event handle, used under the lock.
        unsafe impl Send for Own {}
        static OWN: Mutex<Option<Own>> = Mutex::new(None);
        let _zone = crate::Profiling::zone!("mips: a level read back");
        let mut own = OWN.lock().unwrap_or_else(|e| e.into_inner());
        if own.is_none() {
            let list = self.own_pair()?;
            // SAFETY: plain objects of our own.
            *own = unsafe {
                let fence: ID3D12Fence = self.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).ok()?;
                let event = CreateEventW(None, false, false, None).ok()?;
                Some(Own {
                    list,
                    fence,
                    event,
                    sent: 0,
                })
            };
        }
        let o = own.as_mut()?;
        let buffer = self.read_back_buffer(Pool::ReadBack, total)?;
        o.sent += 1;
        let ((allocator, list), fence, event, sent) = (&o.list, &o.fence, o.event, o.sent);
        // SAFETY: the list's last run was waited for under this lock; a live

        let ran = unsafe {
            (|| -> windows::core::Result<()> {
                allocator.Reset()?;
                list.Reset(allocator, None)?;
                for (sub, footprint) in parts {
                    let to = D3D12_TEXTURE_COPY_LOCATION {
                        pResource: std::mem::transmute_copy(&buffer),
                        Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                            PlacedFootprint: *footprint,
                        },
                    };
                    let from = D3D12_TEXTURE_COPY_LOCATION {
                        pResource: std::mem::transmute_copy(texture),
                        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                            SubresourceIndex: *sub,
                        },
                    };
                    list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
                }
                list.Close()?;
                let graphics = &self.queues[crate::Graphics::Queues::GRAPHICS];
                graphics.ExecuteCommandLists(&[Some(list.cast::<ID3D12CommandList>()?)]);
                graphics.Signal(fence, sent)?;
                self.card_sent(crate::Graphics::Queues::GRAPHICS);
                fence.SetEventOnCompletion(sent, event)?;
                let _waiting = crate::Profiling::zone!("wait: the card (a level read back)");
                WaitForSingleObject(event, INFINITE);
                Ok(())
            })()
        };
        if let Err(e) = ran {
            tracing::warn!(error = %e, "mips: a level could not be read back from the card");
            return None;
        }
        let mut data = std::ptr::null_mut();
        let read = D3D12_RANGE {
            Begin: 0,
            End: total as usize,
        };
        let written = D3D12_RANGE::default();
        // SAFETY: a read-back buffer of `total` bytes the card has written

        unsafe {
            buffer.Map(0, Some(&raw const read), Some(&mut data)).ok()?;
            let bytes = std::slice::from_raw_parts(data.cast::<u8>(), total as usize).to_vec();
            buffer.Unmap(0, Some(&raw const written));
            Some(bytes)
        }
    }

    pub(in crate::Graphics::Host) fn relay_card_back(&self, plans: &[&CardPlan], fetch: &mut Option<RelayFetch>) {
        let _zone = crate::Profiling::zone!("relay: card copies back");
        if inflight_fetch() {
            let landed = self.relay_card_inflight(plans);
            inflight_tickets_landed(plans);
            if landed {
                return;
            }
        }
        let differs = {
            let work = CARD_WORK.lock().unwrap_or_else(|e| e.into_inner());
            work.as_ref()
                .map(|work| (work.differs.1, (work.differs.2 / 4) as usize))
        };
        let mut pieces: Vec<(
            std::sync::Arc<crate::Graphics::Shadow::Shadow>,
            usize,
            usize,
            u64,
        )> = Vec::new();
        let mut total = 0u64;
        if let Some((differs, dwords)) = differs {
            // SAFETY: the mapping of the results. The compares of these

            let differs = unsafe { std::slice::from_raw_parts(differs as *const u32, dwords) };
            let mut seen = std::collections::HashSet::new();
            for plan in plans {
                let flags: Vec<(usize, u32, bool)> = plan
                    .ranges
                    .iter()
                    .flat_map(|r| {
                        (0..r.span.pieces).map(move |p| {
                            let flagged = !r.compared
                                || differs.get((r.at + p) as usize).is_none_or(|&d| d != 0);
                            (
                                std::sync::Arc::as_ptr(&r.shadow) as usize,
                                r.span.first + p,
                                flagged,
                            )
                        })
                    })
                    .collect();
                let fetched = flagged_pieces(&flags);
                for r in &plan.ranges {
                    let copy = std::sync::Arc::as_ptr(&r.shadow) as usize;
                    for p in 0..r.span.pieces {
                        if !fetched.contains(&(copy, r.span.first + p)) {
                            continue;
                        }
                        let (lo, hi) = r.shadow.card_piece(&r.span, p);
                        if lo < hi && seen.insert((copy, lo, hi)) {
                            pieces.push((r.shadow.clone(), lo, hi, total));
                            total += (hi - lo) as u64;
                        }
                    }
                    crate::Graphics::Shadow::CARD_STATS[2]
                        .fetch_add(u64::from(r.span.pieces), Ordering::Relaxed);
                }
            }
        }
        if pieces.is_empty() {
            if inflight_fetch() {
                if let Some(last) = plans.iter().map(|p| p.sent_as).max() {
                    crate::Graphics::Shadow::relay_fetched(last);
                }
                return;
            }

            crate::Graphics::Shadow::relay_fetched(
                *QUEUE_ORDER.lock().unwrap_or_else(|e| e.into_inner()),
            );
            return;
        }
        if inflight_fetch() {
            INFLIGHT_STATS[3].fetch_add(1, Ordering::Relaxed);
        }
        if fetch.is_none() {
            *fetch = self.make_relay_fetch();
        }
        let Some(f) = fetch.as_mut() else {
            fail(format_args!(
                "no list, fence or event to fetch what shaders wrote to the card's memory"
            ));
        };
        if f.buffer.as_ref().is_none_or(|b| b.2 < total) {
            let size = total.next_multiple_of(16 << 20);
            f.buffer = self
                .shared_buffer(Pool::ReadBack, size)
                .map(|(buffer, data)| (buffer, data as usize, size));
        }
        let Some((buffer, data, _)) = f.buffer.clone() else {
            fail(format_args!(
                "no memory to fetch what shaders wrote to the card's memory ({total} bytes)"
            ));
        };
        f.sent += 1;
        let ((allocator, list), fence, event, sent) =
            (f.list.clone(), f.fence.clone(), f.event, f.sent);
        let waiting = std::time::Instant::now();
        // SAFETY: the list's last run was waited for by this thread; live

        let ran = unsafe {
            (|| -> windows::core::Result<u64> {
                allocator.Reset()?;
                list.Reset(&allocator, None)?;
                for (shadow, lo, hi, at) in &pieces {
                    list.CopyBufferRegion(
                        &buffer,
                        *at,
                        &shadow.buffer,
                        *lo as u64,
                        (*hi - *lo) as u64,
                    );
                }
                list.Close()?;
                let lists = [Some(list.cast::<ID3D12CommandList>()?)];

                let order = QUEUE_ORDER.lock().unwrap_or_else(|e| e.into_inner());
                let graphics = &self.queues[crate::Graphics::Queues::GRAPHICS];
                self.order(
                    crate::Graphics::Queues::GRAPHICS,
                    self.signalled[crate::Graphics::Queues::COMPUTE].load(Ordering::Acquire),
                    crate::Graphics::Queues::WHY_SEND,
                );
                graphics.ExecuteCommandLists(&lists);
                graphics.Signal(&fence, sent)?;
                {
                    let mut mark = RELAY_FETCH.lock().unwrap_or_else(|e| e.into_inner());
                    let told = mark.as_ref().map_or(0, |m| m.told);
                    *mark = Some(FetchMark {
                        fence: fence.clone(),
                        value: sent,
                        told,
                    });
                }
                let after = *order;
                drop(order);
                self.card_sent(crate::Graphics::Queues::GRAPHICS);
                fence.SetEventOnCompletion(sent, event)?;
                let waiting = crate::Profiling::zone!("wait: the card (card copies fetched)");
                WaitForSingleObject(event, INFINITE);
                drop(waiting);
                Ok(after)
            })()
        };
        let after = match ran {
            Ok(after) => after,
            Err(e) => fail(format_args!(
                "what shaders wrote to the card's memory could not be fetched ({e})"
            )),
        };

        if inflight_fetch()
            && after > 1
            && let Some(inflight) = CARD_WORK
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_mut()
                .and_then(|w| w.inflight.as_mut())
        {
            inflight.brought.extend(
                pieces
                    .iter()
                    .map(|(shadow, lo, hi, _)| (shadow.clone(), *lo, *hi, after - 1)),
            );
        }
        let us = waiting.elapsed().as_micros() as u64;
        RELAY_STATS[3].fetch_add(us, Ordering::Relaxed);
        {
            use crate::Graphics::Shadow::CARD_STATS;
            CARD_STATS[3].fetch_add(pieces.len() as u64, Ordering::Relaxed);
            CARD_STATS[4].fetch_add(total, Ordering::Relaxed);
            CARD_STATS[5].fetch_add(1, Ordering::Relaxed);
            CARD_STATS[6].fetch_add(us, Ordering::Relaxed);
        }

        for chunk in pieces.chunk_by(|a, b| std::sync::Arc::ptr_eq(&a.0, &b.0)) {
            chunk[0]
                .0
                .opening(chunk.iter().map(|(_, lo, hi, _)| (*lo, *hi - *lo)));
        }
        let mut title = Vec::new();
        let mut written = 0;
        for (shadow, lo, hi, at) in &pieces {
            // SAFETY: the mapping of the fetched bytes, `total` of them;

            let gpu =
                unsafe { std::slice::from_raw_parts((data + *at as usize) as *const u8, hi - lo) };
            let merged = shadow.card_merge_relay(*lo, gpu, after, &mut title);
            written += merged;
        }
        COPY_BACK[1].fetch_add(written as u64, Ordering::Relaxed);

        let landed = plans.iter().map(|p| p.sent_as).max();
        crate::Graphics::Shadow::relay_fetched(fallback_fetched_mark(inflight_fetch(), after, landed));
    }

    pub(in crate::Graphics::Host) fn relay_card_inflight(&self, plans: &[&CardPlan]) -> bool {
        let _zone = crate::Profiling::zone!("relay: card copies fetched in flight");
        use std::sync::Arc;
        type Piece = (Arc<crate::Graphics::Shadow::Shadow>, usize, usize, usize, u64);
        let mut pieces: Vec<Piece> = Vec::new();
        {
            let work = CARD_WORK.lock().unwrap_or_else(|e| e.into_inner());
            let Some(work) = work.as_ref() else {
                return false;
            };
            let Some(inflight) = &work.inflight else {
                return false;
            };
            let dwords = (work.differs.2 / 4) as usize;
            // SAFETY: the mappings of the results and the tickets. The

            let (differs, table) = unsafe {
                (
                    std::slice::from_raw_parts(work.differs.1 as *const u32, dwords),
                    std::slice::from_raw_parts((inflight.table.1 as *const u32).add(1), dwords),
                )
            };
            let slots = inflight.fetched.2;
            for plan in plans {
                if plan.ranges.is_empty() {
                    continue;
                }
                if !plan.inflight || plan.ranges.iter().any(|r| !r.compared) {
                    return false;
                }

                let mut tickets: std::collections::HashMap<(usize, u32), u32> =
                    std::collections::HashMap::new();
                let mut flags: Vec<(usize, u32, bool)> = Vec::new();
                for r in &plan.ranges {
                    let copy = Arc::as_ptr(&r.shadow) as usize;
                    for p in 0..r.span.pieces {
                        let at = (r.at + p) as usize;
                        let (Some(&flag), Some(&entry)) = (differs.get(at), table.get(at)) else {
                            return false;
                        };
                        if flag != 0 {
                            if entry == INFLIGHT_NONE {
                                return false;
                            }
                            if !inflight_gets_slot(entry, plan.inflight_landed, slots) {
                                INFLIGHT_STATS[2].fetch_add(1, Ordering::Relaxed);
                                return false;
                            }
                            tickets.insert((copy, r.span.first + p), entry);
                        }
                        flags.push((copy, r.span.first + p, flag != 0));
                    }
                }
                let fetched = flagged_pieces(&flags);
                let mut seen = std::collections::HashSet::new();
                for r in &plan.ranges {
                    let copy = Arc::as_ptr(&r.shadow) as usize;
                    for p in 0..r.span.pieces {
                        let piece = r.span.first + p;
                        if !fetched.contains(&(copy, piece)) {
                            continue;
                        }
                        let (lo, hi) = r.shadow.card_piece(&r.span, p);
                        if lo >= hi || !seen.insert((copy, lo, hi)) {
                            continue;
                        }
                        let from = inflight_piece_from(&r.span, p);
                        let Some(&k) = tickets.get(&(copy, piece)) else {
                            return false;
                        };
                        if lo < from || (hi - from) as u64 > INFLIGHT_SLOT {
                            return false;
                        }
                        let slot =
                            inflight.fetched.1 + (k % slots) as usize * INFLIGHT_SLOT as usize;

                        let newer: Vec<(usize, usize)> = inflight
                            .brought
                            .iter()
                            .filter(|b| {
                                b.3 >= plan.sent_as
                                    && Arc::ptr_eq(&b.0, &r.shadow)
                                    && b.1 < hi
                                    && b.2 > lo
                            })
                            .map(|b| (b.1, b.2))
                            .collect();
                        for (a, b) in crate::Graphics::Shadow::outside(lo, hi, newer) {
                            pieces.push((r.shadow.clone(), a, b, slot + (a - from), plan.sent_as));
                        }
                    }
                }
            }
        }

        let mut title = Vec::new();
        let (mut written, mut bytes) = (0, 0u64);
        for (shadow, lo, hi, at, after) in &pieces {
            // SAFETY: inside the mapping of the slots (checked above); the

            let gpu = unsafe { std::slice::from_raw_parts(*at as *const u8, hi - lo) };
            written += shadow.card_merge_relay(*lo, gpu, *after, &mut title);
            bytes += (hi - lo) as u64;
        }
        for plan in plans {
            for r in &plan.ranges {
                crate::Graphics::Shadow::CARD_STATS[2]
                    .fetch_add(u64::from(r.span.pieces), Ordering::Relaxed);
            }
        }
        COPY_BACK[1].fetch_add(written as u64, Ordering::Relaxed);
        INFLIGHT_STATS[0].fetch_add(pieces.len() as u64, Ordering::Relaxed);
        INFLIGHT_STATS[1].fetch_add(bytes, Ordering::Relaxed);

        if let Some(last) = plans.iter().map(|p| p.sent_as).max() {
            crate::Graphics::Shadow::relay_fetched(last);
        }
        true
    }

    
}
