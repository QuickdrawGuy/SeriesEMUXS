use super::*;

impl Host {
pub(in crate::Graphics::Host) fn behind_fetch(&self) {
        let mark = {
            let mut mark = RELAY_FETCH.lock().unwrap_or_else(|e| e.into_inner());
            match mark.as_mut() {
                Some(m) if m.told < m.value => {
                    m.told = m.value;
                    Some((m.fence.clone(), m.value))
                }
                _ => None,
            }
        };
        let Some((fence, value)) = mark else { return };
        // SAFETY: a plain query.
        if unsafe { fence.GetCompletedValue() } >= value {
            return;
        }
        // SAFETY: our queue and the relay's fence, at a value whose signal

        if let Err(e) = unsafe { self.queues[crate::Graphics::Queues::COMPUTE].Wait(&fence, value) } {
            fail(format_args!(
                "the compute queue could not be told to wait for the relay's fetch ({e})"
            ));
        }
        crate::Graphics::Queues::waited(crate::Graphics::Queues::COMPUTE, crate::Graphics::Queues::WHY_FETCH);
        crate::Graphics::CardZones::behind(
            crate::Graphics::Queues::COMPUTE,
            crate::Graphics::CardZones::WAIT_FETCH,
        );
    }

    pub(crate) fn execute_late(
        &self,
        lists: Vec<crate::Graphics::List::Detached>,
        order: Vec<usize>,
        queue: usize,
        after: [u64; 2],
    ) {
        if order.is_empty() {
            crate::Graphics::List::recycle(lists, &order);
            return;
        }

        let _zones = crate::Graphics::SubmitZones::enter(crate::Graphics::SubmitZones::Place::Join);
        late_threads();
        let sent = {
            let runs: Vec<&HostList> = order.iter().map(|&i| lists[i].host()).collect();
            self.submit(&runs, true, false, queue, after)
        };
        let Some((submitted, sent)) = sent else {
            crate::Graphics::List::recycle(lists, &order);
            return;
        };
        let limit = late_most();
        let most = {
            let mut line = line();
            let Line {
                line: items,
                written,
                by_copy,
                lists: flying,
                ..
            } = &mut *line;
            join_ranges(
                written,
                sent.back
                    .iter()
                    .flat_map(|(_, ranges)| ranges.iter().copied())
                    .chain(sent.backs.iter().copied())
                    .chain(closed_in_line(&sent.closed).map(|(_, a, b)| (a, b))),
            );
            join_copy_ranges(
                by_copy,
                sent.back
                    .iter()
                    .flat_map(|(shadow, ranges)| {
                        let owner = std::sync::Arc::as_ptr(shadow) as usize;
                        ranges.iter().map(move |&(a, b)| (owner, a, b))
                    })
                    .chain(sent.backs.iter().map(|&(a, b)| (0, a, b)))
                    .chain(closed_in_line(&sent.closed)),
            );
            in_air_changed(written, by_copy);
            *flying += order.len();
            items.push(Late::Run(Flight {
                number: sent.number,
                queue: sent.queue,
                fence: sent.fence,
                lists,
                order,
                card: sent.card,
                back: sent.back,
                closed: sent.closed,
                backs: sent.backs,
                touch: sent.touch,
                layers: sent.layers,
                sent_at: sent.sent_at,
            }));
            items.extend(
                sent.writes
                    .into_iter()
                    .map(|(at, what, bytes, mark)| Late::Write(at, what, bytes, mark)),
            );
            *flying >= limit
        };
        LATE_STATS[0].fetch_add(1, Ordering::Relaxed);
        RELAY_MOVED.notify_one();
        crate::Graphics::SubmitZones::to(crate::Graphics::SubmitZones::Place::Most);
        if most {
            relay_wait(WHY_MOST, |line| line.lists < limit);
        } else {
            LINE_MOVED.notify_one();
        }

        drop(submitted);
    }

    pub(crate) fn run_own(
        &self,
        list: &ID3D12GraphicsCommandList,
        fence: &ID3D12Fence,
        value: u64,
    ) -> windows::core::Result<()> {
        // SAFETY: a closed list, our queue and the caller's fence.
        unsafe {
            self.queues[crate::Graphics::Queues::GRAPHICS].ExecuteCommandLists(&[Some(list.cast()?)]);
            self.queues[crate::Graphics::Queues::GRAPHICS].Signal(fence, value)?;
        }
        self.card_sent(crate::Graphics::Queues::GRAPHICS);
        Ok(())
    }

    pub(in crate::Graphics::Host) fn execute_own(&self, list: &HostList) -> u64 {
        late_threads();
        let Some((submitted, sent)) =
            self.submit(&[list], true, true, crate::Graphics::Queues::GRAPHICS, [0; 2])
        else {
            return 0;
        };
        let number = sent.number;
        {
            let mut line = line();
            let Line {
                line: items,
                written,
                by_copy,
                lists: flying,
                ..
            } = &mut *line;
            join_ranges(
                written,
                sent.back
                    .iter()
                    .flat_map(|(_, ranges)| ranges.iter().copied())
                    .chain(sent.backs.iter().copied())
                    .chain(closed_in_line(&sent.closed).map(|(_, a, b)| (a, b))),
            );
            join_copy_ranges(
                by_copy,
                sent.back
                    .iter()
                    .flat_map(|(shadow, ranges)| {
                        let owner = std::sync::Arc::as_ptr(shadow) as usize;
                        ranges.iter().map(move |&(a, b)| (owner, a, b))
                    })
                    .chain(sent.backs.iter().map(|&(a, b)| (0, a, b)))
                    .chain(closed_in_line(&sent.closed)),
            );
            in_air_changed(written, by_copy);
            *flying += 1;
            items.push(Late::Run(Flight {
                number,
                queue: sent.queue,
                fence: sent.fence,
                lists: Vec::new(),
                order: Vec::new(),
                card: sent.card,
                back: sent.back,
                closed: sent.closed,
                backs: sent.backs,
                touch: sent.touch,
                layers: sent.layers,
                sent_at: sent.sent_at,
            }));
            items.extend(
                sent.writes
                    .into_iter()
                    .map(|(at, what, bytes, mark)| Late::Write(at, what, bytes, mark)),
            );
        }
        LATE_STATS[0].fetch_add(1, Ordering::Relaxed);
        LINE_MOVED.notify_one();
        RELAY_MOVED.notify_one();
        drop(submitted);
        number
    }

    pub(in crate::Graphics::Host) fn settle(&self, _submitted: &mut [u64; 2], why: usize) {
        if !late() {
            return;
        }
        let _zone = crate::Profiling::zone!("settle: every flight landed", "why {why}");
        let _phase = crate::Graphics::VmCalls::enter(crate::Graphics::VmCalls::Phase::RelayWait);
        relay_wait(why, |line| line.line.is_empty() && !line.settling);
    }

    
}
