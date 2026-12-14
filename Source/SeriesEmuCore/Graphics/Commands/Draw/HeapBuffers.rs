use super::*;

#[cold]
#[inline(never)]
fn log_device_removed_batch(
    why: impl std::fmt::Display,
    slot: u32,
    batch: &[u32],
    heap: &crate::Graphics::Descriptor::Heap,
) {
    let last: Vec<String> = batch
        .iter()
        .filter_map(|&i| {
            crate::Graphics::Descriptor::view(heap.handle(i)?).map(|v| format!("{i}: {v:?}"))
        })
        .map(|s| s.chars().take(200).collect())
        .collect();
    tracing::error!(
        %why,
        slot,
        "host device: removed while buffer views of the heap were made; one of: {last:#?}"
    );
    crate::Graphics::Host::log_removal_context();
}

#[cold]
#[inline(never)]
fn heap_buffers_frame_pass(
    list: &HostList,
    heap: &crate::Graphics::Descriptor::Heap,
    host: &crate::Graphics::Descriptor::Host::HostHeap,
    frame: u64,
) {
    let started = std::time::Instant::now();
    let _phase = crate::Graphics::VmCalls::enter(crate::Graphics::VmCalls::Phase::HeapPass);

    let (slots_len, views, mut spans) = {
        let mut kept = HEAP_PICKS.lock().unwrap_or_else(|e| e.into_inner());
        let picks = kept
            .get_or_insert_with(Default::default)
            .entry(std::ptr::from_ref(host) as usize)
            .or_default();

        let seq = crate::Graphics::Descriptor::Stage::seq();
        let ended = crate::Graphics::Descriptor::ended_count();
        let changes = crate::Graphics::Descriptor::Stage::changes_in(picks.seq, seq);
        let entries = crate::Graphics::Descriptor::ended_in(picks.ended, ended);
        let mut slots = host.buffer_changes();
        let mut why = [0u64; 5];
        let all = match (picks.passes, changes, entries) {
            (1.., Some(changes), Some(entries)) => {
                let written = slots.len();
                for entry in entries {
                    slots.extend(
                        picks
                            .by_entry
                            .range((entry, 0)..=(entry, u32::MAX))
                            .map(|&(_, slot)| slot),
                    );
                }
                let released = slots.len();
                if !changes.is_empty() && !picks.by_watch.is_empty() {
                    let changes = joined(changes);
                    for (&watch, at) in &picks.by_watch {
                        if meets(&changes, watch) {
                            slots.extend(at.iter().copied());
                        }
                    }
                }
                why[0] = written as u64;
                why[1] = (released - written) as u64;
                why[2] = (slots.len() - released) as u64;
                false
            }
            _ => {
                slots.extend(host.buffer_slots());
                slots.extend(picks.slots.keys().copied());
                true
            }
        };

        if slots.len() > 1 {
            slots.sort_unstable();
            slots.dedup();
        }
        if all {
            why[3] = slots.len() as u64;
        }
        picks.seq = seq;
        picks.ended = ended;
        picks.passes += 1;

        for (count, n) in HEAP_PASS_WHY.iter().zip(why) {
            if n != 0 {
                count.fetch_add(n, Ordering::Relaxed);
            }
        }

        static GONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        let mut alive = slots.len() >= 64
            && !GONE.load(Ordering::Relaxed)
            && crate::Graphics::Descriptor::Host::device_removed().is_none();

        for (n, &index) in slots.iter().enumerate() {
            let _before = picks.take(index);

            let Some(handle) = heap.handle(index) else {
                continue;
            };
            let Some(view) = host.mirror(index, handle, true) else {
                continue;
            };

            if alive
                && (n & 63) == 63
                && let Some(reason) = crate::Graphics::Descriptor::Host::device_removed()
            {
                alive = false;
                GONE.store(true, Ordering::Relaxed);
                log_device_removed_batch(reason, index, &slots[n - 63..=n], heap);
            }

            if let Some((found, watch)) =
                crate::Graphics::Descriptor::Host::buffer_copy_watched(&view)
            {
                let copy = found.map(|((shadow, address, len), _)| {
                    (shadow.shared(), address, address + len)
                });
                picks.put(
                    index,
                    Picked {
                        copy,
                        watch,
                        entry: crate::Graphics::Descriptor::entry_at(handle),
                    },
                );
            }
        }

        let mut spans: Vec<(
            std::sync::Arc<crate::Graphics::Shadow::Shadow>,
            u64,
            u64,
            bool,
        )> = Vec::with_capacity(picks.spans.len());
        for span in picks.spans.values() {
            if let (Some(&from), Some(&to)) =
                (span.from.keys().next(), span.to.keys().next_back())
            {
                spans.push((span.shadow.clone(), from, to, true));
            }
        }
        (slots.len(), picks.views, spans)
    };

    if spans.iter().any(|(shadow, _, _, _)| shadow.unwatched()) {
        static WHOLE: std::sync::Mutex<Option<crate::Graphics::Host::FastMap<usize, u64>>> =
            std::sync::Mutex::new(None);
        let mut whole = WHOLE.lock().unwrap_or_else(|e| e.into_inner());
        let whole = whole.get_or_insert_with(Default::default);
        if whole.len() > 1024 {
            whole.retain(|_, &mut last| last >= frame);
        }
        const EVERY: u64 = 1;
        for (shadow, _, _, should_refresh) in &mut spans {
            if shadow.unwatched() {
                let key = shadow.id() as usize;
                match whole.get(&key) {
                    Some(&last) if frame < last + EVERY => *should_refresh = false,
                    _ => {
                        whole.insert(key, frame);
                    }
                }
            }
        }
    }

    for (shadow, from, to, should_refresh) in &spans {
        if *should_refresh {
            let len = to - from;
            shadow.refresh(list, *from, len, Ask::sized(Who::HeapViews, len));
        }
    }

    if slots_len != 0 {
        HEAP_PASS_VIEWS[0].fetch_add(slots_len as u64, Ordering::Relaxed);
    }
    if !spans.is_empty() {
        HEAP_PASS_VIEWS[1].fetch_add(spans.len() as u64, Ordering::Relaxed);
    }
    HEAP_BUFFER_PASSES.fetch_add(1, Ordering::Relaxed);
    let elapsed = started.elapsed();
    HEAP_BUFFER_MICROS.fetch_add(elapsed.as_micros() as u64, Ordering::Relaxed);

    static LOGGED: AtomicU64 = AtomicU64::new(0);
    let seen = LOGGED.load(Ordering::Relaxed);
    if u64::from(views) > seen + (seen >> 1) {
        LOGGED.store(u64::from(views), Ordering::Relaxed);
        tracing::debug!(
            slots = slots_len,
            views,
            copies = spans.len(),
            mb = spans.iter().map(|s| s.2 - s.1).sum::<u64>() >> 20,
            ms = elapsed.as_millis(),
            "buffer views picked by index: those of the heap made ready"
        );
    }
}

#[cold]
#[inline(never)]
fn log_dispatch_builder_dropped() {
    once!(
        "ray-tracing structure builder: a stage of guest is dispatched (its calls are not hooked), not run"
    );
}

#[cold]
#[inline(never)]
fn log_dispatch_missing_pipeline(pipeline: usize) {
    once!(
        pipeline = format_args!("{pipeline:#x}"),
        "dispatch: dropped, no host pipeline"
    );
}

#[cold]
#[inline(never)]
fn log_dispatch_graphics_pipeline() {
    once!("dispatch: dropped, with a graphics pipeline");
}

impl State {
    #[inline]
    pub(in crate::Graphics::Commands::Draw) fn heap_buffers(
        &mut self,
        list: &HostList,
    ) -> Option<u64> {
        let _zone = crate::Profiling::zone_fine!("draw: heap buffer views pass");
        let list_id = list.id();
        let fast =
            crate::Graphics::RenderFast::heap_table(&self.fast_tables[0], list_id, self.heaps);
        if let crate::Graphics::RenderFast::Fast::Answer(gpu) = fast {
            return Some(gpu);
        }

        let heap = if self.heaps[0] != 0 {
            let h0 = crate::Graphics::Descriptor::heap(self.heaps[0] as This);
            if !h0.samplers() {
                h0
            } else if self.heaps[1] != 0 {
                let h1 = crate::Graphics::Descriptor::heap(self.heaps[1] as This);
                if !h1.samplers() { h1 } else { return None }
            } else {
                return None;
            }
        } else if self.heaps[1] != 0 {
            let h1 = crate::Graphics::Descriptor::heap(self.heaps[1] as This);
            if !h1.samplers() { h1 } else { return None }
        } else {
            return None;
        };

        let host = heap.host()?;
        let gpu = host.strides_gpu()?;
        crate::Graphics::RenderFast::heap_table_fill(
            &mut self.fast_tables[0],
            fast,
            list_id,
            self.heaps,
            gpu,
        );
        let asked = (list_id, gpu);
        if self.heap_tables[0] == asked {
            return Some(gpu);
        }
        self.heap_tables[0] = asked;

        if let Some(buffer) = host.strides_buffer()
            && list.first_use(buffer.as_raw() as usize)
        {
            list.keep(buffer);
        }

        const ONCE: usize = usize::MAX - 0x5e;
        if !list.first_use(ONCE) {
            return Some(gpu);
        }

        static FRAME: AtomicU64 = AtomicU64::new(u64::MAX);
        let frame = crate::Graphics::Frame::current();
        if FRAME.load(Ordering::Relaxed) == frame || FRAME.swap(frame, Ordering::Relaxed) == frame {
            return Some(gpu);
        }

        heap_buffers_frame_pass(list, &heap, host, frame);
        Some(gpu)
    }

    pub(crate) fn dispatch(&mut self, list: &HostList, x: u32, y: u32, z: u32, threads: bool) {
        let pipeline = self.pipeline as This;
        if crate::Graphics::Pipeline::is_skipped(pipeline) {
            DROPPED.fetch_add(1, Ordering::Relaxed);
            return;
        }
        if crate::Graphics::Pipeline::is_builder(pipeline) {
            DROPPED.fetch_add(1, Ordering::Relaxed);
            log_dispatch_builder_dropped();
            return;
        }
        let Some(p) = crate::Graphics::Pipeline::host_pipeline(pipeline) else {
            log_dispatch_missing_pipeline(self.pipeline);
            DROPPED.fetch_add(1, Ordering::Relaxed);
            return;
        };
        if !p.compute {
            log_dispatch_graphics_pipeline();
            return;
        }

        crate::Graphics::CpuCost::dispatched(&p.name);
        if crate::Graphics::CpuCost::wants_targets() {
            let views = self.bound_views_text(true);
            crate::Graphics::CpuCost::targets(&p.name, &views);
        }
        if self.rt_shadow_left_out(p) {
            DROPPED.fetch_add(1, Ordering::Relaxed);
            return;
        }
        if x != 0 && y != 0 && z != 0 && self.replace_sky_miss(list, p) {
            return;
        }
        if !self.bind(list, p, true) {
            DROPPED.fetch_add(1, Ordering::Relaxed);
            return;
        }

        let [x, y, z] = if threads {
            groups_of(p, [x, y, z])
        } else {
            [x, y, z]
        };
        list.note_program(|| self.program_text("dispatch"));

        if x > crate::Graphics::Indirect::PART
            && let Some((param, dword)) = group_base(p)
        {
            // SAFETY: open command list with bound compute state and valid group-base root constant.
            unsafe {
                let mut base = 0;
                while base < x {
                    list.list.SetComputeRoot32BitConstant(param, base, dword);
                    list.list
                        .Dispatch((x - base).min(crate::Graphics::Indirect::PART), y, z);
                    base += crate::Graphics::Indirect::PART;
                }
                list.list.SetComputeRoot32BitConstant(param, 0, dword);
            }
            self.sent.forget(true, param);
        } else {
            // SAFETY: open command list with bound compute pipeline and resources.
            unsafe { list.list.Dispatch(x, y, z) };
        }

        DISPATCHED.fetch_add(1, Ordering::Relaxed);

        if x != 0
            && y != 0
            && z != 0
            && !crate::ShaderIr::Emit::hw_rt()
            && let Some(stage) = p.stages.first()
            && let Some(role) = crate::Graphics::Ambient::role_by_hash(&stage.shader.hash)
        {
            if role == crate::Graphics::Ambient::Role::Miss && self.maybe_fast_clamp_miss(list, p) {
            } else if (crate::Graphics::Ambient::on()
                || crate::Graphics::Ambient::neutral_level().is_some())
                && self.ambient_with(list, p, role, false)
            {
                self.host_pipeline = 0;
                self.host_roots[1] = 0;
                self.sent.begin(true);
            }
        }
    }

    #[inline]
    pub(in crate::Graphics::Commands::Draw) fn rt_shadow_left_out(&self, p: &HostPipeline) -> bool {
        crate::Graphics::Ambient::rt_shadow_skip()
            && p.stages
                .first()
                .is_some_and(|s| crate::Graphics::Ambient::is_rt_shadow_hash(&s.shader.hash))
    }

    #[inline]
    pub(in crate::Graphics::Commands::Draw) fn miss_layer(&self, p: &HostPipeline) -> u32 {
        let Some(stage) = p.stages.first() else {
            return u32::MAX;
        };
        let Some(used) = stage
            .meta()
            .used
            .iter()
            .find(|u| u.root == RootType::Constants)
        else {
            return u32::MAX;
        };
        match self.roots_ref(true).get(usize::from(used.slot)) {
            Some(Root::Constants(c)) => c.first().copied().unwrap_or(u32::MAX),
            _ => u32::MAX,
        }
    }

    #[inline]
    pub(in crate::Graphics::Commands::Draw) fn sky_miss_left_out(&self, p: &HostPipeline) -> bool {
        !crate::Graphics::Ambient::raymiss_keep()
            && p.stages
                .first()
                .and_then(|s| crate::Graphics::Ambient::role_by_hash(&s.shader.hash))
                == Some(crate::Graphics::Ambient::Role::Miss)
            && sky_miss_layer_left_out(self.miss_layer(p))
    }

    pub(in crate::Graphics::Commands::Draw) fn replace_sky_miss(
        &mut self,
        list: &HostList,
        p: &HostPipeline,
    ) -> bool {
        if !self.sky_miss_left_out(p) {
            return false;
        }
        if self.seed_left_out_miss(list, p) || self.fast_clear_left_out_miss(list, p) {
            return true;
        }
        // A missing view or failed replacement must not silently suppress the
        // original writer and let stale reflection data reach the next pass.
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(
                shader = p.stages.first().map(|s| s.shader.hash.as_str()).unwrap_or("unknown"),
                layer = self.miss_layer(p),
                "opaque reflection replacement unavailable; running the original ray-miss shader"
            );
        });
        false
    }

    pub(in crate::Graphics::Commands::Draw) fn find_miss_uav(
        &self,
        p: &HostPipeline,
    ) -> Option<(usize, u32)> {
        let used = &p.stages.first()?.meta().used;
        let roots = self.roots_ref(true);
        let resolve = |slot: u8, offset: u32| -> Option<(usize, u32)> {
            let Some(Root::Table(table)) = roots.get(usize::from(slot)) else {
                return None;
            };
            let raw = crate::Graphics::Descriptor::view(table + (u64::from(offset) << 2))?;
            let view = crate::Graphics::Descriptor::Host::placed_texture(&raw).unwrap_or(raw);
            let View::Unordered(resource, _, uav_desc) = view else {
                return None;
            };
            let host = crate::Graphics::Resource::host_resource(resource as This)?;
            // SAFETY: live D3D12 resource.
            let desc = unsafe { host.GetDesc() };
            let mip_slice = match uav_desc {
                Some(words) if words[1] == 4 => words[4],
                Some(_) => return None,
                None => 0,
            };
            if !crate::Graphics::ReflectFast::supports_reflection_uav(&desc, mip_slice) {
                return None;
            }
            Some((resource, mip_slice))
        };

        let preferred = crate::Graphics::Ambient::MISS_LIGHT;
        if used.iter().any(|u| {
            u.kind == ResourceType::Uav
                && u.root == RootType::Table
                && (u.slot, u.table_offset_dwords) == preferred
        }) && let Some(found) = resolve(preferred.0, preferred.1)
        {
            return Some(found);
        }

        for u in used {
            if u.kind == ResourceType::Uav
                && u.root == RootType::Table
                && (u.slot, u.table_offset_dwords) != preferred
                && let Some(found) = resolve(u.slot, u.table_offset_dwords)
            {
                return Some(found);
            }
        }
        None
    }

    pub(in crate::Graphics::Commands::Draw) fn miss_uav_gpu_handle(
        &mut self,
        list: &HostList,
        resource: This,
        mip_slice: u32,
    ) -> Option<D3D12_GPU_DESCRIPTOR_HANDLE> {
        if list.pass_state_left() {
            self.set_again(list);
        }
        let title_heap_ptr = self.heaps[0];
        if title_heap_ptr == 0 {
            return None;
        }
        let th = crate::Graphics::Descriptor::heap(title_heap_ptr as This);
        if th.samplers() {
            return None;
        }
        let host_heap = th.host()?;
        let tex = crate::Graphics::Resource::host_resource(resource)?;
        let tex_raw = tex.as_raw() as usize;

        if let Some(&(_, _, _, _, index)) = self.clear_uav_slots.iter().find(|&&(h, tr, fmt, mip, _)| {
            h == title_heap_ptr && tr == tex_raw && fmt == 26 && mip == mip_slice
        }) {
            self.ensure_heaps(list);
            return Some(host_heap.gpu_handle(index));
        }

        // SAFETY: live D3D12 resource.
        let desc = unsafe { tex.GetDesc() };
        if !crate::Graphics::ReflectFast::supports_reflection_uav(&desc, mip_slice) {
            return None;
        }

        self.ensure_heaps(list);
        let index = self.single(title_heap_ptr, host_heap)?;
        host_heap.uav_2d_at(index, tex, desc.Format, mip_slice);
        self.held.push(HeldResource(tex.clone()));
        self.clear_uav_slots
            .push((title_heap_ptr, tex_raw, desc.Format.0, mip_slice, index));
        Some(host_heap.gpu_handle(index))
    }

    #[inline]
    pub(in crate::Graphics::Commands::Draw) fn apply_reflect_effect(
        &mut self,
        effect: crate::Graphics::ReflectFast::ClearEffect,
    ) {
        use crate::Graphics::ReflectFast::ClearEffect;
        match effect {
            ClearEffect::None | ClearEffect::Preserved => {}
            ClearEffect::ComputeState => {
                self.host_roots[1] = 0;
                self.host_pipeline = 0;
                self.sent.begin(true);
            }
            ClearEffect::HeapChanged => {
                self.host_heaps = [0; 2];
                self.host_roots = [0; 2];
                self.host_pipeline = 0;
                self.sent.begin(false);
                self.sent.begin(true);
            }
        }
    }

    pub(in crate::Graphics::Commands::Draw) fn fast_clear_left_out_miss(
        &mut self,
        list: &HostList,
        p: &HostPipeline,
    ) -> bool {
        let mode = crate::Graphics::ReflectFast::fast_clear_mode_for(self.miss_layer(p));
        if mode == crate::Graphics::ReflectFast::FastClearMode::Off {
            return false;
        }
        let Some((resource, mip_slice)) = self.find_miss_uav(p) else {
            return false;
        };
        let in_heap_gpu = self.miss_uav_gpu_handle(list, resource as This, mip_slice);
        let effect = crate::Graphics::ReflectFast::clear_u31(
            list,
            resource as This,
            mip_slice,
            in_heap_gpu,
            Some(mode),
        );
        self.apply_reflect_effect(effect);
        effect != crate::Graphics::ReflectFast::ClearEffect::None
    }

    pub(in crate::Graphics::Commands::Draw) fn maybe_fast_clamp_miss(
        &mut self,
        list: &HostList,
        p: &HostPipeline,
    ) -> bool {
        let Some(cap) = crate::Graphics::ReflectFast::water_clamp_cap() else {
            return false;
        };
        let layer = self.miss_layer(p);
        if matches!(
            layer,
            crate::Graphics::Ambient::MISS_OPAQUE | crate::Graphics::Ambient::MISS_ALPHA
        ) {
            return false;
        }
        let Some((resource, mip_slice)) = self.find_miss_uav(p) else {
            return false;
        };
        let in_heap_gpu = self.miss_uav_gpu_handle(list, resource as This, mip_slice);
        let effect = crate::Graphics::ReflectFast::clamp_u31(
            list,
            resource as This,
            mip_slice,
            cap,
            in_heap_gpu,
        );
        self.apply_reflect_effect(effect);
        effect != crate::Graphics::ReflectFast::ClearEffect::None
    }

    pub(in crate::Graphics::Commands::Draw) fn seed_left_out_miss(
        &mut self,
        list: &HostList,
        p: &HostPipeline,
    ) -> bool {
        let mode = crate::Graphics::Ambient::reflect_miss_seed();
        if mode == crate::Graphics::Ambient::MissSeed::Off
            || !crate::Graphics::Ambient::on()
            || !crate::Graphics::Ambient::miss_seed_covers(mode, self.miss_layer(p))
        {
            return false;
        }
        if !self.bind(list, p, true) {
            return false;
        }
        let ran = self.ambient_with(list, p, crate::Graphics::Ambient::Role::Miss, true);
        if ran {
            self.host_pipeline = 0;
            self.host_roots[1] = 0;
            self.sent.begin(true);
        }
        ran
    }

    #[inline]
    pub(in crate::Graphics::Commands::Draw) fn built_slot_word(
        &self,
        slot: u8,
        table: u64,
        offset_dwords: u32,
        null_slot: u32,
    ) -> Option<u32> {
        let st = self.table_slots[1].get(usize::from(slot))?;
        if st.table != table {
            return None;
        }
        let built = match st.described {
            Described::Transient(_) => st.built.as_ref(),
            Described::Persistent(i) => self.persistent.get(i as usize)?.as_ref(),
            Described::None => return None,
        };
        if !built.made {
            return None;
        }
        let k = (offset_dwords >> 3) as usize;
        let word = *built.words.get(k)?;
        let special =
            crate::ShaderIr::Emit::CONSTANTS_IN_HEAP | crate::ShaderIr::Emit::BYTES_IN_HEAP;
        ((word & special) == 0 && word != null_slot).then_some(word)
    }

    #[inline]
    pub(in crate::Graphics::Commands::Draw) fn resolve_ambient_handle(
        &mut self,
        heap_key: usize,
        host_heap: &crate::Graphics::Descriptor::Host::HostHeap,
        slot: u8,
        table: u64,
        offset_dwords: u32,
        raw_view: &View,
    ) -> Option<D3D12_GPU_DESCRIPTOR_HANDLE> {
        if let Some(word) = self.built_slot_word(slot, table, offset_dwords, host_heap.title_null())
        {
            return Some(host_heap.gpu_handle(word));
        }
        let index = self.single(heap_key, host_heap)?;
        if let Some(res) = host_heap.make_held(index, raw_view) {
            self.held.push(HeldResource(res));
        }
        Some(host_heap.gpu_handle(index))
    }
}
