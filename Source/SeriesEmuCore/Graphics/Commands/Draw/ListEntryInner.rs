use super::*;

impl State {
    #[allow(clippy::too_many_arguments)]
    pub(in crate::Graphics::Commands::Draw) fn list_entry_inner(
        &mut self,
        list: &HostList,
        title: Option<u32>,
        host: &crate::Graphics::Descriptor::Host::HostHeap,
        heap_key: usize,
        staged_here: bool,
        handle: u64,
        record: Option<crate::Graphics::Descriptor::Record>,
        kind: ResourceType,
        read: bool,
        kept: Option<(Own, u32)>,
    ) -> Option<Entry> {
        use crate::Graphics::Descriptor::Stage::{self, Found, Got};

        let kept_as = |own: Own| kept.and_then(|(was, word)| (was == own).then_some(word));

        if title.is_none() {
            crate::Graphics::CpuCost::entry_way(3);
            return Some(Entry {
                word: host.title_null(),
                owed: false,
                lasts: Lasts::List,
                own: Own::None,
            });
        }

        if staged_here
            && let Some(r) = &record
            && let Some(q) = Stage::quick(r)
            && let Some(n) = Stage::numbered(q.index)
            && self.seen.named.test(n)
        {
            let ready = self.seen.ready(list, n, kind, q.texture);
            if ready.is_some() || !read {
                count_view(if q.carried {
                    Sight::Carried
                } else {
                    Sight::Table
                });
                count_view(Sight::Repeat);
                crate::Graphics::CpuCost::entry_way(0);
                return Some(Entry {
                    word: q.index,
                    owed: ready.is_none(),
                    lasts: ready.unwrap_or(Lasts::Counts),
                    own: Own::None,
                });
            }
        }

        let after = |view: &View, staged: Option<&Stage::Taken>| {
            if read {
                crate::Graphics::CpuCost::timed(crate::Graphics::CpuCost::ENTRY_READY, || {
                    readable(list, kind, view, staged)
                })
            } else {
                None
            }
        };

        let view = match record {
            Some(r) if staged_here => match crate::Graphics::CpuCost::timed(
                crate::Graphics::CpuCost::ENTRY_TAKE,
                || Stage::take(&r, &self.live),
            ) {
                Got::Staged(taken) => {
                    crate::Graphics::CpuCost::entry_way(1);
                    let index = taken.index();
                    let n = Stage::numbered(index);
                    count_view(match (taken.made, taken.found) {
                        (true, _) => Sight::Made,
                        (false, Found::Table) => Sight::Table,
                        (false, Found::Carried) => Sight::Carried,
                        (false, Found::Fallback) => Sight::Fallback,
                    });
                    if let Some(n) = n {
                        if self.seen.named.test(n) {
                            count_view(Sight::Repeat);
                        } else {
                            count_view(Sight::First);
                            self.seen.named.set(n);
                        }
                    } else {
                        count_view(Sight::First);
                    }
                    let texture = crate::Graphics::Descriptor::Host::is_texture_view(taken.view());
                    let mut ready = n.and_then(|n| self.seen.ready(list, n, kind, texture));
                    if ready.is_none()
                        && let Some(steady) = after(taken.view(), Some(&taken))
                        && let Some(n) = n
                    {
                        self.seen.made_ready(list, n, steady);
                        ready = Some(steady.lasts());
                    }
                    return Some(Entry {
                        word: index,
                        owed: ready.is_none(),
                        lasts: ready.unwrap_or(Lasts::Counts),
                        own: Own::None,
                    });
                }
                Got::Direct(view) | Got::Other(view) => {
                    crate::Graphics::CpuCost::entry_way(4);
                    Some(view)
                }
                Got::Refused(view) => {
                    crate::Graphics::CpuCost::entry_way(4);
                    let index = match kept_as(Own::Refused) {
                        Some(index) => index,
                        None => {
                            let index = self.single(heap_key, host)?;
                            host.make_null_for(index, &view);
                            index
                        }
                    };
                    let steady = after(&view, None);
                    return Some(Entry {
                        word: index,
                        owed: steady.is_none(),
                        lasts: lasts_of(steady),
                        own: Own::Refused,
                    });
                }
                Got::Gone => None,
            },
            _ => {
                crate::Graphics::CpuCost::entry_way(2);
                crate::Graphics::Descriptor::view(handle)
            }
        };

        let constants = |word: u32| {
            Some(Entry {
                word,
                owed: false,
                lasts: Lasts::List,
                own: Own::Place,
            })
        };

        if matches!(view, Some(View::Constant(..)))
            && let Some(word) = kept_as(Own::Place)
        {
            return constants(word);
        }
        match view {
            Some(View::Constant(address, size)) if address == 0 || size == 0 => {
                let index = self.null_constants(heap_key, host)?;
                constants(index)
            }
            Some(View::Constant(address, size)) => {
                match table_constants(list, host, &mut self.memo, address, size) {
                    Some(Constants::InHeap(units)) => {
                        constants(crate::ShaderIr::Emit::CONSTANTS_IN_HEAP | units)
                    }
                    Some(Constants::At(buffer, offset)) => {
                        let index = self.single(heap_key, host)?;
                        host.raw_at(
                            index,
                            &buffer,
                            offset,
                            u64::from(size).next_multiple_of(256),
                        );
                        constants(index)
                    }
                    None => Some(Entry {
                        word: host.title_null(),
                        owed: false,
                        lasts: Lasts::List,
                        own: Own::None,
                    }),
                }
            }
            Some(view) => {
                let index = match kept_as(Own::View) {
                    Some(index) => index,
                    None => {
                        let index = self.single(heap_key, host)?;
                        if let Some(resource) = host.make_held(index, &view) {
                            self.held.push(HeldResource(resource));
                        }
                        index
                    }
                };
                let steady = after(&view, None);
                Some(Entry {
                    word: index,
                    owed: steady.is_none(),
                    lasts: lasts_of(steady),
                    own: Own::View,
                })
            }
            None => {
                once!("table entry: one its layout names holds no view, it is given the null slot");
                Some(Entry {
                    word: host.title_null(),
                    owed: false,
                    lasts: Lasts::List,
                    own: Own::None,
                })
            }
        }
    }

    #[inline]
    pub(in crate::Graphics::Commands::Draw) fn view_entry(
        &mut self,
        list: &HostList,
        host: &crate::Graphics::Descriptor::Host::HostHeap,
        heap_key: usize,
        handle: u64,
        kind: ResourceType,
    ) -> Option<u32> {
        let Some(view) = crate::Graphics::Descriptor::view(handle) else {
            return Some(host.title_null());
        };
        let index = self.single(heap_key, host)?;
        if let Some(resource) = host.make_held(index, &view) {
            self.held.push(HeldResource(resource));
        }
        readable(list, kind, &view, None);
        crate::Graphics::TableFill::add(crate::Graphics::TableFill::N::ByteViews, 1);
        Some(index)
    }

    #[inline]
    pub(in crate::Graphics::Commands::Draw) fn twin_entry(
        &mut self,
        list: &HostList,
        host: &crate::Graphics::Descriptor::Host::HostHeap,
        heap_key: usize,
        view: &View,
        twin: &View,
        kind: ResourceType,
    ) -> Option<u32> {
        let index = self.single(heap_key, host)?;
        if let Some(resource) = host.make_held(index, twin) {
            self.held.push(HeldResource(resource));
        }
        readable(list, kind, view, None);
        crate::Graphics::Halves::add(crate::Graphics::Halves::N::Twins, 1);
        Some(index)
    }

    #[inline]
    pub(in crate::Graphics::Commands::Draw) fn null_constants(
        &mut self,
        heap_key: usize,
        host: &crate::Graphics::Descriptor::Host::HostHeap,
    ) -> Option<u32> {
        if let Some(&index) = self.list_views.get(&(heap_key, 0)) {
            return Some(index);
        }
        let index = self.single(heap_key, host)?;
        host.null_raw_at(index);
        self.list_views.insert((heap_key, 0), index);
        Some(index)
    }

    #[inline]
    pub(in crate::Graphics::Commands::Draw) fn single(
        &mut self,
        heap_key: usize,
        host: &crate::Graphics::Descriptor::Host::HostHeap,
    ) -> Option<u32> {
        if self.singles.0 != heap_key {
            self.singles.0 = heap_key;
            self.singles.1.clear();
        }
        if let Some(index) = self.singles.1.pop() {
            return Some(index);
        }
        let (first, n) = match host.dynamic(SINGLES_AT_ONCE) {
            Some(first) => (first, SINGLES_AT_ONCE),
            None => (host.dynamic(1)?, 1),
        };
        self.dynamic.push((heap_key, first, n));
        self.singles.1.extend((first + 1..first + n).rev());
        Some(first)
    }

    pub(in crate::Graphics::Commands::Draw) fn bound_views_text(
        &self,
        compute: bool,
    ) -> Vec<String> {
        let Some(p) = crate::Graphics::Pipeline::host_pipeline(self.pipeline as This) else {
            return vec!["no host pipeline".into()];
        };
        let mut out = Vec::new();
        for stage in &p.stages {
            for u in &stage.meta().used {
                let what = match (u.root, self.roots_ref(compute).get(usize::from(u.slot))) {
                    (RootType::Table, Some(Root::Table(table))) => {
                        let handle = table + (u64::from(u.table_offset_dwords) << 2);
                        bound_view_text(crate::Graphics::Descriptor::view(handle).as_ref())
                    }
                    (root, _) => format!("{root:?}"),
                };
                out.push(format!(
                    "{} {:?} s{}+{}: {what}",
                    stage.shader.hash, u.kind, u.slot, u.table_offset_dwords
                ));
            }
        }
        out
    }

    #[inline]
    pub(in crate::Graphics::Commands::Draw) fn before_shown_target(
        &self,
        list: &HostList,
        triangle: bool,
    ) {
        if self.depth != 0 {
            return;
        }
        let &[target] = self.targets.as_slice() else {
            return;
        };
        let Some(p) = crate::Graphics::Pipeline::host_pipeline(self.pipeline as This) else {
            return;
        };
        if p.compute || p.mesh {
            return;
        }
        crate::Graphics::Hudless::before_target_draw(list, target as This, p, triangle);
    }

    pub(crate) fn draw(
        &mut self,
        list: &HostList,
        vertices: u32,
        instances: u32,
        first: u32,
        first_instance: u32,
    ) {
        if self.masked_out() {
            return;
        }
        if crate::Graphics::Hudless::wanted() {
            self.before_shown_target(list, vertices == 3 && instances == 1);
        }
        let ready = self.prepare(list, false);

        let rects = self.topology == RECTANGLES && !self.completes_rects();
        let ran = ready && (!rects || self.rectangles(list, vertices, first));
        if rects {
            self.input_vertex = None;
        }
        if ran {
            let (count, from) = if rects {
                ((vertices / 3) * 6, 0)
            } else {
                (vertices, first)
            };
            list.note_program(|| self.program_text("draw"));
            // SAFETY: open command list with bound pipeline and input state.
            unsafe {
                list.list
                    .DrawInstanced(count, instances, from, first_instance);
                crate::System::DebugMode::record_draw();
            }
            DRAWN.fetch_add(1, Ordering::Relaxed);
        }
        self.queried(list, ran);
        if !ran {
            DROPPED.fetch_add(1, Ordering::Relaxed);
        }
    }

    #[inline]
    pub(crate) fn queried(&self, list: &HostList, ran: bool) {
        if !list.queries().open() {
            return;
        }
        crate::Graphics::Query::drawn(list, ran, || {
            match crate::Graphics::Pipeline::host_pipeline(self.pipeline as This) {
                Some(p) if ran => {
                    let st = p.state_str();
                    format!(
                        "{}; {} colour targets, depth target {}",
                        if st.is_empty() { "no state" } else { st },
                        self.targets.len(),
                        self.depth != 0
                    )
                }
                _ => "not drawn".to_owned(),
            }
        });
    }

    #[inline(always)]
    pub(in crate::Graphics::Commands::Draw) fn completes_rects(&self) -> bool {
        crate::Graphics::Pipeline::host_pipeline(self.pipeline as This).is_some_and(|p| p.rects)
    }

    pub(in crate::Graphics::Commands::Draw) fn rectangles(
        &self,
        list: &HostList,
        count: u32,
        first: u32,
    ) -> bool {
        let Some(p) = crate::Graphics::Pipeline::host_pipeline(self.pipeline as This) else {
            return false;
        };
        let mut active_slots = 0u32;
        for e in &p.inputs {
            if !e.per_instance && e.slot < 32 {
                active_slots |= 1u32 << e.slot;
            }
        }
        let rects = u64::from(count / 3);
        let mut mask = active_slots;
        while mask != 0 {
            let slot = mask.trailing_zeros();
            mask &= mask - 1;
            let mut inline_elements = [(0u32, 0u32); 8];
            let mut inline_len = 0usize;
            let mut overflow_elements: Vec<(u32, u32)> = Vec::new();
            for e in p.inputs.iter().filter(|e| e.slot == slot && !e.per_instance) {
                if overflow_elements.is_empty() && inline_len < inline_elements.len() {
                    inline_elements[inline_len] = (e.offset, e.format);
                    inline_len += 1;
                } else {
                    if overflow_elements.is_empty() {
                        overflow_elements.reserve(inline_len + 4);
                        overflow_elements.extend_from_slice(&inline_elements[..inline_len]);
                    }
                    overflow_elements.push((e.offset, e.format));
                }
            }
            let v = self.vertex[slot as usize];
            let stride = u64::from(v.stride);
            let from = v.address + u64::from(first) * stride;
            let src_bytes = rects * 3 * stride;
            if v.address == 0
                || stride == 0
                || u64::from(first + count) * stride > u64::from(v.size)
                || crate::Graphics::Shadow::find(from, src_bytes).is_none()
            {
                once!(slot, "rectangles: vertices outside their buffer, not drawn");
                return false;
            }

            if crate::Graphics::Regions::touches_owned(from as usize, src_bytes as usize) {
                crate::Graphics::Regions::refused(
                    crate::Graphics::Regions::Refused::Rects,
                    from as usize,
                    src_bytes as usize,
                );
                return false;
            }
            let dst_bytes = rects * 6 * stride;
            let Some((gpu, to)) = list.scratch(dst_bytes) else {
                return false;
            };

            let address = from;
            let from = crate::Graphics::Pieces::readable(
                from,
                src_bytes,
                crate::Graphics::Pieces::Reader::Rects,
            );

            if crate::Graphics::Pieces::holds(from, 1) {
                once!(
                    slot,
                    "rectangles: vertices at a piece's address with no piece, not drawn"
                );
                return false;
            }

            let system_copy = from != address;
            let (from, to, stride) = (from as usize, to as usize, stride as usize);
            let n = rects as usize;
            list.defer_host_read(from as *const u8, n * 3 * stride, move || {
                let _mapped = crate::Graphics::Watch::title_memory_reading(from, n * 3 * stride);
                let elements: &[(u32, u32)] = if overflow_elements.is_empty() {
                    &inline_elements[..inline_len]
                } else {
                    &overflow_elements
                };
                // SAFETY: scratch memory is owned by the command list.
                let dst = unsafe { std::slice::from_raw_parts_mut(to as *mut u8, n * 6 * stride) };
                if system_copy {
                    thread_local! {
                        static RECT_SRC_SCRATCH: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
                    }
                    RECT_SRC_SCRATCH.with_borrow_mut(|src| {
                        let need = n * 3 * stride;
                        src.clear();
                        src.resize(need, 0);
                        if crate::Graphics::SafeCopy::copy_known(
                            from as *const u8,
                            src.as_mut_ptr(),
                            need,
                        ) {
                            crate::Graphics::Primitive::expand_rects(src, dst, stride, elements);
                        } else {
                            dst.fill(0);
                            crate::Graphics::Pieces::rects_gone();
                        }
                    });
                    return;
                }
                // SAFETY: vertices lie in a validated title buffer.
                let src = unsafe { std::slice::from_raw_parts(from as *const u8, n * 3 * stride) };
                crate::Graphics::Primitive::expand_rects(src, dst, stride, elements);
            });
            let view = D3D12_VERTEX_BUFFER_VIEW {
                BufferLocation: gpu,
                SizeInBytes: dst_bytes as u32,
                StrideInBytes: v.stride,
            };
            // SAFETY: open command list; view points to live scratch memory.
            unsafe { list.list.IASetVertexBuffers(slot, Some(&[view])) };
        }
        true
    }
}
