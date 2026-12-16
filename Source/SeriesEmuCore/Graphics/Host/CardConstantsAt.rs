use super::*;

impl HostList {
pub(crate) fn card_constants_at(
        &self,
        shadow: &crate::Graphics::Shadow::Shadow,
        address: u64,
        len: u64,
    ) -> Option<(ID3D12Resource, u64)> {
        const SIZE: u64 = 1 << 20;
        let host = host()?;
        let offset = shadow.offset_in(address)?;
        if len == 0 || shadow.left(address) < len {
            return None;
        }
        let room = len.next_multiple_of(256);
        let mut c = self
            .card_constants
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if c.is_none() {
            let buffer = host.uav_buffer(Pool::Bind, SIZE)?;
            name(&buffer, || "list constants on the card".into());
            *c = Some((buffer, 0, false));
        }
        let (buffer, used, readable) = c.as_mut()?;
        let buffer: &ID3D12Resource = buffer;
        if *used + room > SIZE {
            return None;
        }
        let at = *used;
        *used += room;

        let constants = D3D12_RESOURCE_STATE_VERTEX_AND_CONSTANT_BUFFER
            | D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE
            | D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE;
        // SAFETY: an open list; both buffers are live and the ranges inside

        unsafe {
            if *readable {
                self.list.ResourceBarrier(&[transition(
                    buffer,
                    constants,
                    D3D12_RESOURCE_STATE_COPY_DEST,
                )]);
            }

            self.list.ResourceBarrier(&[D3D12_RESOURCE_BARRIER {
                Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
                ..Default::default()
            }]);
            self.list
                .CopyBufferRegion(buffer, at, &shadow.buffer, offset, len);
            self.list.ResourceBarrier(&[transition(
                buffer,
                D3D12_RESOURCE_STATE_COPY_DEST,
                constants,
            )]);
            *readable = true;
            self.card_reads
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push((
                    std::ptr::from_ref(shadow) as usize,
                    address as usize,
                    (address + len) as usize,
                ));
            Some((buffer.clone(), at))
        }
    }

    pub(in crate::Graphics::Host) fn copy_on_card(
        &self,
        source: &std::sync::Arc<crate::Graphics::Shadow::Shadow>,
        dest: &std::sync::Arc<crate::Graphics::Shadow::Shadow>,
        dst: usize,
        src: usize,
        len: usize,
        batch: &mut Batch,
    ) {
        let (Some(from), Some(to)) = (source.offset_in(src as u64), dest.offset_in(dst as u64))
        else {
            return;
        };

        batch.add(source, src, len, Ask::sized(Who::Fill, len as u64));

        batch.add(dest, dst, len, Ask::sized(Who::Fill, len as u64));
        batch.flush_one(dest);
        {
            let _phase = crate::Graphics::VmCalls::enter(crate::Graphics::VmCalls::Phase::Declare);
            dest.writing(dst, len);
        }
        self.card_declared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((dest.clone(), dst, len));
        CARD_COPIES.with(|c| {
            c.borrow_mut().push(CardCopy {
                src: source.clone(),
                from,
                dst: dest.clone(),
                to,
                len: len as u64,
            })
        });
    }

    pub(in crate::Graphics::Host) fn fill_chunk(&self, dst: usize, len: usize) -> Option<(ID3D12Resource, u64)> {
        let s = self.scratch.lock().unwrap_or_else(|e| e.into_inner());
        s.chunks
            .iter()
            .find(|(c, size)| c.card && c.data <= dst && dst + len <= c.data + *size as usize)
            .map(|(c, _)| (c.buffer.clone(), (dst - c.data) as u64))
    }

    pub(crate) fn defer_fill(&self, dst: *mut u8, src: *const u8, len: usize, from: StepFrom) {
        let src =
            crate::Graphics::Pieces::readable(src as u64, len as u64, crate::Graphics::Pieces::Reader::Fill)
                as *const u8;
        let mut deferred = self.deferred();
        if deferred
            .at_close
            .hold(dst as usize, src as usize, len, from)
        {
            return;
        }
        deferred
            .copies
            .push(Step::Fill(dst as usize, src as usize, len, from));
    }



    pub(crate) fn defer_refresh(
        &self,
        shadow: &std::sync::Arc<crate::Graphics::Shadow::Shadow>,
        address: usize,
        len: usize,
        ask: Ask,
    ) {
        let mut deferred = self.deferred();
        let key = (std::sync::Arc::as_ptr(shadow) as usize, address, len);
        if deferred.refreshed.insert(key) {
            deferred
                .copies
                .push(Step::Refresh(shadow.clone(), address, len, ask));
        }
    }

    pub(crate) fn defer_exact(
        &self,
        shadow: &std::sync::Arc<crate::Graphics::Shadow::Shadow>,
        address: usize,
        len: usize,
        ask: Ask,
    ) {
        let mut deferred = self.deferred();

        let key = (
            std::sync::Arc::as_ptr(shadow) as usize,
            address,
            len | 1 << 63,
        );
        if deferred.refreshed.insert(key) {
            deferred
                .copies
                .push(Step::Exact(shadow.clone(), address, len, ask));
        }
    }

    pub(crate) fn defer_gpu_write(
        &self,
        shadow: &std::sync::Arc<crate::Graphics::Shadow::Shadow>,
        address: usize,
        len: usize,
    ) {
        self.deferred()
            .copies
            .push(Step::GpuWrite(shadow.clone(), address, len));
    }

    pub(crate) fn defer_read_back(
        &self,
        buffer: ID3D12Resource,
        dst: *mut u8,
        [row, rows, pitch]: [usize; 3],
    ) {
        self.deferred()
            .backs
            .push((buffer, dst as usize, [row, rows, pitch]));
    }

    pub(crate) fn wrote(&self) -> Vec<(usize, std::sync::Arc<crate::Graphics::Resource::HostTexture>)> {
        self.deferred()
            .wrote
            .iter()
            .map(|(&k, c)| (k, c.clone()))
            .collect()
    }

    pub(crate) fn record_behind(
        &self,
        record: impl FnOnce(&ID3D12GraphicsCommandList),
    ) -> Option<ID3D12CommandList> {
        let list = self
            .behind
            .get_or_init(|| host().and_then(|h| h.prelude_list()))
            .as_ref()?;
        // SAFETY: as above; the caller records commands on live objects.
        let recorded = unsafe {
            self.open_side(LEASE_BEHIND, list).and_then(|()| {
                crate::Graphics::CardZones::layer(list, false, "layer: copies back behind the lists");
                record(list);
                crate::Graphics::CardZones::layer_close(list);
                list.Close()
            })
        };
        if let Err(e) = recorded {
            fail(format_args!(
                "a host list of texture copies back did not record ({e})"
            ));
        }
        self.closed_side(LEASE_BEHIND);
        list.cast().ok()
    }

    pub(crate) fn defer_texture_backs(&self, backs: Vec<crate::Graphics::CopyBack::Back>) {
        self.deferred().texture_backs.extend(backs);
    }

    pub(crate) fn note_readback(
        &self,
        shadow: &std::sync::Arc<crate::Graphics::Shadow::Shadow>,
        address: usize,
        len: usize,
    ) {
        let end = address.saturating_add(len);
        let mut d = self.deferred();
        match d
            .readbacks
            .iter_mut()
            .find(|(s, _, _)| std::sync::Arc::ptr_eq(s, shadow))
        {
            Some(r) => {
                r.1 = r.1.min(address);
                r.2 = r.2.max(end);
            }
            None => d.readbacks.push((shadow.clone(), address, end)),
        }
    }

    pub(crate) fn readback_writes(
        &self,
    ) -> Vec<(std::sync::Arc<crate::Graphics::Shadow::Shadow>, usize, usize)> {
        self.deferred().readbacks.clone()
    }

    pub(crate) fn defer_readback_backs(&self, backs: Vec<crate::Graphics::CopyBack::Readbacks::Back>) {
        self.deferred().readback_backs.extend(backs);
    }

    pub(crate) fn defer_write(&self, dst: *mut u8, what: crate::Graphics::Queue::Written, bytes: usize) {
        self.deferred().writes.push((dst as usize, what, bytes));
    }

    pub(crate) fn end_at_write(&self) {
        self.deferred().ends_at_write = true;
    }

    pub(crate) fn ends_at_write(&self) -> bool {
        self.deferred().ends_at_write
    }

    pub(crate) fn upload(&self, host: &Host, size: u64) -> Option<(ID3D12Resource, *mut u8)> {
        let (buffer, data) = host.upload_buffer(Pool::Upload, size)?;
        name(&buffer, || format!("list upload {size:#x}"));
        self.deferred().hold_upload(buffer.clone(), size);
        Some((buffer, data))
    }

    pub(crate) fn scratch(&self, len: u64) -> Option<(u64, *mut u8)> {
        self.scratch_at(len, false)
            .map(|(_, gpu, data)| (gpu, data))
    }

    #[allow(clippy::type_complexity)]
    pub(crate) fn scratch_view(
        &self,
        len: u64,
    ) -> Option<(
        windows::core::InterfaceRef<'_, ID3D12Resource>,
        u64,
        u64,
        *mut u8,
    )> {
        let (place, gpu, data) = self.scratch_at(len, true)?;
        let (buffer, offset) = place?;
        Some((buffer, offset, gpu, data))
    }

    #[allow(clippy::type_complexity)]
    pub(in crate::Graphics::Host) fn scratch_at(
        &self,
        len: u64,
        place: bool,
    ) -> Option<(
        Option<(windows::core::InterfaceRef<'_, ID3D12Resource>, u64)>,
        u64,
        *mut u8,
    )> {
        // SAFETY: a buffer the list holds until its reset or release, which

        let lent = |buffer: &ID3D12Resource| unsafe {
            windows::core::InterfaceRef::from_raw(std::ptr::NonNull::new_unchecked(buffer.as_raw()))
        };
        let host = host()?;
        self.dirty_mask.fetch_or(DIRTY_SCRATCH, Ordering::Relaxed);
        let mut s = self.scratch.lock().unwrap_or_else(|e| e.into_inner());
        let len = len.max(1).next_multiple_of(256);
        if len > SCRATCH_CHUNK {
            let (buffer, data, _) = scratch_buffer(host, len)?;
            name(&buffer, || format!("list scratch {len:#x}"));
            // SAFETY: a live buffer.
            let gpu = unsafe { buffer.GetGPUVirtualAddress() };
            let place = place.then(|| (lent(&buffer), 0));
            self.deferred().hold_upload(buffer, len);
            return Some((place, gpu, data));
        }

        while s.current < s.chunks.len() && s.used + len > s.chunks[s.current].1 {
            (s.current, s.used) = (s.current + 1, 0);
        }
        if s.current == s.chunks.len() {
            let size = if s.chunks.is_empty() && len <= SCRATCH_FIRST {
                SCRATCH_FIRST
            } else {
                SCRATCH_CHUNK
            };
            let chunk = take_chunk(host, size)?;
            s.chunks.push((chunk, size));
            s.used = 0;
        }
        let (data, gpu) = (s.chunks[s.current].0.data, s.chunks[s.current].0.gpu);
        let at = s.used;
        s.used += len;
        let place = place.then(|| (lent(&s.chunks[s.current].0.buffer), at));
        Some((place, gpu + at, (data + at as usize) as *mut u8))
    }

    pub(crate) fn scratch_kept(&self) -> u64 {
        if (self.dirty_mask.load(Ordering::Relaxed) & DIRTY_SCRATCH) == 0 {
            return 0;
        }
        let scratch = self.scratch.lock().unwrap_or_else(|e| e.into_inner());
        scratch.chunks.iter().map(|c| c.1).sum()
    }

    pub(crate) fn budget(&self) -> Option<u64> {
        let (buffer, data) = self
            .budget
            .get_or_init(|| {
                let (b, d) = host()?.shared_buffer(Pool::Bind, 256)?;
                Some((b, d as usize))
            })
            .as_ref()?;
        let card = self
            .card_budget
            .get_or_init(|| self.make_card_budget())
            .as_ref();
        let mut deferred = self.deferred();
        if !deferred.budget_zeroed {
            deferred.budget_zeroed = true;
            let at = *data;
            // SAFETY: the list's own mapped words, written before it runs.

            deferred.copies.push(Step::Host(Box::new(move || unsafe {
                let words = at as *mut u32;
                let (largest, all) = (words.add(1).read_volatile(), words.add(2).read_volatile());
                MESH_GROUPS[0].fetch_max(u64::from(largest), Ordering::Relaxed);
                MESH_GROUPS[1].fetch_add(u64::from(all), Ordering::Relaxed);

                let spent = u64::from(words.read_volatile());
                BUDGET_SPENT[0].fetch_max(spent, Ordering::Relaxed);
                if spent >= 1 << 27 {
                    BUDGET_SPENT[1].fetch_add(1, Ordering::Relaxed);
                }
                for (k, note) in CLAMP_NOTES.iter().enumerate() {
                    note.fetch_add(
                        u64::from(words.add(5 + k).read_volatile()),
                        Ordering::Relaxed,
                    );
                }

                for k in 0..10 {
                    words.add(k).write_volatile(0);
                }
            })));
            drop(deferred);
            if let Some(card) = card {
                self.zero_card_budget(card);
            }
        }
        // SAFETY: a live buffer.
        Some(unsafe { card.unwrap_or(buffer).GetGPUVirtualAddress() })
    }

    pub(in crate::Graphics::Host) fn make_card_budget(&self) -> Option<ID3D12Resource> {
        self.list.cast::<ID3D12GraphicsCommandList2>().ok()?;
        let buffer = crate::Graphics::Heaps::buffer(
            &host()?.device,
            crate::Graphics::Heaps::Kind::Card,
            Pool::Bind,
            256,
            D3D12_RESOURCE_STATE_COMMON,
            D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        )
        .or_else(|| host()?.uav_buffer(Pool::Bind, 256))?;
        name(&buffer, || "indirect budget".to_owned());
        Some(buffer)
    }

    pub(in crate::Graphics::Host) fn zero_card_budget(&self, card: &ID3D12Resource) {
        let Ok(list2) = self.list.cast::<ID3D12GraphicsCommandList2>() else {
            return;
        };
        // SAFETY: a live buffer.
        let at = unsafe { card.GetGPUVirtualAddress() };
        let zeros = [0u64, 4, 8, 12, 16, 20, 24, 28, 32, 36].map(|offset| {
            D3D12_WRITEBUFFERIMMEDIATE_PARAMETER {
                Dest: at + offset,
                Value: 0,
            }
        });
        // SAFETY: an open list; the buffer is the list's own and in the

        unsafe {
            self.list.ResourceBarrier(&[transition(
                card,
                D3D12_RESOURCE_STATE_COMMON,
                D3D12_RESOURCE_STATE_COPY_DEST,
            )]);
            list2.WriteBufferImmediate(zeros.len() as u32, zeros.as_ptr(), None);
            self.list.ResourceBarrier(&[transition(
                card,
                D3D12_RESOURCE_STATE_COPY_DEST,
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            )]);
        }
    }

    pub(in crate::Graphics::Host) fn card_budget_out(&self) {
        if !self.deferred().budget_zeroed {
            return;
        }
        let (Some(Some(card)), Some(Some((mapped, _)))) =
            (self.card_budget.get(), self.budget.get())
        else {
            return;
        };
        // SAFETY: an open list; both buffers are the list's own. The

        unsafe {
            self.list.ResourceBarrier(&[transition(
                card,
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
            )]);

            self.list.CopyBufferRegion(mapped, 0, card, 0, 40);
            self.list.ResourceBarrier(&[transition(
                card,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
                D3D12_RESOURCE_STATE_COMMON,
            )]);
        }
    }

    pub(crate) fn indirect_scratch(&self, size: u64) -> Option<ID3D12Resource> {
        let needed = size.max(64 << 10);
        let mut slot = self.indirect_args.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((buffer, cap)) = &*slot
            && *cap >= needed
        {
            return Some(buffer.clone());
        }
        let prev = slot.as_ref().map_or(0, |(_, cap)| *cap);
        let alloc = prev
            .saturating_mul(2)
            .max(needed)
            .next_multiple_of(64 << 10);

        let host = host()?;
        let buffer = crate::Graphics::Heaps::buffer(
            &host.device,
            crate::Graphics::Heaps::Kind::Card,
            Pool::Bind,
            alloc,
            D3D12_RESOURCE_STATE_COMMON,
            D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        )
        .or_else(|| host.uav_buffer(Pool::Bind, alloc))?;
        name(&buffer, || format!("indirect arguments {alloc:#x}"));
        let old = slot.replace((buffer.clone(), alloc));
        drop(slot);
        if let Some((old_buf, _)) = old {
            self.keep(&old_buf);
        }
        Some(buffer)
    }

    pub(crate) fn indirect_slot(&self, size: u64) -> Option<(ID3D12Resource, u64)> {
        let at = self.deferred().indirect_used;
        let buffer = self.indirect_scratch(at.checked_add(size)?)?;
        self.deferred().indirect_used = at + size;
        Some((buffer, at))
    }

    pub(crate) fn note_open_use(
        &self,
        object: &std::sync::Arc<crate::Graphics::BufferObjects::Object>,
    ) -> bool {
        let mut d = self.deferred();
        if d.open_uses
            .iter()
            .any(|o| std::sync::Arc::ptr_eq(o, object))
        {
            return false;
        }
        d.open_uses.push(object.clone());
        drop(d);
        true
    }


    pub(crate) fn take_open_uses(&self) -> Vec<std::sync::Arc<crate::Graphics::BufferObjects::Object>> {
        std::mem::take(&mut self.deferred().open_uses)
    }

    pub(crate) fn refresh_key(&self) -> (u64, u64) {
        (self.id(), self.refresh_epoch.load(Ordering::Relaxed))
    }


    
}
