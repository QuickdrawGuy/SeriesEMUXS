use super::*;

impl Host {
    pub(crate) fn copy_send(&self, number: u64, copies: &[CopyUp]) {
        let _zone = crate::Profiling::zone!("copy_send");
        if copies.is_empty() {
            return;
        }
        if copies.len() == 1 {
            self.send_copy_run(number, copies, &[0]);
            return;
        }
        let info = |i: usize| {
            let c = &copies[i];
            (
                c.to.as_raw() as usize,
                c.from.as_raw() as usize,
                c.at,
                c.offset,
                c.len,
                c.class as usize,
            )
        };
        let mut runs = crate::Graphics::CopyStream::prepare(copies.len(), info, || {
            let places: Vec<(usize, u64, u64)> = copies
                .iter()
                .map(|c| (c.to.as_raw() as usize, c.at, c.len))
                .collect();
            copy_runs(&places)
        });
        for k in 0..runs.len() {
            let Some((lease, list)) = self.copy_list() else {
                fail(format_args!("no list for the copy queue"));
            };
            let mut local = [0u64; 2 * COPY_CLASSES];
            // SAFETY: open copy command list; buffers remain alive for the frame.
            let sent = unsafe {
                crate::Graphics::SubmitZones::host(|| -> windows::core::Result<()> {
                    runs.emit(k, info, true, |i, len| {
                        let copy = &copies[i];
                        list.CopyBufferRegion(&copy.to, copy.at, &copy.from, copy.offset, len);
                        local[2 * copy.class as usize] += 1;
                        local[2 * copy.class as usize + 1] += len;
                    });
                    list.Close()?;
                    self.copy_queue.ExecuteCommandLists(&[Some(list.cast()?)]);
                    Ok(())
                })
            };
            if let Err(e) = sent {
                fail(format_args!(
                    "copies could not be sent on the copy queue ({e})"
                ));
            }
            keep_copy(number, (lease, list));
            for (slot, &delta) in COPY_COUNTS.iter().zip(&local) {
                if delta != 0 {
                    slot.fetch_add(delta, Ordering::Relaxed);
                }
            }
            COPY_COUNTS[COPY_LIST_COUNT].fetch_add(1, Ordering::Relaxed);
            COPIES_UNSIGNALLED.store(true, Ordering::Relaxed);
        }
    }

    #[inline]
    pub(in crate::Graphics::Host) fn signal_copies(&self) {
        if COPIES_UNSIGNALLED.load(Ordering::Relaxed)
            && COPIES_UNSIGNALLED.swap(false, Ordering::Relaxed)
        {
            let value = self.copy_sent.load(Ordering::Acquire) + 1;
            // SAFETY: our copy queue and its fence.
            if let Err(e) = unsafe { self.copy_queue.Signal(&self.copy_fence, value) } {
                fail(format_args!(
                    "the copy queue's fence could not be signalled ({e})"
                ));
            }
            self.copy_sent.store(value, Ordering::Release);
            COPY_COUNTS[COPY_SIGNAL_COUNT].fetch_add(1, Ordering::Relaxed);
        }
    }

    pub(in crate::Graphics::Host) fn behind_copies(&self, queue: usize) {
        self.signal_copies();
        let value = self.copy_sent.load(Ordering::Acquire);
        let mut waited = self.copy_waited.lock().unwrap_or_else(|e| e.into_inner());
        if value <= waited[queue] {
            return;
        }
        waited[queue] = value;
        COPY_WAITS[0].fetch_add(1, Ordering::Relaxed);
        // SAFETY: plain fence query.
        if unsafe { self.copy_fence.GetCompletedValue() } >= value {
            return;
        }
        // SAFETY: our queue and copy fence at an already-signalled value.
        if let Err(e) = unsafe { self.queues[queue].Wait(&self.copy_fence, value) } {
            fail(format_args!(
                "a host queue could not be told to wait for the copy queue ({e})"
            ));
        }
        COPY_WAITS[1].fetch_add(1, Ordering::Relaxed);
        crate::Graphics::CardZones::behind(queue, crate::Graphics::CardZones::WAIT_COPY);
    }

    #[allow(dead_code)]
    pub(in crate::Graphics::Host) fn pieces_send(&self, number: u64) {
        let _zone = crate::Profiling::zone!("pieces_send");
        let copies = crate::Graphics::Pieces::take();
        if copies.is_empty() {
            return;
        }
        crate::Graphics::Sparse::send(self);
        self.copies_behind_tiles();
        self.copies_behind_graphics();
        self.copy_send(number, &copies);
        self.signal_copies();
        crate::Graphics::Pieces::sent(&copies);

        for c in copies {
            retire(c.from);
            retire(c.to);
        }
    }

    pub(in crate::Graphics::Host) fn texture_send(&self, number: u64) {
        let _zone = crate::Profiling::zone!("texture_send");

        use crate::Graphics::SubmitZones::part;
        {
            let _p = part(0);
            self.mips_send(number);
        }
        if let Some(drained) = crate::Graphics::TextureEvents::take() {
            let _p = part(1);
            self.texture_drain(number, drained);
        }
        let _p = part(2);
        let due = crate::Graphics::TextureEvents::due();
        if !due.is_empty() {
            let began = std::time::Instant::now();
            for handle in due {
                crate::Graphics::Descriptor::mirror_now(handle);
                crate::Graphics::TextureEvents::tried(handle);
            }
            crate::Graphics::TextureEvents::flips_took(began.elapsed().as_micros() as u64);
        }
        drop(_p);

        let _p = part(3);
        for (handle, hosted) in crate::Graphics::TextureEvents::lingered(finished()) {
            if let Some(texture) = hosted.made()
                && crate::Graphics::Descriptor::unmake_shown(handle, texture)
            {
                crate::Graphics::SlotFree::nulled(
                    handle,
                    false,
                    || "a released texture of the registry".to_string(),
                    || "by the end of a linger".to_string(),
                );
                crate::Graphics::TextureEvents::nulled();
            }
        }
    }

    pub(in crate::Graphics::Host) fn texture_drain(
        &self,
        number: u64,
        drained: crate::Graphics::TextureEvents::Drained,
    ) {
        for (handle, hosted) in drained.unbind {
            crate::Graphics::TextureEvents::linger(handle, hosted, number);
        }
        if !drained.uploads.is_empty() {
            self.graphics_send(crate::Graphics::Queues::SEND_EVENT_TEXTURES, |_| false);
            let read = crate::Graphics::TextureEvents::shader_read();
            let Some((lease, list)) = self.small_list() else {
                fail(format_args!("no host list for the texture events' uploads"));
            };
            crate::Graphics::CardZones::layer(&list, true, "layer: texture uploads");

            let mut seen = FastSet::default();
            let mut textures = Vec::with_capacity(drained.uploads.len());
            let mut to_copy = Vec::new();
            let mut to_read = Vec::with_capacity(drained.uploads.len());

            for u in &drained.uploads {
                let h = &*u.hosted;
                if !seen.insert(std::ptr::from_ref(h) as usize) {
                    continue;
                }
                if let Some(texture) = h.texture(crate::Graphics::TextureEvents::Maker::Drain) {
                    if h.ready() {
                        to_copy.push(transition(texture, read, D3D12_RESOURCE_STATE_COPY_DEST));
                    }
                    to_read.push(transition(texture, D3D12_RESOURCE_STATE_COPY_DEST, read));
                    textures.push(h);
                }
            }

            // SAFETY: list's previous submission finished; live textures and upload buffers.
            let sent = unsafe {
                (|| -> windows::core::Result<()> {
                    if !to_copy.is_empty() {
                        list.ResourceBarrier(&to_copy);
                    }
                    for upload in &drained.uploads {
                        let Some((buffer, copies)) = upload.copies() else {
                            continue;
                        };
                        let Some(texture) = upload.hosted.made() else {
                            continue;
                        };
                        for (subresource, footprint) in copies {
                            let to = D3D12_TEXTURE_COPY_LOCATION {
                                pResource: std::mem::transmute_copy(texture),
                                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                                    SubresourceIndex: subresource,
                                },
                            };
                            let from = D3D12_TEXTURE_COPY_LOCATION {
                                pResource: std::mem::transmute_copy(buffer),
                                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                                    PlacedFootprint: footprint,
                                },
                            };
                            list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
                        }
                    }
                    if !to_read.is_empty() {
                        list.ResourceBarrier(&to_read);
                    }
                    crate::Graphics::CardZones::layer_close(&list);
                    crate::Graphics::SubmitZones::host(|| -> windows::core::Result<()> {
                        list.Close()?;
                        self.queues[crate::Graphics::Queues::GRAPHICS]
                            .ExecuteCommandLists(&[Some(list.cast()?)]);
                        Ok(())
                    })?;
                    Ok(())
                })()
            };
            if let Err(e) = sent {
                fail(format_args!(
                    "the texture events' uploads could not be sent ({e})"
                ));
            }
            for h in textures {
                h.set_sent(number);
            }
            keep_small(number, (lease, list), Vec::new());
            self.card_sent(crate::Graphics::Queues::GRAPHICS);
        }

        for upload in drained.uploads {
            if let Some(buffer) = upload.buffer() {
                retire(buffer);
            }
        }
        for handle in drained.mirrors {
            crate::Graphics::Descriptor::mirror_now(handle);
        }
    }

    pub(in crate::Graphics::Host) fn mips_send(&self, number: u64) {
        use crate::Graphics::Mips::Op;
        use crate::Graphics::TextureEvents::Hosted;

        crate::Graphics::Mips::submission();
        let ops = crate::Graphics::Mips::take();
        if ops.is_empty() {
            return;
        }
        let _zone = crate::Profiling::zone!("mips: the handles' copies");
        struct Seen {
            hosted: std::sync::Arc<Hosted>,
            texture: ID3D12Resource,
            state: D3D12_RESOURCE_STATES,
        }

        fn find(
            seen: &mut Vec<Seen>,
            index: &mut std::collections::HashMap<usize, usize>,
            hosted: &std::sync::Arc<Hosted>,
        ) -> Option<usize> {
            let key = std::sync::Arc::as_ptr(hosted) as usize;
            if let Some(&i) = index.get(&key) {
                return Some(i);
            }
            let texture = hosted
                .texture(crate::Graphics::TextureEvents::Maker::Drain)?
                .clone();
            let state = if hosted.ready() {
                hosted.rest()
            } else {
                D3D12_RESOURCE_STATE_COPY_DEST
            };
            let i = seen.len();
            seen.push(Seen {
                hosted: std::sync::Arc::clone(hosted),
                texture,
                state,
            });
            index.insert(key, i);
            Some(i)
        }
        #[inline]
        fn move_to(
            seen: &mut [Seen],
            i: usize,
            state: D3D12_RESOURCE_STATES,
            barriers: &mut Vec<D3D12_RESOURCE_BARRIER>,
        ) {
            if seen[i].state != state {
                barriers.push(transition(&seen[i].texture, seen[i].state, state));
                seen[i].state = state;
            }
        }

        self.graphics_send(crate::Graphics::Queues::SEND_MIP_HANDLES, |_| false);
        let Some((lease, list)) = self.small_list() else {
            fail(format_args!("no host list for the mip handles' copies"));
        };
        crate::Graphics::CardZones::layer(&list, true, "layer: mip handles' copies");
        let mut seen: Vec<Seen> = Vec::with_capacity(ops.len());
        let mut index: std::collections::HashMap<usize, usize> =
            std::collections::HashMap::with_capacity(ops.len());
        let mut shows = Vec::new();
        let mut buffers = Vec::new();
        // SAFETY: list's previous submission finished; live textures and upload buffers.
        let sent = unsafe {
            (|| -> windows::core::Result<()> {
                // Wave-batched resolution: group consecutive compatible ops so all
                // state transitions for a wave flush in a single ResourceBarrier call.
                let mut barriers = Vec::with_capacity(ops.len().min(64));
                enum WaveOp<'a> {
                    Upload {
                        dst: usize,
                        buffer: &'a ID3D12Resource,
                        copies: &'a [(u32, D3D12_PLACED_SUBRESOURCE_FOOTPRINT)],
                    },
                    Copy {
                        src: usize,
                        dst: usize,
                        subresources: &'a [(u32, u32)],
                    },
                }
                let mut wave: Vec<WaveOp<'_>> = Vec::with_capacity(ops.len().min(64));
                let flush_wave = |list: &ID3D12GraphicsCommandList,
                                  seen: &[Seen],
                                  barriers: &mut Vec<D3D12_RESOURCE_BARRIER>,
                                  wave: &mut Vec<WaveOp<'_>>| {
                    if !barriers.is_empty() {
                        list.ResourceBarrier(barriers);
                        barriers.clear();
                    }
                    for w in wave.drain(..) {
                        match w {
                            WaveOp::Upload {
                                dst,
                                buffer,
                                copies,
                            } => {
                                for &(subresource, footprint) in copies {
                                    let to = D3D12_TEXTURE_COPY_LOCATION {
                                        pResource: std::mem::transmute_copy(&seen[dst].texture),
                                        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                                        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                                            SubresourceIndex: subresource,
                                        },
                                    };
                                    let from = D3D12_TEXTURE_COPY_LOCATION {
                                        pResource: std::mem::transmute_copy(buffer),
                                        Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                                        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                                            PlacedFootprint: footprint,
                                        },
                                    };
                                    list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
                                }
                            }
                            WaveOp::Copy {
                                src,
                                dst,
                                subresources,
                            } => {
                                for &(source, destination) in subresources {
                                    let to = D3D12_TEXTURE_COPY_LOCATION {
                                        pResource: std::mem::transmute_copy(&seen[dst].texture),
                                        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                                        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                                            SubresourceIndex: destination,
                                        },
                                    };
                                    let from = D3D12_TEXTURE_COPY_LOCATION {
                                        pResource: std::mem::transmute_copy(&seen[src].texture),
                                        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                                        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                                            SubresourceIndex: source,
                                        },
                                    };
                                    list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
                                }
                            }
                        }
                    }
                };

                // Track per-wave desired state per texture to detect read-after-write hazards.
                let mut wave_state: Vec<Option<D3D12_RESOURCE_STATES>> = Vec::with_capacity(ops.len());
                for op in &ops {
                    match op {
                        Op::Upload {
                            into,
                            buffer,
                            copies,
                        } => {
                            buffers.push(buffer.clone());
                            let Some(i) = find(&mut seen, &mut index, into) else {
                                continue;
                            };
                            if wave_state.len() <= i {
                                wave_state.resize(i + 1, None);
                            }
                            if let Some(prev) = wave_state[i]
                                && prev != D3D12_RESOURCE_STATE_COPY_DEST
                            {
                                flush_wave(&list, &seen, &mut barriers, &mut wave);
                                wave_state.fill(None);
                            }
                            move_to(&mut seen, i, D3D12_RESOURCE_STATE_COPY_DEST, &mut barriers);
                            wave_state[i] = Some(D3D12_RESOURCE_STATE_COPY_DEST);
                            wave.push(WaveOp::Upload {
                                dst: i,
                                buffer,
                                copies,
                            });
                        }
                        Op::Copy {
                            from,
                            into,
                            subresources,
                        } => {
                            let (Some(f), Some(i)) = (
                                find(&mut seen, &mut index, from),
                                find(&mut seen, &mut index, into),
                            ) else {
                                continue;
                            };
                            let max_idx = f.max(i);
                            if wave_state.len() <= max_idx {
                                wave_state.resize(max_idx + 1, None);
                            }
                            let conflict = matches!(wave_state[f], Some(s) if s != D3D12_RESOURCE_STATE_COPY_SOURCE)
                                || matches!(wave_state[i], Some(s) if s != D3D12_RESOURCE_STATE_COPY_DEST);
                            if conflict {
                                flush_wave(&list, &seen, &mut barriers, &mut wave);
                                wave_state.fill(None);
                            }
                            move_to(&mut seen, f, D3D12_RESOURCE_STATE_COPY_SOURCE, &mut barriers);
                            move_to(&mut seen, i, D3D12_RESOURCE_STATE_COPY_DEST, &mut barriers);
                            wave_state[f] = Some(D3D12_RESOURCE_STATE_COPY_SOURCE);
                            wave_state[i] = Some(D3D12_RESOURCE_STATE_COPY_DEST);
                            wave.push(WaveOp::Copy {
                                src: f,
                                dst: i,
                                subresources,
                            });
                        }
                        Op::Shows { handle, hosted } => {
                            let _ = find(&mut seen, &mut index, hosted);
                            shows.push((*handle, std::sync::Arc::clone(hosted)));
                        }
                    }
                }
                flush_wave(&list, &seen, &mut barriers, &mut wave);
                for i in 0..seen.len() {
                    let rest = seen[i].hosted.rest();
                    move_to(&mut seen, i, rest, &mut barriers);
                }
                if !barriers.is_empty() {
                    list.ResourceBarrier(&barriers);
                }
                crate::Graphics::CardZones::layer_close(&list);
                crate::Graphics::SubmitZones::host(|| -> windows::core::Result<()> {
                    list.Close()?;
                    self.queues[crate::Graphics::Queues::GRAPHICS]
                        .ExecuteCommandLists(&[Some(list.cast()?)]);
                    Ok(())
                })?;
                Ok(())
            })()
        };
        if let Err(e) = sent {
            fail(format_args!(
                "the mip handles' copies could not be sent ({e})"
            ));
        }
        for s in &seen {
            s.hosted.drained();
        }
        for (handle, hosted) in &shows {
            hosted.set_sent(number);
            crate::Graphics::TextureEvents::handle_sent(*handle, hosted);
            crate::Graphics::Mips::sent(*handle);
        }
        keep_small(number, (lease, list), Vec::new());
        self.card_sent(crate::Graphics::Queues::GRAPHICS);

        for buffer in buffers {
            retire(buffer);
        }
        drop(seen);
        drop(ops);
        for (handle, _) in shows {
            let slots = crate::Graphics::TextureEvents::slots_showing(handle);
            crate::Graphics::Mips::remade(slots.len() as u64);
            for slot in slots {
                crate::Graphics::Descriptor::remake(
                    slot,
                    crate::Graphics::Descriptor::Host::By::Drain,
                );
            }
        }
    }

    pub(in crate::Graphics::Host) fn object_send(&self, number: u64) {
        let _zone = crate::Profiling::zone!("object_send");
        let uploads = crate::Graphics::TextureEvents::take_objects();
        if uploads.is_empty() {
            return;
        }
        self.graphics_send(crate::Graphics::Queues::SEND_OBJECT_TEXTURES, |t| {
            uploads.iter().any(|u| {
                t.textures
                    .contains_key(&(std::sync::Arc::as_ptr(&u.host) as usize))
            })
        });

        let mut seen = FastSet::default();
        let mut to_copy = Vec::with_capacity(uploads.len());
        let mut back = Vec::with_capacity(uploads.len());
        for u in &uploads {
            if !seen.insert(std::sync::Arc::as_ptr(&u.host) as usize) {
                continue;
            }
            let (there, from) = crate::Graphics::Barriers::bracket(
                &u.host,
                crate::Graphics::Barriers::ACCESS_COPY_DEST,
            );
            to_copy.extend(there);
            back.extend(from);
        }
        let Some((lease, list)) = self.small_list() else {
            fail(format_args!(
                "no host list for the texture events' uploads into texture objects"
            ));
        };
        crate::Graphics::CardZones::layer(&list, true, "layer: uploads into texture objects");
        // SAFETY: list's previous submission finished; live textures and upload buffers.
        let sent = unsafe {
            (|| -> windows::core::Result<()> {
                crate::Graphics::Barriers::record_textures(&list, &to_copy);
                for u in &uploads {
                    for &(subresource, footprint) in &u.copies {
                        let to = D3D12_TEXTURE_COPY_LOCATION {
                            pResource: std::mem::transmute_copy(&u.host.texture),
                            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                                SubresourceIndex: subresource,
                            },
                        };
                        let from = D3D12_TEXTURE_COPY_LOCATION {
                            pResource: std::mem::transmute_copy(&u.buffer),
                            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                                PlacedFootprint: footprint,
                            },
                        };
                        list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
                    }
                }
                crate::Graphics::Barriers::record_textures(&list, &back);
                crate::Graphics::CardZones::layer_close(&list);
                crate::Graphics::SubmitZones::host(|| -> windows::core::Result<()> {
                    list.Close()?;
                    self.queues[crate::Graphics::Queues::GRAPHICS]
                        .ExecuteCommandLists(&[Some(list.cast()?)]);
                    Ok(())
                })?;
                Ok(())
            })()
        };
        if let Err(e) = sent {
            fail(format_args!(
                "the texture events' uploads into texture objects could not be sent ({e})"
            ));
        }
        keep_small(number, (lease, list), Vec::new());
        self.card_sent(crate::Graphics::Queues::GRAPHICS);

        for u in uploads {
            retire(u.buffer);
            retire(u.host);
        }
    }

    pub(in crate::Graphics::Host) fn card_sent(&self, queue: usize) {
        let Some(clock) = self.card_clock() else {
            return;
        };
        let _host = crate::Graphics::SubmitZones::within(crate::Graphics::SubmitZones::Kind::Host);
        let mut state = clock.state.lock().unwrap_or_else(|e| e.into_inner());
        state.sent[queue] += 1;
        // SAFETY: our queue and its clock fence.
        let _ = unsafe { self.queues[queue].Signal(&clock.fences[queue], state.sent[queue]) };
        if state.idle[queue].take().is_some() {
            if let Some((since, worked_then)) = state.none.take() {
                CARD_CLOCK_US[0].fetch_add(since.elapsed().as_micros() as u64, Ordering::Relaxed);
                CARD_CLOCK_US[1]
                    .fetch_add(worked().saturating_sub(worked_then), Ordering::Relaxed);
            }
            clock_both(&mut state);
        }
        drop(state);
        clock.sent[queue].notify_one();
    }
}
