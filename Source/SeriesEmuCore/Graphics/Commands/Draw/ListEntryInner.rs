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
        let count = |_what: usize| {
        };
        let (
            staged_kind,
            constant_kind,
            single_kind,
            null_kind,
            elsewhere_kind,
            constant_made_kind,
        ) = (0, 0, 0, 0, 0, 0);

        let kept_as = |own: Own| kept.and_then(|(was, word)| (was == own).then_some(word));

        let as_constants = || {
        };
        if title.is_none() {
            count(null_kind);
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
                count(staged_kind);
                as_constants();
                crate::Graphics::CpuCost::entry_way(0);
                let lasts = ready.unwrap_or(Lasts::Counts);
                return Some(Entry {
                    word: q.index,
                    owed: ready.is_none(),
                    lasts,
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

        let null_read = |_view: &View| {
        };
        let view = match record {
            Some(r) if staged_here => match crate::Graphics::CpuCost::timed(
                crate::Graphics::CpuCost::ENTRY_TAKE,
                || Stage::take(&r, &self.live),
            ) {
                Got::Staged(taken) => {
                    crate::Graphics::CpuCost::entry_way(1);
                    let why = 0;
                    let index = taken.index();
                    let n = Stage::numbered(index);
                    count_view(match (taken.made, taken.found) {
                        (true, _) => Sight::Made,
                        (false, Found::Table) => Sight::Table,
                        (false, Found::Carried) => Sight::Carried,
                        (false, Found::Fallback) => Sight::Fallback,
                    });
                    match n {
                        Some(n) if self.seen.named.test(n) => count_view(Sight::Repeat),
                        _ => {
                            count_view(Sight::First);
                            if let Some(n) = n {
                                self.seen.named.set(n);
                            }
                        }
                    }
                    let texture = crate::Graphics::Descriptor::Host::is_texture_view(taken.view());

                    if !n.is_some_and(|n| self.seen.ready(list, n, kind, texture).is_some())
                        && let Some(steady) = after(taken.view(), Some(&taken))
                        && let Some(n) = n
                        && why == 0
                    {
                        self.seen.made_ready(list, n, steady);
                    }

                    let ready = n.and_then(|n| self.seen.ready(list, n, kind, texture));
                    count(staged_kind);
                    as_constants();
                    let lasts = ready.unwrap_or(Lasts::Counts);
                    return Some(Entry {
                        word: index,
                        owed: ready.is_none(),
                        lasts,
                        own: Own::None,
                    });
                }
                Got::Direct(view) | Got::Other(view) => {
                    crate::Graphics::CpuCost::entry_way(4);
                    Some(view)
                }
                Got::Refused(view) => {
                    crate::Graphics::CpuCost::entry_way(4);
                    null_read(&view);
                    let index = match kept_as(Own::Refused) {
                        Some(index) => index,
                        None => {
                            let index = self.single(heap_key, host)?;
                            host.make_null_for(index, &view);
                            index
                        }
                    };
                    let steady = after(&view, None);
                    count(single_kind);
                    as_constants();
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
                let view = crate::Graphics::Descriptor::view(handle);
                if record.is_some()
                    && view
                        .as_ref()
                        .is_some_and(|v| !matches!(v, View::Constant(..)))
                {
                    count(elsewhere_kind);
                }
                view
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
            count(constant_kind);
            return constants(word);
        }
        match view {
            Some(View::Constant(address, size)) if address == 0 || size == 0 => {
                let index = self.null_constants(heap_key, host)?;
                count(constant_kind);
                constants(index)
            }

            Some(View::Constant(address, size)) => {
                match table_constants(list, host, &mut self.memo, address, size) {
                    Some(Constants::InHeap(units)) => {
                        count(constant_kind);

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
                        count(constant_kind);
                        count(constant_made_kind);
                        constants(index)
                    }
                    None => {
                        count(null_kind);
                        Some(Entry {
                            word: host.title_null(),
                            owed: false,
                            lasts: Lasts::List,
                            own: Own::None,
                        })
                    }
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
                null_read(&view);
                let steady = after(&view, None);
                count(single_kind);
                as_constants();
                Some(Entry {
                    word: index,
                    owed: steady.is_none(),
                    lasts: lasts_of(steady),
                    own: Own::View,
                })
            }
            None => {
                once!("table entry: one its layout names holds no view, it is given the null slot");
                count(null_kind);
                Some(Entry {
                    word: host.title_null(),
                    owed: false,
                    lasts: Lasts::List,
                    own: Own::None,
                })
            }
        }
    }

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

    pub(in crate::Graphics::Commands::Draw) fn single(
        &mut self,
        heap_key: usize,
        host: &crate::Graphics::Descriptor::Host::HostHeap,
    ) -> Option<u32> {
        if self.singles.0 != heap_key {
            self.singles = (heap_key, Vec::new());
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


    pub(in crate::Graphics::Commands::Draw) fn bound_views_text(&self, compute: bool) -> Vec<String> {
        let Some(p) = crate::Graphics::Pipeline::host_pipeline(self.pipeline as This) else {
            return vec!["no host pipeline".into()];
        };
        let mut out = Vec::new();
        for stage in &p.stages {
            for u in &stage.meta().used {
                let what = match (u.root, self.roots_ref(compute).get(usize::from(u.slot))) {
                    (RootType::Table, Some(Root::Table(table))) => {
                        let handle = table + u64::from(u.table_offset_dwords) * 4;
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


    pub(in crate::Graphics::Commands::Draw) fn before_shown_target(&self, list: &HostList, triangle: bool) {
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
                (vertices / 3 * 6, 0)
            } else {
                (vertices, first)
            };
            list.note_program(|| self.program_text("draw"));
            // SAFETY: an open list with everything set.
            unsafe {
                list.list
                    .DrawInstanced(count, instances, from, first_instance)
            };
            DRAWN.fetch_add(1, Ordering::Relaxed);
        }
        self.queried(list, ran);
        if !ran {
            DROPPED.fetch_add(1, Ordering::Relaxed);
        }
    }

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

    pub(in crate::Graphics::Commands::Draw) fn completes_rects(&self) -> bool {
        crate::Graphics::Pipeline::host_pipeline(self.pipeline as This).is_some_and(|p| p.rects)
    }

    pub(in crate::Graphics::Commands::Draw) fn rectangles(&self, list: &HostList, count: u32, first: u32) -> bool {
        let Some(p) = crate::Graphics::Pipeline::host_pipeline(self.pipeline as This) else {
            return false;
        };
        let rects = u64::from(count / 3);
        for slot in 0..32 {
            let elements: Vec<(u32, u32)> = p
                .inputs
                .iter()
                .filter(|e| e.slot == slot && !e.per_instance)
                .map(|e| (e.offset, e.format))
                .collect();
            if elements.is_empty() {
                continue;
            }
            let v = self.vertex[slot as usize];
            let stride = u64::from(v.stride);
            let from = v.address + u64::from(first) * stride;
            if v.address == 0
                || stride == 0
                || u64::from(first + count) * stride > u64::from(v.size)
                || crate::Graphics::Shadow::find(from, rects * 3 * stride).is_none()
            {
                once!(slot, "rectangles: vertices outside their buffer, not drawn");
                return false;
            }

            if crate::Graphics::Regions::touches_owned(from as usize, (rects * 3 * stride) as usize) {
                crate::Graphics::Regions::refused(
                    crate::Graphics::Regions::Refused::Rects,
                    from as usize,
                    (rects * 3 * stride) as usize,
                );
                return false;
            }
            let Some((gpu, to)) = list.scratch(rects * 6 * stride) else {
                return false;
            };

            let address = from;
            let from = crate::Graphics::Pieces::readable(
                from,
                rects * 3 * stride,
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
                // SAFETY: the scratch memory is the list's.
                let dst = unsafe { std::slice::from_raw_parts_mut(to as *mut u8, n * 6 * stride) };
                if system_copy {
                    let mut src = vec![0u8; n * 3 * stride];
                    if crate::Graphics::SafeCopy::copy_known(
                        from as *const u8,
                        src.as_mut_ptr(),
                        src.len(),
                    ) {
                        crate::Graphics::Primitive::expand_rects(&src, dst, stride, &elements);
                    } else {
                        dst.fill(0);
                        crate::Graphics::Pieces::rects_gone();
                    }
                    return;
                }
                // SAFETY: the vertices lie in a title buffer (checked when

                let src = unsafe { std::slice::from_raw_parts(from as *const u8, n * 3 * stride) };
                crate::Graphics::Primitive::expand_rects(src, dst, stride, &elements);
            });
            let view = D3D12_VERTEX_BUFFER_VIEW {
                BufferLocation: gpu,
                SizeInBytes: (rects * 6 * stride as u64) as u32,
                StrideInBytes: v.stride,
            };
            // SAFETY: an open list; the view names live scratch memory.
            unsafe { list.list.IASetVertexBuffers(slot, Some(&[view])) };
        }
        true
    }

    
}
