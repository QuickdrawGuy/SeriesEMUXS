use super::*;

#[inline(always)]
unsafe fn copy_loc_subresource(
    resource: &ID3D12Resource,
    subresource: u32,
) -> D3D12_TEXTURE_COPY_LOCATION
{
    D3D12_TEXTURE_COPY_LOCATION {
        pResource: unsafe { std::mem::transmute_copy(resource) },
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
            SubresourceIndex: subresource,
        },
    }
}

#[inline(always)]
unsafe fn copy_loc_footprint(
    resource: &ID3D12Resource,
    footprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
) -> D3D12_TEXTURE_COPY_LOCATION
{
    D3D12_TEXTURE_COPY_LOCATION {
        pResource: unsafe { std::mem::transmute_copy(resource) },
        Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
            PlacedFootprint: footprint,
        },
    }
}

impl Host
{
    pub(crate) fn copy_send(&self, number: u64, copies: &[CopyUp])
    {
        let _zone = crate::Profiling::zone!("copy_send");
        if copies.is_empty()
        {
            return;
        }
        if copies.len() == 1
        {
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

        for k in 0..runs.len()
        {
            let Some((lease, list)) = self.copy_list() else
            {
                fail(format_args!("no list for the copy queue"));
            };
            let mut local = [0u64; 2 * COPY_CLASSES];
            let sent = unsafe {
                crate::Graphics::SubmitZones::host(|| -> windows::core::Result<()> {
                    runs.emit(k, info, true, |i, len| {
                        let copy = &copies[i];
                        list.CopyBufferRegion(&copy.to, copy.at, &copy.from, copy.offset, len);
                        let base = 2 * copy.class as usize;
                        local[base] += 1;
                        local[base + 1] += len;
                    });
                    list.Close()?;
                    self.copy_queue.ExecuteCommandLists(&[Some(list.cast()?)]);
                    Ok(())
                })
            };
            if let Err(e) = sent
            {
                fail(format_args!(
                    "copies could not be sent on the copy queue ({e})"
                ));
            }
            keep_copy(number, (lease, list));
            for (slot, &delta) in COPY_COUNTS.iter().zip(&local)
            {
                if delta != 0
                {
                    slot.fetch_add(delta, Ordering::Relaxed);
                }
            }
            COPY_COUNTS[COPY_LIST_COUNT].fetch_add(1, Ordering::Relaxed);
            COPIES_UNSIGNALLED.store(true, Ordering::Relaxed);
        }
    }

    #[inline]
    pub(in crate::Graphics::Host) fn signal_copies(&self)
    {
        if COPIES_UNSIGNALLED.load(Ordering::Relaxed)
            && COPIES_UNSIGNALLED.swap(false, Ordering::Relaxed)
        {
            let value = self.copy_sent.load(Ordering::Acquire) + 1;
            if let Err(e) = unsafe { self.copy_queue.Signal(&self.copy_fence, value) }
            {
                fail(format_args!(
                    "the copy queue's fence could not be signalled ({e})"
                ));
            }
            self.copy_sent.store(value, Ordering::Release);
            COPY_COUNTS[COPY_SIGNAL_COUNT].fetch_add(1, Ordering::Relaxed);
        }
    }

    pub(in crate::Graphics::Host) fn behind_copies(&self, queue: usize)
    {
        self.signal_copies();
        let value = self.copy_sent.load(Ordering::Acquire);
        let mut waited = self.copy_waited.lock().unwrap_or_else(|e| e.into_inner());
        if value <= waited[queue]
        {
            return;
        }
        waited[queue] = value;
        COPY_WAITS[0].fetch_add(1, Ordering::Relaxed);
        if unsafe { self.copy_fence.GetCompletedValue() } >= value
        {
            return;
        }
        if let Err(e) = unsafe { self.queues[queue].Wait(&self.copy_fence, value) }
        {
            fail(format_args!(
                "a host queue could not be told to wait for the copy queue ({e})"
            ));
        }
        COPY_WAITS[1].fetch_add(1, Ordering::Relaxed);
        crate::Graphics::CardZones::behind(queue, crate::Graphics::CardZones::WAIT_COPY);
    }

    #[allow(dead_code)]
    pub(in crate::Graphics::Host) fn pieces_send(&self, number: u64)
    {
        let _zone = crate::Profiling::zone!("pieces_send");
        let copies = crate::Graphics::Pieces::take();
        if copies.is_empty()
        {
            return;
        }
        crate::Graphics::Sparse::send(self);
        self.copies_behind_tiles();
        self.copies_behind_graphics();
        self.copy_send(number, &copies);
        self.signal_copies();
        crate::Graphics::Pieces::sent(&copies);

        for c in copies
        {
            retire(c.from);
            retire(c.to);
        }
    }

    pub(in crate::Graphics::Host) fn texture_send(&self, number: u64)
    {
        let _zone = crate::Profiling::zone!("texture_send");
        use crate::Graphics::SubmitZones::part;

        {
            let _p = part(0);
            self.mips_send(number);
        }
        if let Some(drained) = crate::Graphics::TextureEvents::take()
        {
            let _p = part(1);
            self.texture_drain(number, drained);
        }
        {
            let _p = part(2);
            let due = crate::Graphics::TextureEvents::due();
            if !due.is_empty()
            {
                let began = std::time::Instant::now();
                for handle in due
                {
                    crate::Graphics::Descriptor::mirror_now(handle);
                    crate::Graphics::TextureEvents::tried(handle);
                }
                crate::Graphics::TextureEvents::flips_took(began.elapsed().as_micros() as u64);
            }
        }
        {
            let _p = part(3);
            for (handle, hosted) in crate::Graphics::TextureEvents::lingered(finished())
            {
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
    }

    pub(in crate::Graphics::Host) fn texture_drain(
        &self,
        number: u64,
        drained: crate::Graphics::TextureEvents::Drained,
    )
    {
        for (handle, hosted) in drained.unbind
        {
            crate::Graphics::TextureEvents::linger(handle, hosted, number);
        }

        if !drained.uploads.is_empty()
        {
            self.graphics_send(crate::Graphics::Queues::SEND_EVENT_TEXTURES, |_| false);
            let read = crate::Graphics::TextureEvents::shader_read();
            let Some((lease, list)) = self.small_list() else
            {
                fail(format_args!("no host list for the texture events' uploads"));
            };
            crate::Graphics::CardZones::layer(&list, true, "layer: texture uploads");

            let mut seen = FastSet::default();
            let mut textures = Vec::with_capacity(drained.uploads.len());
            let mut toCopy = Vec::new();
            let mut toRead = Vec::with_capacity(drained.uploads.len());

            for u in &drained.uploads
            {
                let h = &*u.hosted;
                if !seen.insert(std::ptr::from_ref(h) as usize)
                {
                    continue;
                }
                if let Some(texture) = h.texture(crate::Graphics::TextureEvents::Maker::Drain)
                {
                    if h.ready()
                    {
                        toCopy.push(transition(texture, read, D3D12_RESOURCE_STATE_COPY_DEST));
                    }
                    toRead.push(transition(texture, D3D12_RESOURCE_STATE_COPY_DEST, read));
                    textures.push(h);
                }
            }

            let sent = unsafe {
                (|| -> windows::core::Result<()> {
                    if !toCopy.is_empty()
                    {
                        list.ResourceBarrier(&toCopy);
                    }
                    for upload in &drained.uploads
                    {
                        let Some((buffer, copies)) = upload.copies() else
                        {
                            continue;
                        };
                        let Some(texture) = upload.hosted.made() else
                        {
                            continue;
                        };
                        for (subresource, footprint) in copies
                        {
                            let to = copy_loc_subresource(texture, subresource);
                            let from = copy_loc_footprint(buffer, footprint);
                            list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
                        }
                    }
                    if !toRead.is_empty()
                    {
                        list.ResourceBarrier(&toRead);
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
            if let Err(e) = sent
            {
                fail(format_args!(
                    "the texture events' uploads could not be sent ({e})"
                ));
            }
            for h in textures
            {
                h.set_sent(number);
            }
            keep_small(number, (lease, list), Vec::new());
            self.card_sent(crate::Graphics::Queues::GRAPHICS);
        }

        for upload in drained.uploads
        {
            if let Some(buffer) = upload.buffer()
            {
                retire(buffer);
            }
        }
        for handle in drained.mirrors
        {
            crate::Graphics::Descriptor::mirror_now(handle);
        }
    }

    pub(in crate::Graphics::Host) fn mips_send(&self, number: u64)
    {
        use crate::Graphics::Mips::Op;
        use crate::Graphics::TextureEvents::Hosted;

        crate::Graphics::Mips::submission();
        let ops = crate::Graphics::Mips::take();
        if ops.is_empty()
        {
            return;
        }
        let _zone = crate::Profiling::zone!("mips: the handles' copies");

        struct Seen<'a>
        {
            hosted: &'a std::sync::Arc<Hosted>,
            texture: &'a ID3D12Resource,
            state: D3D12_RESOURCE_STATES,
        }

        fn find<'a>(
            seen: &mut Vec<Seen<'a>>,
            index: &mut std::collections::HashMap<usize, usize>,
            hosted: &'a std::sync::Arc<Hosted>,
        ) -> Option<usize>
        {
            let key = std::sync::Arc::as_ptr(hosted) as usize;
            if let Some(&i) = index.get(&key)
            {
                return Some(i);
            }
            let texture = hosted.texture(crate::Graphics::TextureEvents::Maker::Drain)?;
            let state = if hosted.ready()
            {
                hosted.rest()
            }
            else
            {
                D3D12_RESOURCE_STATE_COPY_DEST
            };
            let i = seen.len();
            seen.push(Seen { hosted, texture, state });
            index.insert(key, i);
            Some(i)
        }

        #[inline]
        fn move_to(
            seen: &mut [Seen<'_>],
            i: usize,
            state: D3D12_RESOURCE_STATES,
            barriers: &mut Vec<D3D12_RESOURCE_BARRIER>,
        )
        {
            if seen[i].state != state
            {
                barriers.push(transition(seen[i].texture, seen[i].state, state));
                seen[i].state = state;
            }
        }

        self.graphics_send(crate::Graphics::Queues::SEND_MIP_HANDLES, |_| false);
        let Some((lease, list)) = self.small_list() else
        {
            fail(format_args!("no host list for the mip handles' copies"));
        };
        crate::Graphics::CardZones::layer(&list, true, "layer: mip handles' copies");

        let mut showHandles = Vec::new();
        {
            let mut seen: Vec<Seen<'_>> = Vec::with_capacity(ops.len());
            let mut index: std::collections::HashMap<usize, usize> =
                std::collections::HashMap::with_capacity(ops.len());
            let mut shows: Vec<(u64, &std::sync::Arc<Hosted>)> = Vec::new();

            let sent = unsafe {
                (|| -> windows::core::Result<()> {
                    let mut barriers = Vec::with_capacity(ops.len().min(64));
                    enum WaveOp<'a>
                    {
                        Upload
                        {
                            dst: usize,
                            buffer: &'a ID3D12Resource,
                            copies: &'a [(u32, D3D12_PLACED_SUBRESOURCE_FOOTPRINT)],
                        },
                        Copy
                        {
                            src: usize,
                            dst: usize,
                            subresources: &'a [(u32, u32)],
                        },
                    }

                    let mut wave: Vec<WaveOp<'_>> = Vec::with_capacity(ops.len().min(64));
                    let flushWave = |list: &ID3D12GraphicsCommandList,
                                     seen: &[Seen<'_>],
                                     barriers: &mut Vec<D3D12_RESOURCE_BARRIER>,
                                     wave: &mut Vec<WaveOp<'_>>| {
                        if !barriers.is_empty()
                        {
                            list.ResourceBarrier(barriers);
                            barriers.clear();
                        }
                        for w in wave.drain(..)
                        {
                            match w
                            {
                                WaveOp::Upload { dst, buffer, copies } =>
                                {
                                    let dstTex = seen[dst].texture;
                                    for &(subresource, footprint) in copies
                                    {
                                        let to = copy_loc_subresource(dstTex, subresource);
                                        let from = copy_loc_footprint(buffer, footprint);
                                        list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
                                    }
                                }
                                WaveOp::Copy { src, dst, subresources } =>
                                {
                                    let dstTex = seen[dst].texture;
                                    let srcTex = seen[src].texture;
                                    for &(source, destination) in subresources
                                    {
                                        let to = copy_loc_subresource(dstTex, destination);
                                        let from = copy_loc_subresource(srcTex, source);
                                        list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
                                    }
                                }
                            }
                        }
                    };

                    let mut waveState: Vec<Option<D3D12_RESOURCE_STATES>> =
                        Vec::with_capacity(ops.len());
                    for op in &ops
                    {
                        match op
                        {
                            Op::Upload { into, buffer, copies } =>
                            {
                                let Some(i) = find(&mut seen, &mut index, into) else
                                {
                                    continue;
                                };
                                if waveState.len() <= i
                                {
                                    waveState.resize(i + 1, None);
                                }
                                if let Some(prev) = waveState[i]
                                    && prev != D3D12_RESOURCE_STATE_COPY_DEST
                                {
                                    flushWave(&list, &seen, &mut barriers, &mut wave);
                                    waveState.fill(None);
                                }
                                move_to(&mut seen, i, D3D12_RESOURCE_STATE_COPY_DEST, &mut barriers);
                                waveState[i] = Some(D3D12_RESOURCE_STATE_COPY_DEST);
                                wave.push(WaveOp::Upload { dst: i, buffer, copies });
                            }
                            Op::Copy { from, into, subresources } =>
                            {
                                let (Some(f), Some(i)) = (
                                    find(&mut seen, &mut index, from),
                                    find(&mut seen, &mut index, into),
                                )
                                else
                                {
                                    continue;
                                };
                                let maxIdx = f.max(i);
                                if waveState.len() <= maxIdx
                                {
                                    waveState.resize(maxIdx + 1, None);
                                }
                                let conflict = matches!(waveState[f], Some(s) if s != D3D12_RESOURCE_STATE_COPY_SOURCE)
                                    || matches!(waveState[i], Some(s) if s != D3D12_RESOURCE_STATE_COPY_DEST);
                                if conflict
                                {
                                    flushWave(&list, &seen, &mut barriers, &mut wave);
                                    waveState.fill(None);
                                }
                                move_to(
                                    &mut seen,
                                    f,
                                    D3D12_RESOURCE_STATE_COPY_SOURCE,
                                    &mut barriers,
                                );
                                move_to(
                                    &mut seen,
                                    i,
                                    D3D12_RESOURCE_STATE_COPY_DEST,
                                    &mut barriers,
                                );
                                waveState[f] = Some(D3D12_RESOURCE_STATE_COPY_SOURCE);
                                waveState[i] = Some(D3D12_RESOURCE_STATE_COPY_DEST);
                                wave.push(WaveOp::Copy {
                                    src: f,
                                    dst: i,
                                    subresources,
                                });
                            }
                            Op::Shows { handle, hosted } =>
                            {
                                let _ = find(&mut seen, &mut index, hosted);
                                shows.push((*handle, hosted));
                            }
                        }
                    }

                    flushWave(&list, &seen, &mut barriers, &mut wave);
                    for i in 0..seen.len()
                    {
                        let rest = seen[i].hosted.rest();
                        move_to(&mut seen, i, rest, &mut barriers);
                    }
                    if !barriers.is_empty()
                    {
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
            if let Err(e) = sent
            {
                fail(format_args!(
                    "the mip handles' copies could not be sent ({e})"
                ));
            }

            for s in &seen
            {
                s.hosted.drained();
            }
            showHandles.reserve(shows.len());
            for (handle, hosted) in shows
            {
                hosted.set_sent(number);
                crate::Graphics::TextureEvents::handle_sent(handle, hosted);
                crate::Graphics::Mips::sent(handle);
                showHandles.push(handle);
            }
        }

        keep_small(number, (lease, list), Vec::new());
        self.card_sent(crate::Graphics::Queues::GRAPHICS);

        for op in ops
        {
            if let Op::Upload { buffer, .. } = op
            {
                retire(buffer);
            }
        }

        let mut totalRemade = 0u64;
        for handle in showHandles
        {
            let slots = crate::Graphics::TextureEvents::slots_showing(handle);
            totalRemade += slots.len() as u64;
            for slot in slots
            {
                crate::Graphics::Descriptor::remake(
                    slot,
                    crate::Graphics::Descriptor::Host::By::Drain,
                );
            }
        }
        if totalRemade > 0
        {
            crate::Graphics::Mips::remade(totalRemade);
        }
    }

    pub(in crate::Graphics::Host) fn object_send(&self, number: u64)
    {
        let _zone = crate::Profiling::zone!("object_send");
        let uploads = crate::Graphics::TextureEvents::take_objects();
        if uploads.is_empty()
        {
            return;
        }
        self.graphics_send(crate::Graphics::Queues::SEND_OBJECT_TEXTURES, |t| {
            uploads.iter().any(|u| {
                t.textures
                    .contains_key(&(std::sync::Arc::as_ptr(&u.host) as usize))
            })
        });

        let mut seen = FastSet::default();
        let mut toCopy = Vec::with_capacity(uploads.len());
        let mut back = Vec::with_capacity(uploads.len());
        for u in &uploads
        {
            if !seen.insert(std::sync::Arc::as_ptr(&u.host) as usize)
            {
                continue;
            }
            let (there, from) = crate::Graphics::Barriers::bracket(
                &u.host,
                crate::Graphics::Barriers::ACCESS_COPY_DEST,
            );
            toCopy.extend(there);
            back.extend(from);
        }

        let Some((lease, list)) = self.small_list() else
        {
            fail(format_args!(
                "no host list for the texture events' uploads into texture objects"
            ));
        };
        crate::Graphics::CardZones::layer(&list, true, "layer: uploads into texture objects");

        let sent = unsafe {
            (|| -> windows::core::Result<()> {
                crate::Graphics::Barriers::record_textures(&list, &toCopy);
                for u in &uploads
                {
                    for &(subresource, footprint) in &u.copies
                    {
                        let to = copy_loc_subresource(&u.host.texture, subresource);
                        let from = copy_loc_footprint(&u.buffer, footprint);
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
        if let Err(e) = sent
        {
            fail(format_args!(
                "the texture events' uploads into texture objects could not be sent ({e})"
            ));
        }

        keep_small(number, (lease, list), Vec::new());
        self.card_sent(crate::Graphics::Queues::GRAPHICS);

        for u in uploads
        {
            retire(u.buffer);
            retire(u.host);
        }
    }

    pub(in crate::Graphics::Host) fn card_sent(&self, queue: usize)
    {
        let Some(clock) = self.card_clock() else
        {
            return;
        };
        let _host = crate::Graphics::SubmitZones::within(crate::Graphics::SubmitZones::Kind::Host);
        let mut state = clock.state.lock().unwrap_or_else(|e| e.into_inner());
        state.sent[queue] += 1;
        let _ = unsafe { self.queues[queue].Signal(&clock.fences[queue], state.sent[queue]) };
        if state.idle[queue].take().is_some()
        {
            if let Some((since, workedThen)) = state.none.take()
            {
                CARD_CLOCK_US[0].fetch_add(since.elapsed().as_micros() as u64, Ordering::Relaxed);
                CARD_CLOCK_US[1]
                    .fetch_add(worked().saturating_sub(workedThen), Ordering::Relaxed);
            }
            clock_both(&mut state);
        }
        drop(state);
        clock.sent[queue].notify_one();
    }
}
