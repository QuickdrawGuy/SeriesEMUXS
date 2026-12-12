use super::*;

impl State {
pub(in crate::Graphics::Commands::Draw) fn stage_lists(
        &mut self,
        list: &HostList,
        t: &crate::Graphics::Pipeline::Translated,
        plan: &crate::Graphics::Pipeline::Host::Plan,
        compute: bool,
        made: &mut Vec<(u8, u32)>,
        lists: Lists<'_>,
    ) -> Option<D3D12_GPU_DESCRIPTOR_HANDLE> {
        let Lists {
            words,
            starts,
            selected,
            twins,
            viewed,
            kinds,
        } = lists;
        let Some(heap) = (match self.heaps[0] {
            0 => None,
            h => Some(crate::Graphics::Descriptor::heap(h as This)),
        }) else {
            once!(
                "draw: dropped, a stage reads its tables through lists without a bound view heap"
            );
            return None;
        };
        let host = heap.host()?;
        let heap_key = std::ptr::from_ref(heap) as usize;
        let staged_here = crate::Graphics::Descriptor::Stage::region_in(&host.heap);

        let live = self.live.begin();
        let at_seen = crate::Graphics::CpuCost::started();
        self.seen.begin(list, live);

        let now = {
            let moved = crate::Graphics::Descriptor::Stage::moved();
            self.seen.refreshes_now(list);
            self.seen.textures_now(list);
            self.seen.objects_now();
            Counts {
                moved,
                buffers: self.seen.buffers_emptied,
                textures: self.seen.textures_emptied,
                objects: self.seen.objects_emptied,
            }
        };
        crate::Graphics::CpuCost::ended(crate::Graphics::CpuCost::VIEW_SEEN, at_seen);
        if !t.host.half_views.is_empty() {
            crate::Graphics::Halves::add(crate::Graphics::Halves::N::Binds, 1);
        }
        for table_plan in &plan.tables {
            let slot = table_plan.slot;
            let Some(&Root::Table(table)) = self.roots_ref(compute).get(usize::from(slot)) else {
                continue;
            };

            let Some(first) = heap.index(table) else {
                for u in &table_plan.used {
                    if !self.past_host(u, compute) {
                        self.table_entry(list, u, compute);
                    }
                }
                continue;
            };
            let described = self.table_slots[usize::from(compute)]
                .get(usize::from(slot))
                .filter(|s| s.table == table)
                .map_or(Described::None, |s| s.described);
            let at = match described {
                Described::None => {
                    once!(
                        slot,
                        table = format_args!("{table:#x}"),
                        "descriptor table: a draw or dispatch reads one nothing described (not the table of its \
                         thread's last fill, not a persistent table), it is dropped"
                    );
                    crate::Graphics::TableFill::add(crate::Graphics::TableFill::N::Dropped, 1);
                    return None;
                }
                Described::Transient(_) => At::Slot(slot),
                Described::Persistent(i) => At::Persistent(i),
            };

            let picks: &[u32] = if table_plan.indexed.is_empty()
                && table_plan.halves.last().is_none_or(|&k| k < LIST_MOST)
            {
                &table_plan.halves
            } else {
                selected.clear();
                selected.extend(table_plan.indexed.iter().map(|index| {
                    let constant = self.user_value(
                        compute,
                        index.constant_slot,
                        RootType::Constants,
                        index.constant_dword,
                    );

                    index.byte_offset.wrapping_add(constant << index.shift) / 32
                }));
                selected.extend_from_slice(&table_plan.halves);
                selected.sort_unstable();
                selected.dedup();
                if selected.last().is_some_and(|&k| k >= LIST_MOST) {
                    once!(
                        slot,
                        "table entry: one selected past the most a list holds is not written"
                    );
                    selected.retain(|&k| k < LIST_MOST);
                }
                &selected[..]
            };
            let reads = Reads {
                named: &table_plan.named,
                bits: &table_plan.named_bits,
                picks,
            };
            let lent = self.lent.take().unwrap_or_default();
            let mut built = std::mem::replace(self.built_mut(compute, at), lent);
            let at_fill = crate::Graphics::CpuCost::started();
            let stood = self.stand(
                list,
                host,
                heap,
                heap_key,
                staged_here,
                (table, first, described),
                now,
                reads,
                &mut built,
                compute,
            );
            crate::Graphics::CpuCost::ended(crate::Graphics::CpuCost::VIEW_FILL, at_fill);
            self.lent = Some(std::mem::replace(self.built_mut(compute, at), built));
            stood?;
            let reach = (table_plan.named.len() as u32).max(picks.last().map_or(0, |&k| k + 1));

            twins.clear();
            if !table_plan.half_dwords.is_empty() {
                half_twins_into(heap, &self.live, table, &table_plan.half_dwords, twins);
            }
            let built = self.built_ref(compute, at);
            let len = built.words.len();

            viewed.clear();
            viewed.extend(
                built
                    .bytes
                .iter()
                .filter(|&&k| {
                    let slot = table_plan
                        .slot_bits
                        .get(k as usize / 64)
                        .is_some_and(|w| w & 1 << (k % 64) != 0);
                    (table_plan.every_slot || slot) && reads.has(k)
                })
                    .filter_map(|&k| {
                        Some((
                            k,
                            entry_kind(
                                *built
                                    .entries
                                    .get(usize::from(*built.at.get(k as usize)?).checked_sub(1)?)?,
                            ),
                        ))
                    }),
            );
            if twins.is_empty() && viewed.is_empty() && reach as usize <= len {
                starts.push(Placed {
                    slot,
                    source: Source::Table(at),
                    len,
                    chunk: built.chunk,
                    offset: built.offset,
                });
            } else {
                if reach > built.count {
                    once!(
                        slot,
                        reach,
                        count = built.count,
                        "table entry: a stage names or selects one at or past the table's size, it reads the null \
                         slot"
                    );
                }
                let start = words.len();
                words.extend_from_slice(&built.words);
                words.resize(start + len.max(reach as usize), host.title_null());

                kinds.clear();
                kinds.extend(twins.iter().map(|(k, ..)| {
                    built
                        .entries
                        .iter()
                        .find(|&&e| e & crate::Graphics::TableFill::INDEX == *k)
                        .map(|&e| entry_kind(e))
                }));
                if !twins.is_empty() {
                    crate::Graphics::Halves::add(crate::Graphics::Halves::N::Fresh, 1);
                }
                let at_writes = crate::Graphics::CpuCost::started();
                for ((k, view, twin), kind) in twins.iter().zip(kinds.iter()) {
                    let Some(kind) = kind else {
                        continue;
                    };
                    let word = self.twin_entry(list, host, heap_key, view, twin, *kind)?;
                    if let Some(w) = words.get_mut(start + *k as usize) {
                        *w = word;
                    }
                }
                if table_plan.every_slot {
                    crate::Graphics::TableFill::add(
                        crate::Graphics::TableFill::N::ByteViewsEvery,
                        viewed.len() as u64,
                    );
                }
                for (k, kind) in viewed.iter() {
                    let word =
                        self.view_entry(list, host, heap_key, table + u64::from(*k) * 32, *kind)?;
                    if let Some(w) = words.get_mut(start + *k as usize) {
                        *w = word;
                    }
                }
                crate::Graphics::CpuCost::ended(crate::Graphics::CpuCost::VIEW_WRITES, at_writes);
                starts.push(Placed {
                    slot,
                    source: Source::Own(start),
                    len: words.len() - start,
                    chunk: 0,
                    offset: 0,
                });
            }

        }

        let lone = starts.is_empty();
        if lone {
            words.push(host.title_null());
            starts.push(Placed {
                slot: 0,
                source: Source::Own(0),
                len: 1,
                chunk: 0,
                offset: 0,
            });
        }

        if !words.is_empty() {
            let (chunk, offset) = self.put(list, heap_key, host, words)?;
            for p in starts.iter_mut() {
                if let Source::Own(start) = p.source {
                    (p.chunk, p.offset) = (chunk, offset + start as u64 * 4);
                }
            }
        }

        let mut target = starts
            .iter()
            .find(|p| matches!(p.source, Source::Own(_)))
            .unwrap_or(&starts[0])
            .chunk;
        for _ in 0..3 {
            let away: usize = starts
                .iter()
                .filter(|p| p.chunk != target)
                .map(|p| p.len)
                .sum();
            if away == 0 {
                break;
            }
            let (chunk, offset, to) = self.place(list, heap_key, host, away)?;
            let mut at = 0;
            for p in starts.iter_mut().filter(|p| p.chunk != target) {
                {
                    let from: &[u32] = match p.source {
                        Source::Table(table) => &self.built_ref(compute, table).words,
                        Source::Own(start) => &words[start..start + p.len],
                    };
                    // SAFETY: room for `away` words at `to`, of the list's

                    unsafe { std::ptr::copy_nonoverlapping(from.as_ptr(), to.add(at), p.len) };
                }
                (p.chunk, p.offset) = (chunk, offset + at as u64 * 4);
                if let Source::Table(table) = p.source {
                    let built = self.built_mut(compute, table);
                    (built.chunk, built.offset) = (p.chunk, p.offset);
                    crate::Graphics::TableFill::add(crate::Graphics::TableFill::N::Copied, 1);
                }
                at += p.len;
            }
            target = chunk;
        }

        let view = match self.list_views.get(&(heap_key, target)) {
            Some(&view) if starts.iter().all(|p| p.chunk == target) => view,
            _ => {
                once!("draw: dropped, a stage's table lists could not be put in one scratch chunk");
                return None;
            }
        };
        if !lone {
            made.extend(starts.iter().map(|p| (p.slot, (p.offset * 8) as u32)));
        }
        Some(host.gpu_handle(view))
    }

    
}
