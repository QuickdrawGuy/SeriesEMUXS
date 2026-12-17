use super::*;

#[cold]
#[inline(never)]
fn warn_twin_partial_range(sub: [u32; 6]) {
    static SAID: std::sync::Once = std::sync::Once::new();
    if !SAID.is_completed() {
        SAID.call_once(|| {
            tracing::warn!(
                ?sub,
                "title barriers: one takes a range of a depth texture with a stencil plane into or out of \
                 unordered access; the planes' twins are copied whole, and this one is not (said once; counted)"
            );
        });
    }
}

impl HostList {
    pub(crate) fn close(&self) {
        crate::Graphics::Query::close(self);
        self.card_budget_out();

        self.deferred().at_close.run(true);

        self.own_back();
        crate::Graphics::CardZones::close(self);
        // SAFETY: our open command list.
        if let Err(e) = unsafe { self.list.Close() } {
            if e.code() == windows::Win32::Foundation::E_OUTOFMEMORY {
                fail(format_args!(
                    "a host command list did not close ({e}): system RAM or Windows pagefile commit is exhausted \
                     (lower Texture Quality in the F1 menu, close other applications, or increase the Windows pagefile size)"
                ));
            }
            fail(format_args!(
                "a host command list did not close ({e}): a command recorded into it was invalid"
            ));
        }
        self.closed_side(LEASE_LIST);
    }

    #[inline]
    pub(crate) fn reset(&self) {
        if !self.cleared.load(Ordering::Relaxed) {
            self.clear();
        }
        self.open();
    }

    #[inline]
    pub(crate) fn open(&self) {
        if let Err(e) = self.open_side(LEASE_LIST, &self.list) {
            fail(format_args!("a host command list did not reset ({e})"));
        }
    }

    pub(crate) fn release(&self) {
        if !self.cleared.load(Ordering::Relaxed) {
            self.clear();
        }
        let old = std::mem::replace(
            &mut *self.leases.lock().unwrap_or_else(|e| e.into_inner()),
            [None, None, None],
        );
        drop(old);
    }

    #[inline]
    pub(crate) fn released(&self) -> bool {
        self.leases.lock().unwrap_or_else(|e| e.into_inner())[LEASE_LIST].is_none()
    }

    pub(in crate::Graphics::Host) fn open_side(
        &self,
        side: usize,
        list: &ID3D12GraphicsCommandList,
    ) -> windows::core::Result<()> {
        let old = {
            let mut leases = self.leases.lock().unwrap_or_else(|e| e.into_inner());
            leases[side].take()
        };
        drop(old);
        let lease = crate::Graphics::SubmitZones::host(|| {
            crate::Graphics::Allocators::open(crate::Graphics::Allocators::DIRECT, list)
        })?;
        self.cleared.store(false, Ordering::Relaxed);
        self.leases.lock().unwrap_or_else(|e| e.into_inner())[side] = Some(lease);
        Ok(())
    }

    #[inline]
    pub(in crate::Graphics::Host) fn closed_side(&self, side: usize) {
        if let Some(lease) = &self.leases.lock().unwrap_or_else(|e| e.into_inner())[side] {
            lease.closed();
        }
    }

    pub(in crate::Graphics::Host) fn clear(&self) {
        self._alive.used();
        self.id.store(fresh_id(), Ordering::Relaxed);
        {
            let mut deferred = self.deferred();
            deferred.clear();
            for held in &self.held_lately {
                held.store(0, Ordering::Relaxed);
            }
            for kept in &self.kept_lately {
                kept.store(0, Ordering::Relaxed);
            }
            for tex in &self.textures_lately {
                tex.store(0, Ordering::Relaxed);
            }
        }
        let dirty = self.dirty_mask.swap(0, Ordering::AcqRel);
        crate::Graphics::Query::reset(self);
        self.zones.reset();
        if (dirty & DIRTY_NAMED) != 0 {
            self.named.lock().unwrap_or_else(|e| e.into_inner()).clear();
        }
        self.entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        if (dirty & DIRTY_AWAY) != 0 {
            self.away.lock().unwrap_or_else(|e| e.into_inner()).clear();
        }
        if (dirty & DIRTY_TWINS) != 0 {
            self.twins.lock().unwrap_or_else(|e| e.into_inner()).clear();
        }
        self.pass_state.store(false, Ordering::Relaxed);
        if (dirty & DIRTY_PIPELINES) != 0 {
            self.pipelines
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clear();
        }
        self.card_reads
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.repeat.store(0, Ordering::Relaxed);
        self.hudless.store(0, Ordering::Relaxed);
        if let Some(c) = self
            .card_constants
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_mut()
        {
            (c.1, c.2) = (0, false);
        }
        self.notes.lock().unwrap_or_else(|e| e.into_inner()).clear();
        if (dirty & DIRTY_SCRATCH) != 0 {
            let mut scratch = self.scratch.lock().unwrap_or_else(|e| e.into_inner());
            (scratch.current, scratch.used) = (0, 0);
            if !scratch.chunks.is_empty() {
                give_chunks(std::mem::take(&mut scratch.chunks));
            }
        }
        self.cleared.store(true, Ordering::Relaxed);
    }

    #[inline]
    pub(crate) fn uses(
        &self,
        resource: crate::Graphics::ComObjects::This,
        copy: &std::sync::Arc<crate::Graphics::Resource::HostTexture>,
        wanted: u32,
    ) -> bool {
        let legal = legal_for(copy.flags(), wanted);
        if copy.rest().is_some() {
            self.own_use(copy, wanted);
        }
        if crate::Graphics::CopyBack::writes(legal) {
            self.deferred()
                .wrote
                .entry(resource as usize)
                .or_insert_with(|| std::sync::Arc::clone(copy));
        }

        let write = (wanted & WRITE_STATES) != 0;
        let class = use_class(wanted);
        let before = {
            self.dirty_mask.fetch_or(DIRTY_NAMED, Ordering::Relaxed);
            let mut named = self.named.lock().unwrap_or_else(|e| e.into_inner());
            let n = named
                .entry(std::sync::Arc::as_ptr(copy) as usize)
                .or_insert_with(|| Named::of(copy));
            let before = std::mem::replace(&mut n.last, class);
            if before != class {
                n.seen = 0;
            }
            n.seen |= wanted;
            n.write |= write;
            before
        };

        if before == class {
            return false;
        }
        self.uses_changed.fetch_add(1, Ordering::Relaxed);
        if write && before != 0 {
            self.texture_writes.fetch_add(1, Ordering::Relaxed);
        }
        true
    }

    #[inline(always)]
    pub(crate) fn texture_writes(&self) -> u64 {
        self.texture_writes.load(Ordering::Relaxed)
    }

    #[inline(always)]
    pub(crate) fn uses_key(&self) -> (u64, u64) {
        (self.id(), self.uses_changed.load(Ordering::Relaxed))
    }

    pub(crate) fn stated(
        &self,
        copy: &std::sync::Arc<crate::Graphics::Resource::HostTexture>,
        sub: [u32; 6],
        layout: u32,
        written: bool,
    ) {
        {
            self.dirty_mask.fetch_or(DIRTY_NAMED, Ordering::Relaxed);
            let mut named = self.named.lock().unwrap_or_else(|e| e.into_inner());
            named
                .entry(std::sync::Arc::as_ptr(copy) as usize)
                .or_insert_with(|| Named::of(copy))
                .write |= written;
        }
        self.entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((std::sync::Arc::clone(copy), sub, layout));
    }

    #[inline]
    pub(in crate::Graphics::Host) fn layouts_submitted(&self) {
        for (copy, sub, layout) in self
            .entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
        {
            copy.stated(*sub, *layout);
        }
    }

    pub(crate) fn layout_now(
        &self,
        copy: &std::sync::Arc<crate::Graphics::Resource::HostTexture>,
    ) -> Option<u32> {
        if copy.shape() != [1, 1, 1] {
            return None;
        }
        let mut layout = copy.layouts().first()?.1;
        for (held, _sub, stated) in self
            .entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
        {
            if std::sync::Arc::ptr_eq(held, copy) {
                layout = *stated;
            }
        }
        Some(layout)
    }

    pub(in crate::Graphics::Host) fn own_use(
        &self,
        copy: &std::sync::Arc<crate::Graphics::Resource::HostTexture>,
        wanted: u32,
    ) {
        let Some(rest) = copy.rest() else { return };
        let wanted = legal_for(copy.flags(), wanted);
        let to = if (wanted & !rest) == 0 { rest } else { wanted };
        let from = {
            self.dirty_mask.fetch_or(DIRTY_AWAY, Ordering::Relaxed);
            let mut away = self.away.lock().unwrap_or_else(|e| e.into_inner());
            let at = away
                .iter()
                .position(|(c, _)| std::sync::Arc::ptr_eq(c, copy));
            let from = at.map_or(rest, |at| away[at].1);
            match at {
                _ if from == to => return,
                Some(at) if to == rest => {
                    away.swap_remove(at);
                }
                Some(at) => away[at].1 = to,
                None => away.push((std::sync::Arc::clone(copy), to)),
            }
            from
        };
        let barrier = transition(
            &copy.texture,
            D3D12_RESOURCE_STATES(from as i32),
            D3D12_RESOURCE_STATES(to as i32),
        );
        // SAFETY: open command list and live texture.
        unsafe { self.list.ResourceBarrier(&[barrier]) };
    }

    pub(in crate::Graphics::Host) fn own_back(&self) {
        if (self.dirty_mask.load(Ordering::Relaxed) & DIRTY_AWAY) == 0 {
            return;
        }
        let away = {
            let mut guard = self.away.lock().unwrap_or_else(|e| e.into_inner());
            if guard.is_empty() {
                return;
            }
            std::mem::take(&mut *guard)
        };
        let mut barriers = Vec::with_capacity(away.len());
        for (copy, state) in &away {
            if let Some(rest) = copy.rest() {
                barriers.push(transition(
                    &copy.texture,
                    D3D12_RESOURCE_STATES(*state as i32),
                    D3D12_RESOURCE_STATES(rest as i32),
                ));
            }
        }
        if !barriers.is_empty() {
            // SAFETY: open command list and live textures kept by `away`.
            unsafe { self.list.ResourceBarrier(&barriers) };
        }
    }

    #[inline]
    pub(crate) fn holds_twin(&self, twin: &std::sync::Arc<crate::Graphics::Resource::Twin>) {
        self.dirty_mask.fetch_or(DIRTY_TWINS, Ordering::Relaxed);
        self.twins
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(std::sync::Arc::as_ptr(twin) as usize)
            .or_insert_with(|| std::sync::Arc::clone(twin));
    }

    pub(in crate::Graphics::Host) fn twin_copy(
        &self,
        depth: &std::sync::Arc<crate::Graphics::Resource::HostTexture>,
        twin: &std::sync::Arc<crate::Graphics::Resource::Twin>,
        sub: [u32; 6],
        colour: bool,
    ) -> bool {
        const UNORDERED_ACCESS: u32 = 0x8;
        const COPY_DEST: u32 = 0x400;
        const COPY_SOURCE: u32 = 0x800;
        if twin.through.is_some() && sub != crate::Graphics::Barriers::WHOLE {
            warn_twin_partial_range(sub);
            return false;
        }
        self.holds_twin(twin);
        if !colour {
            self.dirty_mask.fetch_or(DIRTY_NAMED, Ordering::Relaxed);
            let mut named = self.named.lock().unwrap_or_else(|e| e.into_inner());
            named
                .entry(std::sync::Arc::as_ptr(depth) as usize)
                .or_insert_with(|| Named::of(depth))
                .write = true;
        }
        crate::Graphics::CardZones::own(self, "layer: depth textures and their twins");
        self.own_use(&twin.colour, if colour { COPY_DEST } else { COPY_SOURCE });
        record_twin_copy(&self.list, depth, twin, sub, colour);
        self.own_use(&twin.colour, UNORDERED_ACCESS);
        true
    }

    #[inline]
    pub(crate) fn twin_in(
        &self,
        depth: &std::sync::Arc<crate::Graphics::Resource::HostTexture>,
        twin: &std::sync::Arc<crate::Graphics::Resource::Twin>,
        sub: [u32; 6],
    ) {
        let _ = self.twin_copy(depth, twin, sub, true);
    }

    pub(crate) fn twin_out(
        &self,
        depth: &std::sync::Arc<crate::Graphics::Resource::HostTexture>,
        twin: &std::sync::Arc<crate::Graphics::Resource::Twin>,
        sub: [u32; 6],
    ) {
        const UNORDERED_ACCESS: u32 = 0x8;
        const PIXEL_SHADER_RESOURCE: u32 = 0x80;
        if !self.twin_copy(depth, twin, sub, false) {
            return;
        }
        let Some(plane) = &twin.plane else { return };
        crate::Graphics::Query::outside(self, || {
            let [write, back] = crate::Graphics::Barriers::depth_written(depth);
            crate::Graphics::Barriers::record_textures(&self.list, &[write]);
            self.own_use(plane, PIXEL_SHADER_RESOURCE);
            record_plane_pass(&self.list, &depth.texture, &plane.texture);
            self.own_use(plane, UNORDERED_ACCESS);
            crate::Graphics::Barriers::record_textures(&self.list, &[back]);
        });
        self.pass_state.store(true, Ordering::Relaxed);
    }

    #[inline(always)]
    pub(crate) fn pass_state_left(&self) -> bool {
        self.pass_state.load(Ordering::Relaxed) && self.pass_state.swap(false, Ordering::Relaxed)
    }

    pub(in crate::Graphics::Host) fn prelude(
        &self,
        noted: &mut PreludeNotes,
    ) -> Option<ID3D12CommandList> {
        let _zone = crate::Profiling::zone!("list prelude");
        let fills = {
            let mut guard = self.card_fills.lock().unwrap_or_else(|e| e.into_inner());
            if guard.is_empty() {
                return None;
            }
            std::mem::take(&mut *guard)
        };
        noted.read.extend(
            fills
                .iter()
                .map(|(_, _, shadow, _, _)| std::sync::Arc::as_ptr(shadow) as usize),
        );
        let Some(list) = self
            .prelude
            .get_or_init(|| host().and_then(|h| h.prelude_list()))
            .as_ref()
        else {
            fail(format_args!("no host list for a prelude"));
        };
        // SAFETY: prelude's previous submission completed; buffers live for this submission.
        let recorded = unsafe {
            self.open_side(LEASE_PRELUDE, list).and_then(|()| {
                crate::Graphics::CardZones::layer(list, false, "layer: preludes");

                FILL_LATE[5].fetch_add(1, Ordering::Relaxed);
                list.ResourceBarrier(&[D3D12_RESOURCE_BARRIER {
                    Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
                    ..Default::default()
                }]);
                let mut chunks: Vec<&ID3D12Resource> = Vec::with_capacity(fills.len().min(8));
                for (chunk, at, shadow, from, len) in &fills {
                    list.CopyBufferRegion(chunk, *at, &shadow.buffer, *from, *len);
                    let raw = chunk.as_raw();
                    if !chunks.iter().any(|c| c.as_raw() == raw) {
                        chunks.push(chunk);
                    }
                }
                let mut read = Vec::with_capacity(chunks.len());
                for c in chunks {
                    read.push(transition(
                        c,
                        D3D12_RESOURCE_STATE_COPY_DEST,
                        D3D12_RESOURCE_STATE_GENERIC_READ,
                    ));
                }
                list.ResourceBarrier(&read);
                crate::Graphics::CardZones::layer_close(list);
                list.Close()
            })
        };
        if let Err(e) = recorded {
            fail(format_args!("a host prelude did not record ({e})"));
        }
        self.closed_side(LEASE_PRELUDE);
        drop(fills);
        list.cast().ok()
    }

    #[inline]
    pub(crate) fn note_program(&self, what: impl FnOnce() -> String) {
        if dred_on() {
            self.marker(what(), None);
        }
    }

    pub(in crate::Graphics::Host) fn marker(&self, what: String, range: Option<(u64, u64)>) {
        let text: Vec<u16> = what.encode_utf16().chain([0]).collect();
        const UNICODE: u32 = 0;
        // SAFETY: open command list; marker bytes are copied during `SetMarker`.
        unsafe {
            self.list
                .SetMarker(UNICODE, Some(text.as_ptr().cast()), 2 * text.len() as u32);
        }
        self.notes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((what, range));
    }

    #[inline(always)]
    pub(crate) fn mark(&self, repeat: Repeat) {
        let bits =
            u8::from(repeat.syncs) | (u8::from(repeat.again) << 1) | (u8::from(repeat.worked) << 2);
        self.repeat.store(bits, Ordering::Relaxed);
    }

    #[inline(always)]
    pub(in crate::Graphics::Host) fn repeat(&self) -> Repeat {
        let bits = self.repeat.load(Ordering::Relaxed);
        Repeat {
            syncs: (bits & 1) != 0,
            again: (bits & 2) != 0,
            worked: (bits & 4) != 0,
        }
    }

    #[inline(always)]
    pub(crate) fn mark_hudless(&self, id: u64) {
        self.hudless.store(id, Ordering::Relaxed);
    }

    #[inline(always)]
    pub(crate) fn hudless(&self) -> u64 {
        self.hudless.load(Ordering::Relaxed)
    }

    #[inline(always)]
    pub(crate) fn take_hudless(&self) -> u64 {
        if self.hudless.load(Ordering::Relaxed) != 0 {
            self.hudless.swap(0, Ordering::Relaxed)
        } else {
            0
        }
    }

    pub(crate) fn untouched(&self) -> bool {
        {
            let deferred = self.deferred();
            if !(deferred.copies.is_empty()
                && deferred.uploads.is_empty()
                && deferred.kept.is_empty()
                && deferred.copies_held.is_empty()
                && deferred.held.is_empty()
                && deferred.textures.is_empty()
                && deferred.writes.is_empty()
                && deferred.backs.is_empty()
                && deferred.at_close.is_empty())
            {
                return false;
            }
        }
        self.named
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty()
    }

    #[inline]
    pub(crate) fn used_pipeline(&self, name: &std::sync::Arc<str>) {
        self.dirty_mask.fetch_or(DIRTY_PIPELINES, Ordering::Relaxed);
        let mut pipelines = self.pipelines.lock().unwrap_or_else(|e| e.into_inner());
        if !pipelines
            .iter()
            .any(|p| std::sync::Arc::ptr_eq(p, name) || p.as_ref() == name.as_ref())
        {
            pipelines.push(std::sync::Arc::clone(name));
        }
    }

    #[inline(always)]
    pub(in crate::Graphics::Host) fn deferred(&self) -> std::sync::MutexGuard<'_, Deferred> {
        self.deferred.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[inline]
    pub(crate) fn defer_copy(&self, dst: *mut u8, src: *const u8, len: usize, from: StepFrom) {
        let mut deferred = self.deferred();
        deferred
            .copies
            .push(Step::Copy(dst as usize, src as usize, len, from));
        deferred.refreshed.clear();
        self.refresh_epoch.fetch_add(1, Ordering::Relaxed);
    }

    #[inline]
    pub(crate) fn card_constants(
        &self,
        shadow: &crate::Graphics::Shadow::Shadow,
        address: u64,
        len: u64,
    ) -> Option<u64> {
        let (buffer, at) = self.card_constants_at(shadow, address, len)?;
        // SAFETY: live D3D12 buffer.
        Some(unsafe { buffer.GetGPUVirtualAddress() } + at)
    }
}
