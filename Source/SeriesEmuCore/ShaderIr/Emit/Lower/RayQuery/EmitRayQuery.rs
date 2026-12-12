use super::*;

impl<'a> Lower<'a> {

    pub(in crate::ShaderIr::Emit::Lower) fn emit_ray_query(&mut self, header_block: usize) -> Result<(), Stop> {
        let qidx = self.rq.by_header[&header_block];
        let q = self.rq.query_list[qidx].clone();
        let offset = self.x.p.blocks[header_block].offset;
        let fail = |w: Why| Stop::Fail(crate::ShaderIr::ShaderError::Unsupported { offset, what: w });

        let p = self.x.p;
        if q.entry_preds.len() == 1 {
            let ep = q.entry_preds[0];
            let ep_idx = p.blocks[header_block]
                .preds
                .iter()
                .position(|&x| x == ep)
                .unwrap();
            for phi in &p.blocks[header_block].phis {
                if matches!(phi.reg, Reg::S(c) if c == EXEC || c == EXEC + 1) {
                    continue;
                }
                let arg = phi.args[ep_idx];
                let val = match self.get(arg) {
                    Ok(v) => v,
                    Err(w) => Val::Missing(w),
                };
                self.vals.insert(phi.value, val);
            }
        } else {
            for (pi, phi) in p.blocks[header_block].phis.iter().enumerate() {
                let val = match phi.reg {
                    Reg::S(c) if c == EXEC || c == EXEC + 1 => Val::Missing("a lane mask"),
                    _ if self.bad.contains_key(&phi.value) => Val::Missing(self.bad[&phi.value]),
                    Reg::Scc => {
                        let v = self.s.m.phi(self.cur, self.s.t.i1);
                        self.data_phis.push((v, header_block, pi));
                        Val::Bit(v)
                    }
                    _ => {
                        let v = self.s.m.phi(self.cur, self.s.t.i32);
                        self.data_phis.push((v, header_block, pi));
                        Val::I32(v)
                    }
                };
                self.vals.insert(phi.value, val);
            }
        }

        let rq = self.s.allocate_ray_query(self.s.entry, q.const_ray_flags);
        self.rq_handles.insert(qidx, rq);
        let tlas_handle = match q.tlas {
            TlasSource::RootTable {
                tlas_slot,
                table_slot,
                table_dword,
            } => {
                let _ = self.host_word(
                    RootType::Other(USER_RTAS + u32::from(tlas_slot - SLOT_RTAS)),
                    table_slot,
                    table_dword,
                );
                self.s.rtas_handle(tlas_slot)
            }
            TlasSource::Heap { const_off, dynamic } => {
                let _ = self.host_word(RootType::Other(USER_RTAS_HEAP), 0, 0);
                let c = self.cur;
                let mut byte = self.s.m.i32(const_off);
                if let Some(dv) = dynamic {
                    let d = self.i32_of(dv).map_err(fail)?;
                    byte = self.s.m.bin(c, Bin::Add, byte, d);
                }
                let k5 = self.s.m.i32(5);
                let idx = self.s.m.bin(c, Bin::LShr, byte, k5);

                self.s.heap_handle(c, idx, false, false, (16, 0))
            }
        };

        let mut origin = [rq; 3];
        let mut dir = [rq; 3];
        for c in 0..3 {
            let ov = self.i32_of(q.origin_vals[c]).map_err(fail)?;
            let dv = self.i32_of(q.dir_vals[c]).map_err(fail)?;
            origin[c] = self.as_float(ov);
            dir[c] = self.as_float(dv);
        }
        let tmax_i32 = self.i32_of(q.tmax_val).map_err(fail)?;
        let tmax = self.as_float(tmax_i32);
        let tmin = match q.tmin {
            TMin::Zero => self.s.m.f32(0.0f32.to_bits()),
            TMin::Value(v) => {
                let tv = self.i32_of(v).map_err(fail)?;
                self.as_float(tv)
            }
        };
        let entry_blk = self.cur;
        let instance_mask = match q.instance_mask {
            InstanceMask::Const(m) => self.s.m.i32(u32::from(m)),
            InstanceMask::Value(v) => {
                let mv = self.i32_of(v).map_err(fail)?;
                let kff = self.s.m.i32(0xFF);
                self.s.m.bin(entry_blk, Bin::And, mv, kff)
            }
            InstanceMask::ValueShr24(v) => {
                let mv = self.i32_of(v).map_err(fail)?;
                let k24 = self.s.m.i32(24);
                self.s.m.bin(entry_blk, Bin::LShr, mv, k24)
            }
        };

        let mut acc_inits = Vec::with_capacity(q.accumulators.len());
        for (ai, acc) in q.accumulators.iter().enumerate() {
            let iv = self.i32_of(acc.header_phi).map_err(|w| {
                if why_enabled() {
                    eprintln!(
                        "  HWRT-EMIT-ERR Q{qidx} at {offset:#x}: acc[{ai}].header_phi {:?}: {w}",
                        acc.header_phi
                    );
                }
                fail(w)
            })?;
            acc_inits.push(iv);
        }

        let zero = self.s.m.i32(0);
        let active_guard = if let Some(mask_v) = q.active_mask
            && let Some(&b_node) = self.x.st.masks.get(&mask_v)
            && self.x.st.bools.meet_seen(
                &[(self.x.st.reach[header_block], true), (b_node, false)],
                &mut crate::ShaderIr::Structure::Meets::default(),
            ) {
            let active_cond = self.boolean(b_node, entry_blk).map_err(fail)?;

            let mut live_inits = Vec::with_capacity(q.live_outs.len());
            for &(_, kind, init_phi) in &q.live_outs {
                let iv = match kind {
                    LiveOutKind::IterOverflowZero | LiveOutKind::DeadZero => zero,
                    LiveOutKind::Accumulator(ai) => acc_inits[ai],
                    LiveOutKind::CommittedRayT => tmax_i32,
                    _ => init_phi.and_then(|hp| self.i32_of(hp).ok()).unwrap_or(zero),
                };
                live_inits.push(iv);
            }
            let trace_blk = self.s.m.new_block();
            let merge_blk = self.s.m.new_block();
            self.s
                .m
                .terminate(entry_blk, Term::CondBr(active_cond, trace_blk, merge_blk));
            self.cur = trace_blk;
            Some((trace_blk, merge_blk, live_inits))
        } else {
            None
        };

        let trace_c = self.cur;

        let dyn_flags = match q.dyn_ray_flags {
            Some(df) => self.i32_of(df).map_err(fail)?,
            None => self.s.m.i32(0),
        };
        self.s.ray_query_trace_inline(
            trace_c,
            rq,
            tlas_handle,
            dyn_flags,
            instance_mask,
            origin,
            tmin,
            dir,
            tmax,
        );

        let proceed_hdr = self.s.m.new_block();
        let done_blk = self.s.m.new_block();
        self.s.m.terminate(trace_c, Term::Br(proceed_hdr));

        let i32t = self.s.t.i32;
        let mut acc_phis = Vec::with_capacity(q.accumulators.len());
        for _ in &q.accumulators {
            acc_phis.push(self.s.m.phi(proceed_hdr, i32t));
        }

        let has_more = self.s.ray_query_proceed(proceed_hdr, rq);

        if let Some(cb) = &q.callback {
            let cb_check = self.s.m.new_block();
            let cb_body = self.s.m.new_block();
            let cb_latch = self.s.m.new_block();
            self.s
                .m
                .terminate(proceed_hdr, Term::CondBr(has_more, cb_check, done_blk));

            let ctype = self
                .s
                .ray_query_state_i32(cb_check, rq, RqOp::CANDIDATE_TYPE);
            let k0 = self.s.m.i32(0);
            let is_tri = self.s.m.cmp(cb_check, Pred::EQ, ctype, k0);
            self.s
                .m
                .terminate(cb_check, Term::CondBr(is_tri, cb_body, cb_latch));

            self.cur = cb_body;
            let cand_t_f = self
                .s
                .ray_query_state_f32(cb_body, rq, RqOp::CANDIDATE_TRIANGLE_RAY_T);
            let cand_t_i = self.as_int(cand_t_f);
            self.vals.insert(cb.cand_t, Val::I32(cand_t_i));

            let cand_ff_b =
                self.s
                    .ray_query_state_i1(cb_body, rq, RqOp::CANDIDATE_TRIANGLE_FRONT_FACE);
            let k_fe = self.s.m.i32(0xfe);
            let k_ff = self.s.m.i32(0xff);
            let cand_ff_i = self.s.m.select(cb_body, cand_ff_b, k_fe, k_ff);
            if let Some(ff_v) = cb.cand_ff {
                self.vals.insert(ff_v, Val::I32(cand_ff_i));
            }
            if let Some(inv_v) = cb.cand_inv_d {
                let pos1 = self.s.m.i32(1.0f32.to_bits());
                let neg1 = self.s.m.i32((-1.0f32).to_bits());
                let synth_inv_d = self.s.m.select(cb_body, cand_ff_b, pos1, neg1);
                self.vals.insert(inv_v, Val::I32(synth_inv_d));
            }
            if let Some(u_v) = cb.cand_u {
                let u_f = self.s.ray_query_state_vec_f32(
                    cb_body,
                    rq,
                    RqOp::CANDIDATE_TRIANGLE_BARYCENTRICS,
                    0,
                );
                let u_i = self.as_int(u_f);
                self.vals.insert(u_v, Val::I32(u_i));
            }
            if let Some(v_v) = cb.cand_v {
                let v_f = self.s.ray_query_state_vec_f32(
                    cb_body,
                    rq,
                    RqOp::CANDIDATE_TRIANGLE_BARYCENTRICS,
                    1,
                );
                let v_i = self.as_int(v_f);
                self.vals.insert(v_v, Val::I32(v_i));
            }
            let k8 = self.s.m.i32(8);
            for &ct_v in &cb.cand_tris {
                self.vals.insert(ct_v, Val::I32(k8));
            }
            for &ci_v in &cb.cand_insts {
                self.vals.insert(ci_v, Val::I32(k8));
            }
            for &cf_v in &cb.cand_flags {
                self.vals.insert(cf_v, Val::I32(zero));
            }

            let old_t_f = self
                .s
                .ray_query_state_f32(cb_body, rq, RqOp::COMMITTED_RAY_T);
            let old_t_i = self.as_int(old_t_f);
            self.vals.insert(cb.committed_t_old, Val::I32(old_t_i));
            if cb.committed_tri_old.is_some() || cb.committed_inst_old.is_some() {
                let st_i = self
                    .s
                    .ray_query_state_i32(cb_body, rq, RqOp::COMMITTED_STATUS);
                let k1 = self.s.m.i32(1);
                let is_hit = self.s.m.cmp(cb_body, Pred::EQ, st_i, k1);
                let sent = self.s.m.select(cb_body, is_hit, k8, zero);
                if let Some(v) = cb.committed_tri_old {
                    self.vals.insert(v, Val::I32(sent));
                }
                if let Some(v) = cb.committed_inst_old {
                    self.vals.insert(v, Val::I32(sent));
                }
            }
            if let Some(v) = cb.committed_u_old {
                let u_f = self.s.ray_query_state_vec_f32(
                    cb_body,
                    rq,
                    RqOp::COMMITTED_TRIANGLE_BARYCENTRICS,
                    0,
                );
                let u_i = self.as_int(u_f);
                self.vals.insert(v, Val::I32(u_i));
            }
            if let Some(v) = cb.committed_v_old {
                let v_f = self.s.ray_query_state_vec_f32(
                    cb_body,
                    rq,
                    RqOp::COMMITTED_TRIANGLE_BARYCENTRICS,
                    1,
                );
                let v_i = self.as_int(v_f);
                self.vals.insert(v, Val::I32(v_i));
            }
            if let Some(v) = cb.committed_ff_old {
                let ff_b =
                    self.s
                        .ray_query_state_i1(cb_body, rq, RqOp::COMMITTED_TRIANGLE_FRONT_FACE);
                let ff_i = self.s.m.select(cb_body, ff_b, k_fe, k_ff);
                self.vals.insert(v, Val::I32(ff_i));
            }

            for &(rv, src_v) in &cb.forwarded_in_loop_vals {
                if !self.vals.contains_key(&rv)
                    && let Ok(v) = self.get(src_v)
                {
                    self.vals.insert(rv, v);
                }
            }

            for (acc, &ap) in q.accumulators.iter().zip(&acc_phis) {
                self.vals.insert(acc.header_phi, Val::I32(ap));
                for &v in &acc.in_loop_vals {
                    self.vals.insert(v, Val::I32(ap));
                }
            }

            for &(lv, kind) in &cb.prebound_lanes {
                let bit = match kind {
                    PreboundLane::Const(truth) => self.s.m.bool(truth),
                    PreboundLane::CandFrontFace => cand_ff_b,
                };
                self.lane_bits.insert(lv, bit);
            }
            for &pid in &cb.prebound_mask_phis {
                self.mask_phis.insert(pid, self.s.m.bool(true));
            }
            for &old_v in &cb.dead_old_dsts {
                self.vals.entry(old_v).or_insert(Val::I32(zero));
            }

            let cb_end_dxil = match &cb.kind {
                CallbackKind::Inline { block, start, end } => {
                    self.cur_ir = *block;
                    let mut mode16 = self.round16[*block];
                    for i in 0..*start {
                        mode16 = super::super::round16_after(&p.blocks[*block].insts[i], mode16);
                    }
                    self.mode16 = mode16;
                    for i in *start..*end {
                        self.inst(*block, i)?;
                        self.mode16 = super::super::round16_after(&p.blocks[*block].insts[i], self.mode16);
                    }
                    self.close_span();
                    self.cur
                }
                CallbackKind::Blocks {
                    blocks,
                    merge_block,
                } => {
                    let cb_commit_blk = self.s.m.new_block();
                    let saved_merge = self.block[*merge_block];
                    self.block[*merge_block] = Some(cb_commit_blk);

                    let cb_set: HashSet<usize> = blocks.iter().copied().collect();
                    for &b in blocks {
                        let is_hdr = p.blocks[b]
                            .preds
                            .iter()
                            .any(|&pr| cb_set.contains(&pr) && self.rpo[b] <= self.rpo[pr]);
                        if is_hdr {
                            let blk = self.block[b].expect("reachable");
                            let phi = self.s.m.phi(blk, self.s.t.i32);
                            self.counters.insert(b, (phi, Vec::new()));
                        }
                    }

                    let cb_entry_dxil = self.block[blocks[0]].expect("reachable");
                    self.enter_loop(header_block, blocks[0], cb_body);
                    self.s.m.terminate(cb_body, Term::Br(cb_entry_dxil));

                    for &b in blocks {
                        self.cur = self.block[b].expect("reachable");
                        self.cur_ir = b;
                        for (pi, phi) in p.blocks[b].phis.iter().enumerate() {
                            let val = match phi.reg {
                                Reg::S(c) if c == EXEC || c == EXEC + 1 => {
                                    Val::Missing("a lane mask")
                                }
                                _ if self.bad.contains_key(&phi.value) => {
                                    Val::Missing(self.bad[&phi.value])
                                }
                                Reg::Scc => {
                                    let v = self.s.m.phi(self.cur, self.s.t.i1);
                                    self.data_phis.push((v, b, pi));
                                    Val::Bit(v)
                                }
                                _ => {
                                    let v = self.s.m.phi(self.cur, self.s.t.i32);
                                    self.data_phis.push((v, b, pi));
                                    Val::I32(v)
                                }
                            };
                            if self.made_of.makes.contains(&phi.value) {
                                let m = self.s.m.phi(self.cur, self.s.t.i32);
                                self.made_phis.push((m, b, pi));
                                self.made.insert(phi.value, m);
                            }
                            self.vals.insert(phi.value, val);
                            if self.scalars.needed.contains(&phi.value)
                                && !self.bad.contains_key(&phi.value)
                            {
                                let v = self.s.m.phi(self.cur, self.s.t.i32);
                                self.free_phis.push((v, b, pi));
                                self.free.insert(phi.value, v);
                            }
                        }
                        self.mode16 = self.round16[b];
                        let mut i = 0;
                        while i < p.blocks[b].insts.len() {
                            self.inst(b, i)?;
                            self.mode16 = super::super::round16_after(&p.blocks[b].insts[i], self.mode16);
                            if let Some(end) =
                                self.sections.get(b).and_then(|s| s.get(&i)).map(|s| s.end)
                            {
                                self.close_span();
                                for j in i + 1..end {
                                    let inst = &p.blocks[b].insts[j];
                                    if super::super::whole_wave_side_effect(inst) {
                                        return Err(fail("a side effect in a whole-wave section"));
                                    }
                                    self.section_inst(b, j, i);
                                    self.mode16 = super::super::round16_after(inst, self.mode16);
                                }
                                i = end;
                                continue;
                            }
                            i += 1;
                        }
                        self.close_span();
                        self.tail[b] = Some(self.cur);
                        self.exit(b)?;
                    }

                    self.block[*merge_block] = saved_merge;
                    cb_commit_blk
                }
            };

            self.cur = cb_end_dxil;
            let mut acc_nexts = Vec::with_capacity(q.accumulators.len());
            for (ai, acc) in q.accumulators.iter().enumerate() {
                let nv = self.i32_of(acc.next_val).map_err(|w| {
                    if why_enabled() {
                        eprintln!(
                            "  HWRT-EMIT-ERR Q{qidx} at {offset:#x}: acc[{ai}].next_val {:?}: {w}",
                            acc.next_val
                        );
                    }
                    fail(w)
                })?;
                acc_nexts.push(nv);
            }

            let commit_cond = match cb.commit_decision {
                CommitDecision::Always => Some(self.s.m.bool(true)),
                CommitDecision::Never => None,
                CommitDecision::Mask { mask_val, invert } => {
                    let &b_node = self
                        .x
                        .st
                        .masks
                        .get(&mask_val)
                        .ok_or_else(|| fail("callback commit mask not tracked"))?;
                    let mut cond = self.boolean(b_node, cb_end_dxil).map_err(fail)?;
                    if invert {
                        let t = self.s.m.bool(true);
                        cond = self.s.m.bin(cb_end_dxil, Bin::Xor, cond, t);
                    }
                    Some(cond)
                }
            };

            if let Some(cond) = commit_cond {
                let do_commit = self.s.m.new_block();
                self.s
                    .m
                    .terminate(cb_end_dxil, Term::CondBr(cond, do_commit, cb_latch));
                self.s.ray_query_commit_non_opaque(do_commit, rq);
                if cb.abort_on_commit {
                    self.s.ray_query_abort(do_commit, rq);
                }
                self.s.m.terminate(do_commit, Term::Br(cb_latch));

                for ((acc_phi, &init), &next_v) in acc_phis.iter().zip(&acc_inits).zip(&acc_nexts) {
                    let latch_phi = self.s.m.phi(cb_latch, i32t);
                    self.s.m.set_phi(
                        latch_phi,
                        vec![
                            (*acc_phi, cb_check),
                            (next_v, cb_end_dxil),
                            (next_v, do_commit),
                        ],
                    );
                    self.s
                        .m
                        .set_phi(*acc_phi, vec![(init, trace_c), (latch_phi, cb_latch)]);
                }
            } else {
                self.s.m.terminate(cb_end_dxil, Term::Br(cb_latch));
                for ((acc_phi, &init), &next_v) in acc_phis.iter().zip(&acc_inits).zip(&acc_nexts) {
                    let latch_phi = self.s.m.phi(cb_latch, i32t);
                    self.s
                        .m
                        .set_phi(latch_phi, vec![(*acc_phi, cb_check), (next_v, cb_end_dxil)]);
                    self.s
                        .m
                        .set_phi(*acc_phi, vec![(init, trace_c), (latch_phi, cb_latch)]);
                }
            }
            self.s.m.terminate(cb_latch, Term::Br(proceed_hdr));
        } else {
            self.s
                .m
                .terminate(proceed_hdr, Term::CondBr(has_more, proceed_hdr, done_blk));
        }

        self.cur = done_blk;
        let mut cached_t: Option<V> = None;
        let mut cached_sent: Option<V> = None;
        let mut cached_u: Option<V> = None;
        let mut cached_v: Option<V> = None;
        let mut cached_ff: Option<V> = None;

        let mut acc_outs = acc_phis.clone();

        if min_t_clamp() && q.accumulators.iter().any(|a| a.min_t) {
            let t_f = self
                .s
                .ray_query_state_f32(done_blk, rq, RqOp::COMMITTED_RAY_T);
            cached_t = Some(self.as_int(t_f));
            for (i, a) in q.accumulators.iter().enumerate() {
                if a.min_t {
                    let acc_f = self.as_float(acc_phis[i]);
                    let nearer = self.s.m.cmp(done_blk, Pred::OLT, acc_f, t_f);
                    acc_outs[i] = self.s.m.select(done_blk, nearer, acc_phis[i], acc_inits[i]);
                }
            }
        }

        let mut rq_live_vals = Vec::with_capacity(q.live_outs.len());
        for &(_, kind, _) in &q.live_outs {
            let v = match kind {
                LiveOutKind::CommittedRayT => *cached_t.get_or_insert_with(|| {
                    let f = self
                        .s
                        .ray_query_state_f32(done_blk, rq, RqOp::COMMITTED_RAY_T);
                    self.as_int(f)
                }),
                LiveOutKind::CommittedHitSentinel => *cached_sent.get_or_insert_with(|| {
                    let st_i = self
                        .s
                        .ray_query_state_i32(done_blk, rq, RqOp::COMMITTED_STATUS);
                    let k1 = self.s.m.i32(1);
                    let hit = self.s.m.cmp(done_blk, Pred::EQ, st_i, k1);
                    let k8 = self.s.m.i32(8);
                    self.s.m.select(done_blk, hit, k8, zero)
                }),
                LiveOutKind::CommittedBaryU => *cached_u.get_or_insert_with(|| {
                    let f = self.s.ray_query_state_vec_f32(
                        done_blk,
                        rq,
                        RqOp::COMMITTED_TRIANGLE_BARYCENTRICS,
                        0,
                    );
                    self.as_int(f)
                }),
                LiveOutKind::CommittedBaryV => *cached_v.get_or_insert_with(|| {
                    let f = self.s.ray_query_state_vec_f32(
                        done_blk,
                        rq,
                        RqOp::COMMITTED_TRIANGLE_BARYCENTRICS,
                        1,
                    );
                    self.as_int(f)
                }),
                LiveOutKind::CommittedFrontFace => *cached_ff.get_or_insert_with(|| {
                    let ff = self.s.ray_query_state_i1(
                        done_blk,
                        rq,
                        RqOp::COMMITTED_TRIANGLE_FRONT_FACE,
                    );
                    let k_fe = self.s.m.i32(0xfe);
                    let k_ff = self.s.m.i32(0xff);
                    self.s.m.select(done_blk, ff, k_fe, k_ff)
                }),
                LiveOutKind::IterOverflowZero | LiveOutKind::DeadZero => zero,
                LiveOutKind::Accumulator(idx) => acc_outs[idx],
            };
            rq_live_vals.push(v);
        }

        let final_blk = if let Some((_, merge_blk, live_inits)) = active_guard {
            self.s.m.terminate(done_blk, Term::Br(merge_blk));
            self.cur = merge_blk;
            for ((&(val, kind, _), &rq_v), &init_v) in
                q.live_outs.iter().zip(&rq_live_vals).zip(&live_inits)
            {
                let merged =
                    if matches!(kind, LiveOutKind::IterOverflowZero | LiveOutKind::DeadZero) {
                        zero
                    } else {
                        let phi = self.s.m.phi(merge_blk, i32t);
                        self.s
                            .m
                            .set_phi(phi, vec![(rq_v, done_blk), (init_v, entry_blk)]);
                        phi
                    };
                self.vals.insert(val, Val::I32(merged));
            }
            merge_blk
        } else {
            for (&(val, _, _), &rq_v) in q.live_outs.iter().zip(&rq_live_vals) {
                self.vals.insert(val, Val::I32(rq_v));
            }
            done_blk
        };

        self.tail[q.latch] = Some(final_blk);
        if self.rpo[q.exit] > self.rpo[q.latch] {
            self.enter_loop(q.latch, q.exit, final_blk);
        }
        let exit_dxil = self.block[q.exit].expect("reachable exit");
        self.s.m.terminate(final_blk, Term::Br(exit_dxil));
        Ok(())
    }

    
}
