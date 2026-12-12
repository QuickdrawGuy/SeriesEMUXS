use super::*;

#[cold]
#[inline(never)]
fn grow_table_slots(slots: &mut Vec<SlotTable>, min_len: usize) {
    slots.resize_with(min_len, SlotTable::default);
}

#[cold]
#[inline(never)]
fn log_missing_rtv(handle: u64) {
    once!(
        handle = format_args!("{handle:#x}"),
        "render target: no recorded view"
    );
}

impl State {
    #[inline]
    pub(crate) fn reset(&mut self, pipeline: This) {
        self.clear();
        self.pipeline = pipeline as usize;
    }

    pub(crate) fn clear(&mut self) {
        use crate::Graphics::Host::Reuse;
        let State {
            pipeline,
            heaps,
            graphics,
            compute,
            vertex,
            index,
            targets,
            depth,
            targets_key,
            depth_state,
            targets_noted,
            topology,
            topology_set,
            target_handles,
            depth_handle,
            targets_set,
            target_views,
            depth_view,
            viewports,
            scissors,
            blend,
            stencil,
            depth_bounds,
            quad_mask,
            quad_classed,
            quad_bits,
            host_pipeline,
            host_roots,
            sent: _,
            host_heaps,
            heap_tables,
            fast_tables,
            dynamic,
            held,
            live,
            seen,
            root_uav_slots,
            clear_uav_slots,
            table_slots,
            persistent,
            lent: _,
            singles,
            list_views,
            recent,
            tables_gone,
            upload_blocks,
            part,
            scratch,
            memo,
            input_vertex,
            input_index,
            input_copies,
        } = self;

        for &(heap, first, n) in dynamic.iter() {
            crate::Graphics::Descriptor::release_dynamic(heap, first, n);
        }

        *pipeline = 0;
        *heaps = [0; 2];
        graphics.reuse();
        compute.reuse();
        vertex.fill(VertexView::default());
        *index = IndexView::default();
        targets.reuse();
        *depth = 0;
        *targets_key = 0;
        *depth_state = 0;
        *targets_noted = None;
        *topology = 0;
        *topology_set = false;
        target_handles.reuse();
        *depth_handle = 0;
        *targets_set = false;
        target_views.reuse();
        *depth_view = None;
        viewports.reuse();
        scissors.reuse();
        *blend = None;
        *stencil = None;
        *depth_bounds = None;
        *quad_mask = None;
        *quad_classed = None;
        *quad_bits = 0;
        *host_pipeline = 0;
        *host_roots = [0; 2];
        *host_heaps = [0; 2];
        *heap_tables = [(0, 0); 2];
        *fast_tables = Default::default();
        dynamic.reuse();
        held.reuse();
        live.end();
        seen.clear();
        root_uav_slots.reuse();
        clear_uav_slots.reuse();

        for group in table_slots.iter_mut() {
            for slot in group.iter_mut() {
                slot.forget();
            }
        }
        for entry in persistent.iter_mut() {
            entry.made = false;
        }
        singles.0 = 0;
        singles.1.reuse();
        list_views.reuse();
        for fill in recent.iter_mut() {
            fill.clear();
        }
        *tables_gone = false;
        upload_blocks.reuse();
        *part = 0;
        scratch.clear();
        memo.clear();
        *input_vertex = None;
        *input_index = None;
        input_copies.clear();
    }

    #[inline]
    pub(crate) fn upload_block(&mut self, at: u64, len: u64) {
        if len != 0 {
            self.upload_blocks.push(UploadBlock {
                start: at,
                len,
                copy: None,
            });
        }
    }

    #[inline(always)]
    pub(in crate::Graphics::Commands::Draw) fn in_upload_block(&self, address: u64) -> bool {
        if self.upload_blocks.is_empty() {
            return false;
        }
        self.upload_blocks
            .iter()
            .any(|b| b.start <= address && address - b.start < b.len)
    }

    #[inline]
    pub(in crate::Graphics::Commands::Draw) fn upload_view(
        &mut self,
        list: &HostList,
        address: u64,
    ) -> Option<(ID3D12Resource, u64, u64, u64)> {
        if self.upload_blocks.is_empty() {
            return None;
        }
        let block = self
            .upload_blocks
            .iter_mut()
            .find(|b| b.start <= address && address - b.start < b.len)?;
        let (buffer, offset, gpu) = match &block.copy {
            Some(cached) => cached,
            None => {
                let (buffer, offset, gpu, to) = list.scratch_view(block.len)?;
                list.defer_fill(
                    to,
                    block.start as *const u8,
                    block.len as usize,
                    crate::Graphics::Host::StepFrom::FillUpload,
                );
                block.copy.insert((buffer.to_owned(), offset, gpu))
            }
        };
        let into = address - block.start;
        Some((buffer.clone(), offset + into, gpu + into, block.len - into))
    }

    #[inline]
    pub(crate) fn set_topology(&mut self, list: &HostList, topology: u32) {
        self.topology = topology;
        self.topology_set = true;
        emit_topology(list, topology);
    }

    #[inline(always)]
    pub(crate) fn set_pipeline(&mut self, pipeline: This) {
        self.pipeline = pipeline as usize;
        self.quad_mask = None;
        self.quad_classed = None;
    }

    #[inline(always)]
    pub(crate) fn set_quad_mask(&mut self, mask: u64) {
        if self.quad_mask != Some(mask) {
            self.quad_mask = Some(mask);
            self.quad_classed = None;
        }
    }

    #[inline]
    pub(in crate::Graphics::Commands::Draw) fn quad_class(&mut self, p: &HostPipeline) -> Quad {
        let Some(mask) = self.quad_mask else {
            return Quad::Whole;
        };

        let key = std::ptr::from_ref(p) as usize;
        if let Some((cached_key, class)) = self.quad_classed
            && cached_key == key
        {
            return class;
        }
        let class = Self::quad_class_of(mask, p);
        self.quad_classed = Some((key, class));
        class
    }

    #[inline]
    pub(in crate::Graphics::Commands::Draw) fn quad_class_of(mask: u64, p: &HostPipeline) -> Quad {
        const LANE_REPEAT: u64 = 0x0001_0001_0001_0001;

        let all = if p.samples >= 16 {
            0xffffu32
        } else {
            (1u32 << p.samples) - 1
        };
        let masked = mask & (u64::from(all) * LANE_REPEAT);
        let expected = u64::from(p.sample_mask & all) * LANE_REPEAT;
        if masked == expected {
            return Quad::Whole;
        }

        let f0 = (masked as u32) & 0xffff;
        let f1 = ((masked >> 16) as u32) & 0xffff;
        let f2 = ((masked >> 32) as u32) & 0xffff;
        let f3 = (masked >> 48) as u32;
        let pixels = u32::from(f0 != 0)
            | (u32::from(f1 != 0) << 1)
            | (u32::from(f2 != 0) << 2)
            | (u32::from(f3 != 0) << 3);
        let partial = all > 1
            && ((f0 != 0 && f0 != all)
                || (f1 != 0 && f1 != all)
                || (f2 != 0 && f2 != all)
                || (f3 != 0 && f3 != all));
        Quad::Pixels(pixels, partial)
    }

    #[inline]
    pub(in crate::Graphics::Commands::Draw) fn masked_out(&mut self) -> bool {
        if self.quad_mask.is_none() {
            return false;
        }
        let Some(p) = crate::Graphics::Pipeline::host_pipeline(self.pipeline as This) else {
            return false;
        };
        matches!(self.quad_class(p), Quad::Pixels(0, _))
            && !p
                .stages
                .first()
                .is_some_and(|s| s.meta().stores || s.meta().stores_images)
    }

    #[inline]
    pub(in crate::Graphics::Commands::Draw) fn quad_pipeline<'p>(
        &mut self,
        p: &'p HostPipeline,
    ) -> &'p HostPipeline {
        let Quad::Pixels(pixels, _partial) = self.quad_class(p) else {
            return p;
        };
        match crate::Graphics::Pipeline::quad_pipeline(self.pipeline as This) {
            Some(v) if v.rects == p.rects && v.mesh == p.mesh => {
                self.quad_bits = pixels;
                v
            }
            _ => p,
        }
    }

    #[inline]
    pub(crate) fn set_heaps(&mut self, heaps: &[This]) {
        self.heaps = [0; 2];
        self.fast_tables = Default::default();
        for &h in heaps {
            if !h.is_null() {
                let samplers = crate::Graphics::Descriptor::heap(h).samplers();
                self.heaps[usize::from(samplers)] = h as usize;
            }
        }
    }

    #[inline(always)]
    pub(in crate::Graphics::Commands::Draw) fn roots(&mut self, compute: bool) -> &mut Vec<Root> {
        if compute {
            &mut self.compute
        } else {
            &mut self.graphics
        }
    }

    #[inline]
    pub(crate) fn set_table(&mut self, compute: bool, slot: u32, handle: u64) {
        let slots = &mut self.table_slots[usize::from(compute)];
        let s = slot as usize;
        if s >= slots.len() {
            grow_table_slots(slots, s + 1);
        }
        let at = &mut slots[s];
        if let Some(layout) = crate::Graphics::TableFill::noted(handle) {
            at.built.prior = at.built.made;
            at.table = handle;
            at.described = Described::Transient(layout);
            at.built.made = false;
        } else if at.table != handle || at.described == Described::None {
            at.table = handle;
            at.described = crate::Graphics::TableFill::unfilled(handle);
            at.built.made = false;
        }
        set(self.roots(compute), slot, Root::Table(handle));
    }

    #[inline(always)]
    pub(crate) fn set_view(&mut self, compute: bool, slot: u32, address: u64, size: u64) {
        set(self.roots(compute), slot, Root::View(address, size));
    }

    #[inline]
    pub(crate) fn set_constants(&mut self, compute: bool, slot: u32, values: &[u32], offset: u32) {
        let start = offset as usize;
        let end = start + values.len();
        let roots = self.roots(compute);
        let s = slot as usize;
        if let Some(Root::Constants(c)) = roots.get_mut(s) {
            if c.len() < end {
                c.resize(end, 0);
            }
            c[start..end].copy_from_slice(values);
            return;
        }
        let mut buf = Vec::with_capacity(end);
        buf.resize(start, 0);
        buf.extend_from_slice(values);
        set(roots, slot, Root::Constants(buf));
    }

    #[inline]
    pub(crate) fn set_vertex_buffers(&mut self, start: u32, views: &[VertexView]) {
        self.input_vertex = None;
        let start = start as usize;
        if start < self.vertex.len() {
            let count = views.len().min(self.vertex.len() - start);
            self.vertex[start..start + count].copy_from_slice(&views[..count]);
        }
    }

    #[inline]
    pub(crate) fn clear_vertex_buffers(&mut self, start: u32, count: u32) {
        self.input_vertex = None;
        let start = start as usize;
        if start < self.vertex.len() {
            let len = (count as usize).min(self.vertex.len() - start);
            self.vertex[start..start + len].fill(VertexView::default());
        }
    }

    #[inline(always)]
    pub(crate) fn set_index_buffer(&mut self, view: Option<&IndexView>) {
        self.input_index = None;
        self.index = view.copied().unwrap_or_default();
    }

    pub(crate) fn set_targets(&mut self, list: &HostList, handles: &[u64], depth: u64) {
        let Some(host) = crate::Graphics::Host::host() else {
            return;
        };
        self.target_handles.clear();
        self.target_handles.extend_from_slice(handles);
        self.depth_handle = depth;
        self.targets_set = true;
        self.target_views.clear();
        self.target_views.reserve(handles.len());
        for &h in handles {
            if let Some(record) = crate::Graphics::Descriptor::rtv_record(h) {
                self.target_views.push(record);
            } else {
                log_missing_rtv(h);
            }
        }
        self.depth_view = crate::Graphics::Descriptor::dsv_record(depth);
        if let Some(record) = self.depth_view
            && crate::Graphics::Resource::depth_and_unordered(record.resource)
        {
            crate::Graphics::Resource::DEPTH_UNORDERED[1].fetch_add(1, Ordering::Relaxed);
        }
        self.apply_targets(list, host);
    }

    pub(in crate::Graphics::Commands::Draw) fn targets_viewed(&mut self, list: &HostList) {
        if let Some(host) = crate::Graphics::Host::host() {
            self.apply_targets(list, host);
        }
    }

    fn apply_targets(&mut self, list: &HostList, host: &crate::Graphics::Host::Host) {
        self.targets_noted = None;
        self.targets.clear();
        let rtvs = &mut self.scratch.rtvs;
        rtvs.clear();
        rtvs.reserve(self.target_views.len());

        for record in &self.target_views {
            let Some(texture) = crate::Graphics::Resource::host_resource(record.resource) else {
                if let Some(desc) = record
                    .desc()
                    .filter(|d| d.Format.0 != 0 && d.ViewDimension.0 != 0)
                {
                    rtvs.push(host.rtv(rtvs.len() as u32, None, Some(&desc)));
                }
                continue;
            };
            self.targets.push(record.resource as usize);
            rtvs.push(host.rtv(rtvs.len() as u32, Some(texture), record.desc().as_ref()));
        }

        self.depth = 0;
        self.depth_state = DEPTH_WRITE;
        let dsv = self.depth_view.and_then(|record| {
            let texture = crate::Graphics::Resource::host_resource(record.resource)?;
            let desc = record.depth_desc();
            self.depth = record.resource as usize;
            self.depth_state = depth_state(texture, desc.as_ref());
            Some(host.dsv(texture, desc.as_ref()))
        });

        let mut key = self.depth as u64;
        for &target in &self.targets {
            key = key.rotate_left(17) ^ target as u64;
        }
        self.targets_key = (key << 2) | 2;

        // SAFETY: command list is open and descriptor handles were just populated.
        unsafe {
            list.list.OMSetRenderTargets(
                rtvs.len() as u32,
                (!rtvs.is_empty()).then_some(rtvs.as_ptr()),
                false,
                dsv.as_ref().map(std::ptr::from_ref),
            );
        }
    }

    pub(in crate::Graphics::Commands::Draw) fn targets_name(
        &self,
    ) -> std::borrow::Cow<'static, str> {
        let first = self
            .targets
            .first()
            .copied()
            .or((self.depth != 0).then_some(self.depth));
        let Some(texture) = first.and_then(|t| {
            crate::Graphics::Resource::host_resource(t as crate::Graphics::ComObjects::This)
        }) else {
            return "draws, no target".into();
        };
        // SAFETY: live host texture.
        let desc = unsafe { texture.GetDesc() };
        let depth = if self.depth != 0 { " and depth" } else { "" };
        match self.targets.len() {
            0 => format!("draws {}x{}, depth only", desc.Width, desc.Height).into(),
            1 => format!("draws {}x{}, 1 target{depth}", desc.Width, desc.Height).into(),
            n => format!("draws {}x{}, {n} targets{depth}", desc.Width, desc.Height).into(),
        }
    }

    #[inline]
    pub(crate) fn set_viewports(&mut self, list: &HostList, viewports: &[D3D12_VIEWPORT]) {
        self.viewports.clear();
        self.viewports.extend_from_slice(viewports);
        crate::Graphics::Draw::viewports(list, viewports);
    }

    #[inline]
    pub(crate) fn set_scissors(&mut self, list: &HostList, rects: &[RECT]) {
        self.scissors.clear();
        self.scissors.extend_from_slice(rects);
        crate::Graphics::Draw::scissors(list, rects);
    }

    #[inline]
    pub(crate) fn set_blend_factor(&mut self, list: &HostList, factor: Option<&[f32; 4]>) {
        self.blend = factor.copied();
        crate::Graphics::Draw::blend_factor(list, factor);
    }

    #[inline]
    pub(crate) fn set_stencil_ref(&mut self, list: &HostList, reference: u32) {
        self.stencil = Some(reference);
        crate::Graphics::Draw::stencil_ref(list, reference);
    }

    #[inline]
    pub(crate) fn set_depth_bounds(&mut self, list: &HostList, min: f32, max: f32) {
        self.depth_bounds = Some([min, max]);
        crate::Graphics::Draw::depth_bounds(list, min, max);
    }

    #[inline(always)]
    pub(crate) fn host_compute_lost(&mut self) {
        self.host_pipeline = 0;
        self.host_roots[1] = 0;
    }

    #[inline]
    pub(crate) fn replay(&mut self, list: &HostList) {
        crate::Graphics::CardZones::own(list, crate::Graphics::CardZones::START);
        self.part += 1;
        for block in &mut self.upload_blocks {
            block.copy = None;
        }
        self.set_again(list);
    }

    #[inline(always)]
    pub(crate) fn after_foreign(&mut self, list: &HostList) {
        self.set_again(list);
    }
}