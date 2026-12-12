use super::*;

impl ObsState {
    pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn single(cs: ClauseSet) -> Self {
        if cs.0.is_empty() {
            Self::Any
        } else {
            Self::Disj(vec![cs])
        }
    }

    pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn merge_clause(&mut self, cs: ClauseSet) -> bool {
        if cs.0.is_empty() {
            if matches!(self, Self::Any) {
                return false;
            }
            *self = Self::Any;
            return true;
        }
        match self {
            Self::Any => false,
            Self::Disj(sets) => {
                if sets.contains(&cs) {
                    return false;
                }
                if sets.len() >= 16 {
                    *self = Self::Any;
                    return true;
                }
                sets.push(cs);
                true
            }
        }
    }
}


pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn compute_live_outside(
    ir: &IrIndex<'_>,
    st: &crate::ShaderIr::Structure::Structured,
    loop_blocks: &HashSet<usize>,
    other_skipped: &HashSet<usize>,
    other_dead_sites: &HashSet<Site>,
    other_seeds: &[(Value, usize)],
) -> HashSet<Value> {
    let mut obs: HashMap<Value, ObsState> = HashMap::new();
    let mut work: Vec<Value> = Vec::new();
    let mut meets = crate::ShaderIr::Structure::Meets::default();

    let mark =
        |obs: &mut HashMap<Value, ObsState>, work: &mut Vec<Value>, val: Value, cs: ClauseSet| {
            match obs.get_mut(&val) {
                None => {
                    obs.insert(val, ObsState::single(cs));
                    work.push(val);
                }
                Some(prev) => {
                    if prev.merge_clause(cs) {
                        work.push(val);
                    }
                }
            }
        };

    for &(sv, sb) in other_seeds {
        if !loop_blocks.contains(&sb) && ir.rpo[sb] != usize::MAX {
            mark(
                &mut obs,
                &mut work,
                sv,
                ClauseSet::from_pair(st.reach[sb], Bool::TRUE),
            );
        }
    }
    for (b, block) in ir.p.blocks.iter().enumerate() {
        if loop_blocks.contains(&b) || other_skipped.contains(&b) || ir.rpo[b] == usize::MAX {
            continue;
        }
        let reach = st.reach[b];
        for (i, inst) in block.insts.iter().enumerate() {
            if other_dead_sites.contains(&(b, i)) {
                continue;
            }
            if matches!(inst.name(), "s_mov_b32" | "s_mov_b64")
                && inst
                    .writes
                    .iter()
                    .all(|&(r, _)| matches!(r, Reg::S(c) if c == EXEC || c == EXEC + 1))
            {
                continue;
            }
            let guard = st.guards[b][i].unwrap_or(Bool::TRUE);
            let cs = ClauseSet::from_pair(reach, guard);
            for &(reg, val) in &inst.reads {
                if matches!(reg, Reg::S(c) if c == EXEC || c == EXEC + 1) || reg == Reg::Scc {
                    continue;
                }
                if is_lane_mask_only_read(st, inst, reg, val) {
                    continue;
                }
                if is_explicit_read(inst, reg) {
                    mark(&mut obs, &mut work, val, cs.clone());
                }
            }
        }
    }

    while let Some(v) = work.pop() {
        let Some(v_obs) = obs.get(&v).cloned() else {
            continue;
        };
        if ir
            .def_block
            .get(&v)
            .is_some_and(|b| loop_blocks.contains(b))
        {
            continue;
        }
        if let Some(&(pb, pi)) = ir.def_phi.get(&v) {
            let block = &ir.p.blocks[pb];
            let phi = &block.phis[pi];

            if st.masks.contains_key(&v) || st.highs.contains_key(&v) {
                continue;
            }
            for (&pred, &arg) in block.preds.iter().zip(&phi.args) {
                if ir.rpo[pred] == usize::MAX {
                    continue;
                }
                let mut edge_extra = Vec::with_capacity(2);
                if st.reach[pred] != Bool::TRUE {
                    edge_extra.push((st.reach[pred], true));
                }
                match st.exits[pred] {
                    LaneExit::Branch {
                        when,
                        taken,
                        not_taken,
                    } if taken == pb && not_taken != pb => {
                        if when != Bool::TRUE {
                            edge_extra.push((when, true));
                        }
                    }
                    LaneExit::Branch {
                        when,
                        taken,
                        not_taken,
                    } if not_taken == pb && taken != pb => {
                        edge_extra.push((when, false));
                    }
                    _ => {}
                }
                let forward = ir.rpo[pred] < ir.rpo[pb];
                match &v_obs {
                    ObsState::Any => {
                        if edge_extra.is_empty() || st.bools.meet_seen(&edge_extra, &mut meets) {
                            mark(&mut obs, &mut work, arg, ClauseSet(edge_extra));
                        }
                    }
                    ObsState::Disj(sets) => {
                        for cs in sets {
                            if !cs.meets_with(st, &edge_extra, &mut meets) {
                                continue;
                            }
                            let prop = if forward {
                                cs.clone()
                            } else {
                                ClauseSet(edge_extra.clone())
                            };
                            mark(&mut obs, &mut work, arg, prop);
                        }
                    }
                }
            }
        } else if let Some(&site) = ir.def_inst.get(&v) {
            let Some(def_g) = st.guards[site.0][site.1] else {
                continue;
            };
            let inst = ir.inst(site);
            let mut old_vals = Vec::new();
            for &(wreg, wval) in &inst.writes {
                if wval == v
                    && let Some(old_v) = inst.read(wreg)
                    && !is_explicit_read(inst, wreg)
                {
                    old_vals.push(old_v);
                }
            }
            if old_vals.is_empty() {
                continue;
            }
            match &v_obs {
                ObsState::Any => {
                    let cs = ClauseSet(vec![(def_g, false)]);
                    for old_v in old_vals {
                        mark(&mut obs, &mut work, old_v, cs.clone());
                    }
                }
                ObsState::Disj(sets) => {
                    for cs in sets {
                        if !cs.meets_with(st, &[(def_g, false)], &mut meets) {
                            continue;
                        }
                        let next_cs = cs.with_lit(def_g, false);
                        for &old_v in &old_vals {
                            mark(&mut obs, &mut work, old_v, next_cs.clone());
                        }
                    }
                }
            }
        }
    }

    obs.into_keys().collect()
}


#[allow(clippy::too_many_arguments)]
pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn classify_live_outs(
    ir: &IrIndex<'_>,
    st: &crate::ShaderIr::Structure::Structured,
    header: usize,
    _latch: usize,
    _exit: usize,
    loop_blocks: &HashSet<usize>,
    other_skipped: &HashSet<usize>,
    other_dead_sites: &HashSet<Site>,
    other_seeds: &[(Value, usize)],
    tmax_phi: Option<Value>,
    tri: &TriHitInfo,
) -> Result<
    (
        Vec<(Value, LiveOutKind, Option<Value>)>,
        Vec<Accumulator>,
        HashSet<Value>,
        HashSet<Value>,
    ),
    String,
> {
    let p = ir.p;
    let live_outside = compute_live_outside(
        ir,
        st,
        loop_blocks,
        other_skipped,
        other_dead_sites,
        other_seeds,
    );

    let mut live_out_vals: BTreeSet<Value> = BTreeSet::new();
    let mut dead_phi_args: BTreeSet<Value> = BTreeSet::new();
    for &b in loop_blocks {
        for phi in &p.blocks[b].phis {
            if matches!(phi.reg, Reg::S(c) if c == EXEC || c == EXEC + 1) {
                continue;
            }
            if live_outside.contains(&phi.value) {
                live_out_vals.insert(phi.value);
            } else if is_used_outside(ir, phi.value, loop_blocks) {
                dead_phi_args.insert(phi.value);
            }
        }
        for inst in &p.blocks[b].insts {
            for &(r, w) in &inst.writes {
                if matches!(r, Reg::S(c) if c == EXEC || c == EXEC + 1) || r == Reg::Scc {
                    continue;
                }
                if live_outside.contains(&w) {
                    live_out_vals.insert(w);
                } else if is_used_outside(ir, w, loop_blocks) {
                    dead_phi_args.insert(w);
                }
            }
        }
    }

    let mut live_outs: Vec<(Value, LiveOutKind, Option<Value>)> = Vec::new();
    let mut accumulators: Vec<Accumulator> = Vec::new();
    let mut acc_by_phi: HashMap<Value, usize> = HashMap::new();
    let mut committed_inst_vals: HashSet<Value> = HashSet::new();
    let mut committed_tri_vals: HashSet<Value> = HashSet::new();

    let back_edge_indices: Vec<usize> = p.blocks[header]
        .preds
        .iter()
        .enumerate()
        .filter(|&(_, q)| loop_blocks.contains(q))
        .map(|(i, _)| i)
        .collect();
    if back_edge_indices.is_empty() {
        return Err("no back-edge pred in header preds".to_owned());
    }
    let mut back_to_header_phi: HashMap<Value, Value> = HashMap::new();
    for phi in &p.blocks[header].phis {
        for &bi in &back_edge_indices {
            back_to_header_phi.insert(phi.args[bi], phi.value);
        }
        back_to_header_phi.insert(phi.value, phi.value);
    }

    let is_iter_inst = |v: Value| -> bool {
        let vs = ir.strip_mov(v);
        let Some(&site) = ir.def_inst.get(&vs) else {
            return false;
        };
        let inst = ir.inst(site);
        if inst.name() == "v_cndmask_b32"
            && let Fields::Valu(val) = &inst.fields
            && val.src.len() >= 2
            && const_u32(&val.src[0]) == Some(0)
            && const_u32(&val.src[1]) == Some(u32::MAX)
        {
            return true;
        }
        if inst.name() == "s_add_i32"
            && let Fields::Sop { src, .. } = &inst.fields
            && src.len() >= 2
            && const_u32(&src[1]) == Some(1)
        {
            return true;
        }
        if inst.name() == "v_add_nc_u32"
            && let Fields::Valu(val) = &inst.fields
            && val.src.len() >= 2
            && (const_u32(&val.src[0]) == Some(1) || const_u32(&val.src[1]) == Some(1))
        {
            return true;
        }
        false
    };
    let cb_site_set: HashSet<Site> = tri
        .callback
        .as_ref()
        .map(|cb| callback_sites(p, cb).into_iter().collect())
        .unwrap_or_default();
    let mut iter_counter_phis: HashSet<Value> = HashSet::new();
    for phi in &p.blocks[header].phis {
        if back_edge_indices
            .iter()
            .any(|&bi| is_iter_inst(phi.args[bi]))
        {
            iter_counter_phis.insert(phi.value);
        }
    }

    for &b in loop_blocks {
        for (i, inst) in p.blocks[b].insts.iter().enumerate() {
            if cb_site_set.contains(&(b, i)) {
                continue;
            }
            let src_val = match (inst.name(), &inst.fields) {
                ("v_add_nc_u32", Fields::Valu(val)) if val.src.len() >= 2 => {
                    if const_u32(&val.src[0]) == Some(1) {
                        read_op(inst, &val.src[1])
                    } else if const_u32(&val.src[1]) == Some(1) {
                        read_op(inst, &val.src[0])
                    } else {
                        None
                    }
                }
                ("s_add_i32", Fields::Sop { src, .. }) if src.len() >= 2 => {
                    if const_u32(&src[1]) == Some(1) {
                        read_op(inst, &src[0])
                    } else if const_u32(&src[0]) == Some(1) {
                        read_op(inst, &src[1])
                    } else {
                        None
                    }
                }
                _ => None,
            };
            if let Some(sv) = src_val
                && let Some(w) = primary_write(inst)
                && let Some(hp) = ir.trace_to_header_phi(sv, header, loop_blocks)
                && find_updated_header_phi(ir, w, header, loop_blocks) == Some(hp)
            {
                iter_counter_phis.insert(hp);
            }
        }
    }

    for v in live_out_vals {
        let header_phi = back_to_header_phi
            .get(&v)
            .copied()
            .or_else(|| find_updated_header_phi(ir, v, header, loop_blocks));

        if is_iter_inst(v) || header_phi.is_some_and(|hp| iter_counter_phis.contains(&hp)) {
            live_outs.push((v, LiveOutKind::IterOverflowZero, None));
            continue;
        }

        if let Some(hp) = header_phi {
            if tmax_phi == Some(hp) {
                live_outs.push((v, LiveOutKind::CommittedRayT, Some(hp)));
                continue;
            }
            if tri.hit_tri_phi == Some(hp) {
                live_outs.push((v, LiveOutKind::CommittedHitSentinel, Some(hp)));
                committed_tri_vals.insert(v);
                continue;
            }
            if tri.hit_inst_phi == Some(hp) {
                live_outs.push((v, LiveOutKind::CommittedHitSentinel, Some(hp)));
                committed_inst_vals.insert(v);
                continue;
            }
            if tri.hit_u_phi == Some(hp) {
                live_outs.push((v, LiveOutKind::CommittedBaryU, Some(hp)));
                continue;
            }
            if tri.hit_v_phi == Some(hp) {
                live_outs.push((v, LiveOutKind::CommittedBaryV, Some(hp)));
                continue;
            }
            if tri.hit_ff_phi == Some(hp) {
                live_outs.push((v, LiveOutKind::CommittedFrontFace, Some(hp)));
                continue;
            }
            if tri.flags_phi == Some(hp)
                && is_only_implicit_old_dst_outside(ir, v, loop_blocks, other_skipped)
            {
                live_outs.push((v, LiveOutKind::DeadZero, None));
                continue;
            }

            if let Some(cb) = &tri.callback
                && let Some(next_val) = find_callback_accumulator_next(ir, hp, v, cb, loop_blocks)
            {
                let acc_idx = if let Some(&idx) = acc_by_phi.get(&hp) {
                    accumulators[idx].out_vals.push(v);
                    idx
                } else {
                    let idx = accumulators.len();
                    acc_by_phi.insert(hp, idx);
                    let in_loop_vals: Vec<Value> =
                        expand_forward_in_loop(ir, hp, header, loop_blocks)
                            .into_iter()
                            .collect();
                    let min_t =
                        accumulator_is_min_t(ir, hp, &in_loop_vals, next_val, cb, loop_blocks);
                    accumulators.push(Accumulator {
                        header_phi: hp,
                        in_loop_vals,
                        next_val,
                        out_vals: vec![v],
                        min_t,
                    });
                    idx
                };
                live_outs.push((v, LiveOutKind::Accumulator(acc_idx), Some(hp)));
                continue;
            }
        }

        if is_only_exec_or_dead_outside(ir, v, loop_blocks) {
            continue;
        }

        if is_pure_bvh_internal_scratch(ir, v, loop_blocks, &tri.hit_and_cb_blocks)
            || is_only_implicit_old_dst_outside(ir, v, loop_blocks, other_skipped)
        {
            live_outs.push((v, LiveOutKind::DeadZero, None));
            continue;
        }

        let def_desc = match ir.def_inst.get(&v) {
            Some(&s) => format!("B{}:{} ({})", s.0, s.1, ir.inst(s).name()),
            None => match ir.def_phi.get(&v) {
                Some(&(b, pi)) => format!("PHI B{b}:{pi} ({:?})", p.blocks[b].phis[pi].reg),
                None => "unknown".to_owned(),
            },
        };
        if why_verbose() {
            let mut udesc = Vec::new();
            if let Some(us) = ir.inst_uses.get(&v) {
                for &(ub, ui) in us {
                    if !loop_blocks.contains(&ub) && !other_skipped.contains(&ub) {
                        udesc.push(format!("inst B{ub}:{ui}({})", ir.inst((ub, ui)).name()));
                    }
                }
            }
            if let Some(ps) = ir.phi_uses.get(&v) {
                for &(pb, pi) in ps {
                    if !loop_blocks.contains(&pb) && !other_skipped.contains(&pb) {
                        udesc.push(format!("phi B{pb}:{pi}({:?})", p.blocks[pb].phis[pi].reg));
                    }
                }
            }
            eprintln!("  HWRT-WHY2 live-out {v:?} ({def_desc}) outside uses: {udesc:?}");
        }
        return Err(format!("unrecognized live-out value {v:?} ({def_desc})"));
    }

    if let Some(cb) = &tri.callback {
        let cb_sites_set: HashSet<Site> = callback_sites(p, cb).into_iter().collect();
        for phi in &p.blocks[header].phis {
            let hp = phi.value;
            if tmax_phi == Some(hp)
                || tri.hit_tri_phi == Some(hp)
                || tri.hit_inst_phi == Some(hp)
                || tri.hit_u_phi == Some(hp)
                || tri.hit_v_phi == Some(hp)
                || tri.hit_ff_phi == Some(hp)
                || tri.flags_phi == Some(hp)
                || acc_by_phi.contains_key(&hp)
                || matches!(phi.reg, Reg::S(_))
            {
                continue;
            }

            let expanded = expand_forward_in_loop(ir, hp, header, loop_blocks);
            let read_in_cb = expanded.iter().any(|ev| {
                ir.inst_uses
                    .get(ev)
                    .is_some_and(|uses| uses.iter().any(|u| cb_sites_set.contains(u)))
            });
            if read_in_cb {
                for &bi in &back_edge_indices {
                    let back_val = phi.args[bi];
                    if let Some(next_val) =
                        find_callback_accumulator_next(ir, hp, back_val, cb, loop_blocks)
                    {
                        let idx = accumulators.len();
                        acc_by_phi.insert(hp, idx);
                        let in_loop_vals: Vec<Value> = expanded.into_iter().collect();
                        let min_t =
                            accumulator_is_min_t(ir, hp, &in_loop_vals, next_val, cb, loop_blocks);
                        accumulators.push(Accumulator {
                            header_phi: hp,
                            in_loop_vals,
                            next_val,
                            out_vals: Vec::new(),
                            min_t,
                        });
                        break;
                    }
                }
            }
        }
    }

    for dv in dead_phi_args {
        live_outs.push((dv, LiveOutKind::DeadZero, None));
    }

    Ok((
        live_outs,
        accumulators,
        committed_inst_vals,
        committed_tri_vals,
    ))
}

