use super::*;

impl<'a> Lower<'a> {

    #[inline]
    pub(in crate::ShaderIr::Emit::Lower) fn def_block_of(&self, v: Value) -> Option<usize> {
        let b = *self.def_block.get(v.0 as usize)?;
        (b != u32::MAX).then_some(b as usize)
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::ShaderIr::Emit::Lower) fn new(
        x: &'a Parts<'a>,
        max_val: usize,
        readers: &'a Readers,
        phi_at: &'a FxMap<Value, (usize, usize)>,
        def_block: &'a [u32],
        left_sites: &'a [crate::ShaderIr::IrCore::Left],
        sections: &'a [HashMap<usize, super::super::Wave::Section>],
        section_out: &'a FxSet<Value>,
        bad: &'a FxMap<Value, Why>,
        ask: &'a FxSet<usize>,
        together: &'a FxSet<usize>,
        wavewise: &'a FxSet<usize>,
        rq: &'a RayQuery::Plan,
    ) -> Self {
        let p = x.p;
        let mut s = Shader::new(x.native.stage == HwStage::Ps);
        s.inputs = x.inputs.clone();
        s.outputs = x.outputs.clone();
        let quad_mask = s.pixel && QUAD_MASK.get();
        if quad_mask && !s.inputs.iter().any(|e| e.kind == 3) {
            let row = s
                .inputs
                .iter()
                .filter_map(|e| e.row)
                .map(|r| r + 1)
                .max()
                .unwrap_or(0);
            s.inputs.push(SigElement {
                name: "SV_Position".into(),
                index: 0,
                kind: 3,
                comp: 9,
                interp: 4,
                row: Some(row),
                col: 0,
                cols: 4,
                usage: 0,
                half: false,
            });
        }
        if !quad_mask && early_depth(&x.native.io, &x.outputs) {
            s.flags |= Flags::EARLY_DEPTH;
        }
        let pops = matches!(
            x.native.io,
            StageIo::Ps {
                rsrc2,
                db_shader_control,
                ..
            } if (rsrc2 & (1 << 25)) != 0 || (db_shader_control & (1 << 16)) != 0
        );
        s.ordered_views = pops || crate::ShaderIr::Emit::ByHash::current_lowering().ordered_views;

        let rq_ref = rq;
        let insts = || {
            p.blocks.iter().enumerate().flat_map(move |(b, blk)| {
                blk.insts
                    .iter()
                    .enumerate()
                    .filter(move |&(i, _)| !rq_ref.is_eliminated(b, i))
                    .map(|(_, inst)| inst)
            })
        };
        let writes_uavs = insts().any(|i| {
            matches!(i.fields, Fields::Image { .. } | Fields::Buffer { .. })
                && (i.name().contains("store") || i.name().contains("atomic"))
        });
        let mut console_lanes = false;

        let mut split_lds = false;

        let mut lds_meet: Option<(Vec<bool>, Vec<Meetings>)> = None;

        let mut lds_left = LdsLeft::default();

        let mut exchange: Option<(u32, bool, Vec<bool>)> = None;

        let mut split_wave = false;

        let mut halves: Option<u32> = None;

        let mut alike: Option<super::super::Alike::Alike> = None;
        let mut batch_slots: Option<(u32, u32)> = None;
        let mut gone_slot: Option<u32> = None;
        if let StageIo::Cs(cs) = x.native.io {
            s.threads = Some(cs.threads);
            let by_hash_own = crate::ShaderIr::Emit::ByHash::current_lowering().own_barriers;
            s.lds_dwords = by_hash_own.unwrap_or_else(|| crate::ShaderIr::Emit::ByHash::lds_bytes(&x.native.code, &cs) / 4);
            let use_own_barriers = OWN_BARRIERS.get() || by_hash_own.is_some();
            let has_barrier = p
                .blocks
                .iter()
                .flat_map(|b| &b.insts)
                .any(|i| i.name() == "s_barrier");

            let has_lane_const = lane_constant_masks(x.st);
            console_lanes = insts().any(|i| {
                let n = i.name();
                implicit_derivatives(n)
                    || n.starts_with("ds_swizzle")
                    || n.contains("permute")
                    || n.starts_with("v_mbcnt")
                    || matches!(n, "v_readlane_b32" | "v_writelane_b32")
                    || matches!(&i.fields, Fields::Valu(v) if v.dpp.is_some())
                    || reads_mask_as_data(x.st, i)
            }) || has_lane_const
                || !x.st.wide.is_empty();
            let mut wave = if x.native.wave64 { 64 } else { 32 };
            let group = cs.threads.iter().product::<u32>();
            let one_wave = group <= wave;

            if wave == 64 && host_uses_wave32() && (console_lanes || one_wave && s.lds_dwords > 0) {
                let crosses = insts().any(|i| {
                    let n = i.name();
                    n.starts_with("v_mbcnt")
                        || matches!(n, "v_readlane_b32" | "v_writelane_b32")
                        || n.starts_with("ds_permute")
                        || reads_mask_as_data(x.st, i)
                }) || has_lane_const
                    || !x.st.wide.is_empty();
                if !crosses && (s.lds_dwords == 0 || group <= 32) {
                    wave = 32;
                } else {
                    let lds = |i: &Inst| {
                        matches!(i.fields, Fields::Ds { .. })
                            && !(i.name().starts_with("ds_swizzle") || i.name().contains("permute"))
                    };

                    alike = (crate::ShaderIr::Emit::ByHash::current_lowering().alike && group <= 64)
                        .then(|| crate::ShaderIr::Emit::Alike::find(p, x.st, &x.res.waterfall.reads))
                        .flatten();
                    let every = match &alike {
                        Some(a) => Some(a.all.clone()),
                        None if group > 64 => all_group_blocks(p, x.st),
                        None => all_lane_blocks(x.st),
                    };
                    if let Some(all) = every {
                        let within = |blocks: &[bool]| {
                            p.blocks.iter().enumerate().all(|(b, blk)| {
                                blk.insts.iter().enumerate().all(|(i, inst)| {
                                    rq_ref.is_eliminated(b, i)
                                        || !lds(inst)
                                        || blocks.get(b).copied().unwrap_or(false)
                                })
                            })
                        };
                        let split = s.lds_dwords > 0 && group > 32;
                        let mut lds_ok = !split || within(&all);

                        let tests = own_loop_tests(x.st).unwrap_or_default();
                        let once: Vec<bool> = all
                            .iter()
                            .enumerate()
                            .map(|(b, &a)| a && !tests.get(b).copied().unwrap_or(false))
                            .collect();
                        let split_outside_once = split && !within(&once);
                        if split_outside_once {
                            let lane = half_lane(p, x.native);
                            if let Some(meet) = lds_meetings(p, x.st, &once, lane) {
                                lds_meet = Some((once, meet));
                                lds_ok = true;
                            } else if !lds_ok && let Some(meet) = lds_meetings(p, x.st, &all, lane)
                            {
                                lds_meet = Some((all.clone(), meet));
                                lds_ok = true;
                            }
                        }

                        let own_barriers = use_own_barriers
                            && LOCAL_WAVES.get()
                            && has_barrier
                            && (!lds_ok || (split_outside_once && lds_meet.is_none()));
                        if !lds_ok && !own_barriers {
                            for (b, blk) in p.blocks.iter().enumerate() {
                                if !all.get(b).copied().unwrap_or(false)
                                    && blk
                                        .insts
                                        .iter()
                                        .enumerate()
                                        .any(|(i, inst)| !rq_ref.is_eliminated(b, i) && lds(inst))
                                {
                                    need(b);
                                }
                            }
                        }
                        let waves = group.div_ceil(64);

                        let exchange_dwords = if crosses && !LOCAL_WAVES.get() && group > 32 {
                            2 * waves
                        } else {
                            0
                        };
                        let exchange_fits = exchange_dwords == 0
                            || s.lds_dwords.saturating_add(exchange_dwords) <= MAX_LDS_DWORDS;
                        if (lds_ok || own_barriers) && exchange_fits {
                            wave = 32;
                            split_lds = s.lds_dwords > 0 && group > 32 && !own_barriers;
                            if split_lds {
                                let (blocks, meet) = match &lds_meet {
                                    Some((blocks, meet)) => (&blocks[..], Some(&meet[..])),
                                    None => (&all[..], None),
                                };
                                lds_left = lds_left_out(p, x.st, blocks, meet, sections);
                            }
                            if crosses {
                                exchange = Some((s.lds_dwords, group <= 32, all));
                                s.lds_dwords += exchange_dwords;
                            }
                        }
                    }
                }
            }
            split_wave = wave == 32 && x.native.wave64;
            let needs_halves_counter = !use_own_barriers
                || (group > 32
                    && (!LOCAL_WAVES.get() || (cs.threads[0] % 32 != 0 && group % 32 != 0)));
            if split_wave && needs_halves_counter && s.lds_dwords < MAX_LDS_DWORDS {
                halves = Some(s.lds_dwords);
                s.lds_dwords += 1;
            }

            if group > 32 && crate::ShaderIr::IrCore::gone_on() && !left_sites.is_empty() {
                let gone_dwords = group.div_ceil(32);
                if s.lds_dwords.saturating_add(gone_dwords) <= MAX_LDS_DWORDS {
                    gone_slot = Some(s.lds_dwords);
                    s.lds_dwords += gone_dwords;
                }
            }

            if exchange.is_some() && !LOCAL_WAVES.get() && group > 32 {
                let most = p
                    .blocks
                    .iter()
                    .map(|blk| {
                        blk.insts
                            .iter()
                            .filter(|i| i.name() == "v_readlane_b32")
                            .count()
                    })
                    .max()
                    .unwrap_or(0) as u32;
                let waves = group.div_ceil(64);
                if most > 1
                    && let Some(extra) = most.checked_mul(waves)
                    && s.lds_dwords.saturating_add(extra) <= MAX_LDS_DWORDS
                {
                    batch_slots = Some((s.lds_dwords, most));
                    s.lds_dwords += extra;
                }
            }

            let needs_wave32_on_narrow_host = wave == 32
                && wave_lane_count_min() < 32
                && (s.lds_dwords > 0
                    || split_wave
                    || exchange.is_some()
                    || halves.is_some()
                    || gone_slot.is_some()
                    || insts().any(|i| i.name() == "v_readfirstlane_b32"));
            if console_lanes || one_wave && s.lds_dwords > 0 || needs_wave32_on_narrow_host {
                s.wave_size = Some(wave);
            }
        }
        let mut no_barrier = FxSet::default();
        if let StageIo::Ms(ms) = &x.native.io {
            s.prims = x.prims.clone();
            s.threads = Some([ms.threads, 1, 1]);
            s.lds_dwords = ms.lds_bytes.div_ceil(4);
            s.mesh = Some(super::super::Shader::Mesh {
                max_vertices: ms.max_vertices,
                max_primitives: ms.max_primitives,
                topology: ms.topology,
            });

            let order = crate::ShaderIr::IrCore::reverse_postorder(&p.blocks);
            let mut index = vec![usize::MAX; p.blocks.len()];
            for (n, &b) in order.iter().enumerate() {
                index[b] = n;
            }
            let idom = crate::ShaderIr::IrCore::idoms(&p.blocks, &order, &index);
            let alloc: Vec<usize> = (0..p.blocks.len())
                .filter(|&b| {
                    p.blocks[b].insts.iter().any(|i| {
                        i.name() == "s_sendmsg"
                            && matches!(i.fields, Fields::Sopp { imm } if imm & 0xF == GS_ALLOC_REQ)
                    })
                })
                .collect();
            for &b in &order {
                let mut d = b;
                let dominated = loop {
                    if alloc.contains(&d) {
                        break true;
                    }
                    if idom[d] == d || idom[d] == usize::MAX {
                        break false;
                    }
                    d = idom[d];
                };
                if ms.lds_bytes == 0 || dominated {
                    no_barrier.insert(b);
                }
            }
        }
        let own_bits: super::super::OwnBits::OwnBits = match &exchange {
            Some((_, false, _)) if !LOCAL_WAVES.get() => super::super::OwnBits::find(p, x.st),
            _ => Default::default(),
        };
        let made_of = match &exchange {
            Some((_, false, all)) if CONSOLE_BRANCHES.get() && !LOCAL_WAVES.get() => {
                let mut per_lane = x.res.waterfall.reads.clone();
                per_lane.extend(own_bits.totals.iter().chain(&own_bits.alike).copied());
                scalar_made(p, x.st, all, &per_lane)
            }
            _ => Made::default(),
        };

        let scalars = match &exchange {
            Some((_, false, all)) if !LOCAL_WAVES.get() && MADE.get() => {
                super::super::Made::find(p, x.st, all)
            }
            _ => Default::default(),
        };
        Lower {
            s,
            x,
            bad,
            lane_fail: FxMap::default(),
            vals: ValMap::with_len(max_val),
            floats: FxMap::default(),
            block: vec![None; p.blocks.len()],
            cur: 0,
            bools: FxMap::default(),
            reordered: Reordered::new(&x.st.bools),
            lane_bits: FxMap::default(),
            phi_at,
            readers,
            mask_phis: FxMap::default(),
            pending_masks: Vec::new(),
            data_phis: Vec::new(),
            read_phis: HashSet::new(),
            read_phi_sites: FxMap::default(),
            keeping: false,
            in_inst_block: None,
            cur_guard_bool: None,
            stale: FxSet::default(),
            params: x.res.params.iter().map(|&(v, p, d)| (v, (p, d))).collect(),
            user_data: None,
            user_reads: BTreeMap::new(),
            half_views: Default::default(),
            half_accesses: 0,
            constant_reads: BTreeMap::new(),
            slot_entries: Default::default(),
            halves_only: Default::default(),
            samplers: Vec::new(),
            descriptors: x
                .res
                .descriptors
                .iter()
                .map(|d| ((d.site, d.role == Role::Sampler), &d.source))
                .collect(),
            scalar: x.res.scalar.iter().copied().collect(),
            exports: x.io.exports.iter().map(|e| (e.site, e)).collect(),
            interps: {
                let mut m: FxMap<Site, &Interp> =
                    x.io.interps.iter().map(|(s, i)| (*s, i)).collect();

                for (_, i) in &x.io.interps {
                    if let Interp::Interpolated { first, .. } = i {
                        for s in first {
                            m.entry(*s).or_insert(i);
                        }
                    }
                }
                m
            },
            handles: FxMap::default(),
            strides: FxMap::default(),
            shifts: FxMap::default(),
            constants: FxMap::default(),
            edges: FxMap::default(),
            exported: vec![false; p.blocks.len()],
            rpo: vec![usize::MAX; p.blocks.len()],
            tail: vec![None; p.blocks.len()],
            writes_uavs,
            src0: None,
            console_lanes,
            split_lds,
            lds_meet,
            lds_left,
            lds_counts: [0; 2],
            local: exchange.is_some() && LOCAL_WAVES.get(),
            local_ok: false,
            local_any: LOCAL_ANY.get(),
            uniform: match &exchange {
                Some((_, false, all)) if !LOCAL_WAVES.get() => lane_uniform(p, x.st, all),
                _ => FxSet::default(),
            },
            alike: if exchange.as_ref().is_some_and(|e| !e.1) && !LOCAL_WAVES.get() {
                alike
            } else {
                None
            },
            batch_slots: if LOCAL_WAVES.get() { None } else { batch_slots },
            lane_batch: FxMap::default(),
            own_bits,
            exchange,
            clane: None,
            pair: None,
            split_wave,
            halves,
            wave_base: None,
            pops,
            flat: None,
            no_barrier,
            half_outputs: half_outputs(&x.native.io, &x.outputs),
            color_outputs: color_outputs(&x.native.io, &x.outputs, &x.io.exports),
            mask_data: match x.native.stage {
                HwStage::Cs => MaskData::Console,
                HwStage::Ps | HwStage::Vs => MaskData::Host,
                _ => MaskData::None,
            },
            mask_ok: false,
            ballots: FxMap::default(),
            balloting: FxSet::default(),
            def_block,
            cur_ir: 0,
            cur_site: (0, 0),
            made_of,
            made: FxMap::default(),
            made_phis: Vec::new(),
            unguarded: false,
            cur_inst: 0,
            scalars,
            free: FxMap::default(),
            free_on: false,
            free_phis: Vec::new(),
            free_bits: FxSet::default(),
            sections,
            section_out,
            code_table: None,
            counters: HashMap::new(),
            abort: None,
            rules: super::super::ByHash::current(),
            meets: Vec::new(),
            every: if left_sites.is_empty() {
                None
            } else if matches!(
                x.native.io,
                StageIo::Cs(cs) if cs.threads.iter().product::<u32>() > 64
            ) {
                all_group_blocks(p, x.st)
            } else {
                all_lane_blocks(x.st)
            },
            quad_live: FxMap::default(),
            quad_live_on: FxSet::default(),
            quad_whole: None,
            quad_pos: None,
            quad_every: None,
            left: if crate::ShaderIr::IrCore::gone_on() {
                left_sites
            } else {
                &[]
            },
            inner: vec![None; p.blocks.len()],
            ways: Vec::new(),
            gone: FxMap::default(),
            ask,
            together,
            wavewise,
            gone_slot,
            gone_own: None,
            span: None,
            live_guards: FxMap::default(),
            round16: round16(p),
            mode16: Some(0),
            rq,
            rq_handles: FxMap::default(),
            rq_merge_phis: HashMap::new(),
            #[cfg(test)]
            legacy_mul_guard_checks: 0,
        }
    }

    
}
