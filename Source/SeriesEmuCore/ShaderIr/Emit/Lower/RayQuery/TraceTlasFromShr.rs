use super::*;

pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn finalize_candidate(
    parts: &Parts<'_>,
    ir: &IrIndex<'_>,
    cand: &LoopCandidate,
    other_skipped: &HashSet<usize>,
    other_dead_sites: &HashSet<Site>,
    other_seeds: &[(Value, usize)],
) -> Result<FinalizedCandidate, String> {
    let p = parts.p;
    let st = parts.st;

    let (live_outs, accumulators, committed_inst_vals, committed_tri_vals) = classify_live_outs(
        ir,
        st,
        cand.header,
        cand.latch,
        cand.exit,
        &cand.loop_blocks,
        other_skipped,
        other_dead_sites,
        other_seeds,
        cand.tmax_phi,
        &cand.tri_info,
    )?;

    let mut attr_loads = Vec::new();
    let mut dead_sites_raw = Vec::new();

    if let Some(cb) = &cand.tri_info.callback {
        let cb_sites = callback_sites(p, cb);
        let cand_inst_set: HashSet<Value> = cb.cand_insts.iter().copied().collect();
        let cand_tri_set: HashSet<Value> = cb.cand_tris.iter().copied().collect();
        find_attr_loads(
            ir,
            st,
            &cb_sites,
            &cand.tlas_info,
            &cand_inst_set,
            &cand_tri_set,
            true,
            &mut attr_loads,
            &mut dead_sites_raw,
        )?;
    }

    let post_sites: Vec<Site> = (0..p.blocks.len())
        .filter(|b| !cand.loop_blocks.contains(b) && !other_skipped.contains(b))
        .flat_map(|b| (0..p.blocks[b].insts.len()).map(move |i| (b, i)))
        .collect();
    find_attr_loads(
        ir,
        st,
        &post_sites,
        &cand.tlas_info,
        &committed_inst_vals,
        &committed_tri_vals,
        false,
        &mut attr_loads,
        &mut dead_sites_raw,
    )?;

    if !cand.is_bvh32 {
        collect_dead_preloop_sites(
            ir,
            &cand.tlas_info,
            cand.header,
            &cand.loop_blocks,
            &mut dead_sites_raw,
        );
    }

    let dead_sites = dead_sites_raw.into_iter().map(|s| (s, 0u32)).collect();
    Ok(FinalizedCandidate {
        live_outs,
        accumulators,
        attr_loads,
        dead_sites,
        committed_inst_vals,
        committed_tri_vals,
    })
}


pub(in crate::ShaderIr::Emit::Lower::RayQuery) enum TlasKind {
    Table((u8, u32)),
    Heap {
        const_off: u32,
        dynamic: Option<Value>,
    },
}


pub(in crate::ShaderIr::Emit::Lower::RayQuery) struct TlasInfo {
    pub(in crate::ShaderIr::Emit::Lower::RayQuery) kind: TlasKind,
    pub(in crate::ShaderIr::Emit::Lower::RayQuery) load_site: Site,

    pub(in crate::ShaderIr::Emit::Lower::RayQuery) tlas_lo_vals: HashSet<Value>,

    pub(in crate::ShaderIr::Emit::Lower::RayQuery) tlas_shr8_lo_vals: HashSet<Value>,
}


pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn trace_tlas_source(
    parts: &Parts<'_>,
    ir: &IrIndex<'_>,
    bvh_ptr_lo: Value,
    header: usize,
    loop_blocks: &HashSet<usize>,
) -> Result<TlasInfo, String> {
    let add_site = *ir
        .def_inst
        .get(&bvh_ptr_lo)
        .ok_or("bvh ptr_lo has no def inst")?;
    let add_inst = ir.inst(add_site);
    let Fields::Valu(add_v) = &add_inst.fields else {
        return Err("bvh ptr_lo def is not VALU".to_owned());
    };
    let mut cur_base_val = None;
    for op in &add_v.src {
        if let Some(sv) = read_op(add_inst, op)
            && let Some(&shl_site) = ir.def_inst.get(&sv)
        {
            let shl_inst = ir.inst(shl_site);
            if shl_inst.name() == "v_lshlrev_b64"
                && let Fields::Valu(shl_v) = &shl_inst.fields
                && shl_v.src.len() >= 2
                && const_u32(&shl_v.src[0]) == Some(5)
            {
                cur_base_val = read_op_word(shl_inst, &shl_v.src[1], 0);
            }
        }
    }
    let cur_base_val = cur_base_val.ok_or("cannot find v_lshlrev_b64(..., 5) feeding bvh ptr")?;
    let base_phi = ir
        .trace_to_header_phi(cur_base_val, header, loop_blocks)
        .ok_or("cannot trace cur_base to header PHI")?;
    let entry_base = ir
        .header_phi_entry_val(base_phi, loop_blocks)
        .ok_or("cur_base PHI has no entry value")?;
    let tlas_base_lo = ir.strip_mov(entry_base);

    let shr_site = *ir
        .def_inst
        .get(&tlas_base_lo)
        .ok_or("tlas_base_lo has no def")?;
    trace_tlas_from_shr(parts, ir, shr_site)
}


pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn trace_tlas_source_bvh32(
    parts: &Parts<'_>,
    ir: &IrIndex<'_>,
    rsrc_lo: Value,
    s_node_phi: Value,
    outer_header: usize,
    outer_blocks: &HashSet<usize>,
) -> Result<(TlasInfo, Option<Site>), String> {
    let mut cur = rsrc_lo;
    let mut visited = HashSet::new();
    let mut shr_site = None;
    for _ in 0..32 {
        if !visited.insert(cur) {
            break;
        }
        if let Some(&(pb, pi)) = ir.def_phi.get(&cur) {
            if pb == outer_header {
                if let Some(ev) = ir.header_phi_entry_val(cur, outer_blocks) {
                    cur = ev;
                    continue;
                }
                break;
            }
            let blk = &ir.p.blocks[pb];
            if let Some(&arg) = blk
                .preds
                .iter()
                .zip(&blk.phis[pi].args)
                .find(|&(&pr, _)| ir.rpo[pr] < ir.rpo[pb])
                .map(|(_, a)| a)
            {
                cur = arg;
                continue;
            }
            break;
        }
        let Some(&site) = ir.def_inst.get(&cur) else {
            break;
        };
        let inst = ir.inst(site);
        match (inst.name(), &inst.fields) {
            ("s_lshr_b64", _) => {
                shr_site = Some(site);
                break;
            }
            ("s_mov_b32", Fields::Sop { src, .. }) if src.len() == 1 => {
                if let Some(n) = read_op(inst, &src[0]) {
                    cur = n;
                    continue;
                }
            }
            ("v_mov_b32" | "v_readfirstlane_b32" | "v_readlane_b32", Fields::Valu(val))
                if !val.src.is_empty() =>
            {
                if let Some(n) = read_op(inst, &val.src[0]) {
                    cur = n;
                    continue;
                }
            }
            _ => {}
        }
        break;
    }
    let shr_site = shr_site.ok_or("cannot trace bvh32 rsrc[0] back to s_lshr_b64")?;
    let tlas_info = trace_tlas_from_shr(parts, ir, shr_site)?;

    let mut tlas_root_load = None;
    if let Some(entry_node) = ir.header_phi_entry_val(s_node_phi, outer_blocks) {
        let entry_node = ir.strip_mov(entry_node);
        if let Some(&ls) = ir.def_inst.get(&entry_node)
            && !outer_blocks.contains(&ls.0)
            && ir.inst(ls).name() == "s_load_dword"
        {
            let safe = ir.inst_uses.get(&entry_node).is_none_or(|us| {
                us.iter().all(|&u| {
                    if outer_blocks.contains(&u.0) {
                        return true;
                    }
                    let ui = ir.inst(u);
                    matches!(ui.name(), "s_cmp_gt_i32" | "s_cmp_lt_i32" | "s_cmp_le_i32" | "s_cmp_ge_i32")
                        && matches!(&ui.fields, Fields::Sop { src, .. } if src.iter().any(|o| const_u32(o) == Some(0)))
                })
            });
            if safe {
                tlas_root_load = Some(ls);
            }
        }
    }

    Ok((tlas_info, tlas_root_load))
}


pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn trace_tlas_from_shr(
    parts: &Parts<'_>,
    ir: &IrIndex<'_>,
    shr_site: Site,
) -> Result<TlasInfo, String> {
    let shr_inst = ir.inst(shr_site);
    if shr_inst.name() != "s_lshr_b64" {
        return Err(format!(
            "expected s_lshr_b64 for tlas_base, got {}",
            shr_inst.name()
        ));
    }
    let Fields::Sop { src, dst, .. } = &shr_inst.fields else {
        return Err("s_lshr_b64 not Sop".to_owned());
    };
    let d0_raw = read_op_word(shr_inst, &src[0], 0).ok_or("missing s_lshr_b64 src lo")?;
    let d0 = ir.strip_mov(d0_raw);

    let load_site = *ir.def_inst.get(&d0).ok_or("tlas d0 has no def")?;
    let load_inst = ir.inst(load_site);
    if !load_inst.name().starts_with("s_load_dword") {
        return Err(format!(
            "expected s_load_dword* for TLAS descriptor, got {}",
            load_inst.name()
        ));
    }
    let addr = parts
        .res
        .scalar
        .iter()
        .find(|&&(s, _)| s == load_site)
        .map(|&(_, a)| a)
        .ok_or("TLAS s_load not in res.scalar")?;
    let rp = parts
        .native
        .layout
        .get(addr.param)
        .copied()
        .ok_or("TLAS address param out of range")?;
    let kind =
        if rp.root == RootType::Table && addr.dynamic.is_none() && addr.offset.is_multiple_of(4) {
            TlasKind::Table((rp.slot, addr.offset / 4))
        } else if rp.root == RootType::ResourceHeap {
            TlasKind::Heap {
                const_off: addr.offset,
                dynamic: addr.dynamic,
            }
        } else {
            return Err(format!(
                "TLAS load not a supported table/heap source: root={:?} off={} dyn={:?}",
                rp.root, addr.offset, addr.dynamic
            ));
        };

    let Fields::Smem {
        data: Some(Operand::Scalar {
            code: ld_reg,
            dwords: ld_dw,
        }),
        ..
    } = load_inst.fields
    else {
        return Err("TLAS s_load has non-scalar data".to_owned());
    };
    if ld_dw < 2 {
        return Err("TLAS s_load < 2 dwords".to_owned());
    }
    let ld_d0 = load_inst.write(Reg::S(ld_reg)).ok_or("missing ld_d0")?;

    let mut tlas_lo_vals = HashSet::new();
    let mut d0_copies = vec![ld_d0];
    let mut idx = 0;
    while idx < d0_copies.len() {
        let v = d0_copies[idx];
        idx += 1;
        if let Some(uses) = ir.inst_uses.get(&v) {
            for &u in uses {
                let ui = ir.inst(u);
                if ui.name() == "s_mov_b32"
                    && let Some(w) = primary_write(ui)
                    && !d0_copies.contains(&w)
                {
                    d0_copies.push(w);
                }
            }
        }
    }
    for &v in &d0_copies {
        if let Some(uses) = ir.inst_uses.get(&v) {
            for &u in uses {
                let ui = ir.inst(u);
                if ui.name() == "s_and_b32"
                    && let Fields::Sop { src, .. } = &ui.fields
                    && src.iter().any(|o| const_u32(o) == Some(0xffff_ff00))
                    && let Some(w) = primary_write(ui)
                {
                    tlas_lo_vals.insert(w);
                }
            }
        }
    }

    let mut tlas_shr8_lo_vals = HashSet::new();
    if let Some(Operand::Scalar {
        code: shr_dst_reg, ..
    }) = *dst
        && let Some(base_lo0) = shr_inst.write(Reg::S(shr_dst_reg))
    {
        let mut shr_work = vec![base_lo0];
        tlas_shr8_lo_vals.insert(base_lo0);
        while let Some(bv) = shr_work.pop() {
            if let Some(uses) = ir.inst_uses.get(&bv) {
                for &u in uses {
                    let ui = ir.inst(u);
                    if matches!(
                        ui.name(),
                        "s_mov_b32" | "v_mov_b32" | "v_readfirstlane_b32" | "v_readlane_b32"
                    ) && ui
                        .reads
                        .iter()
                        .any(|&(r, rv)| rv == bv && is_explicit_read(ui, r))
                        && let Some(w) = primary_write(ui)
                        && tlas_shr8_lo_vals.insert(w)
                    {
                        shr_work.push(w);
                    }
                }
            }
        }

        let mut base_copies = vec![base_lo0];
        let mut seen_base = HashSet::from([base_lo0]);
        let mut bi = 0;
        while bi < base_copies.len() {
            let bv = base_copies[bi];
            bi += 1;
            if let Some(uses) = ir.inst_uses.get(&bv) {
                for &u in uses {
                    let ui = ir.inst(u);
                    if matches!(
                        ui.name(),
                        "s_mov_b32" | "v_mov_b32" | "v_readfirstlane_b32" | "v_readlane_b32"
                    ) && let Some(w) = primary_write(ui)
                        && seen_base.insert(w)
                    {
                        base_copies.push(w);
                    } else if ui.name() == "s_lshl_b64"
                        && let Fields::Sop {
                            src: shl_src,
                            dst: Some(Operand::Scalar { code: shl_dst, .. }),
                            ..
                        } = &ui.fields
                        && shl_src.len() >= 2
                        && const_u32(&shl_src[1]) == Some(8)
                        && read_op_word(ui, &shl_src[0], 0) == Some(bv)
                        && let Some(w) = ui.write(Reg::S(*shl_dst))
                    {
                        tlas_lo_vals.insert(w);
                    }
                }
            }
            if let Some(puses) = ir.phi_uses.get(&bv) {
                for &(pb, pi) in puses {
                    let pv = ir.p.blocks[pb].phis[pi].value;
                    if seen_base.insert(pv) {
                        base_copies.push(pv);
                    }
                }
            }
        }
    }

    let mut work: Vec<Value> = tlas_lo_vals.iter().copied().collect();
    while let Some(v) = work.pop() {
        if let Some(uses) = ir.inst_uses.get(&v) {
            for &u in uses {
                let ui = ir.inst(u);
                if matches!(
                    ui.name(),
                    "s_mov_b32" | "v_mov_b32" | "v_readfirstlane_b32" | "v_readlane_b32"
                ) && let Some(w) = primary_write(ui)
                    && tlas_lo_vals.insert(w)
                {
                    work.push(w);
                }
            }
        }
    }

    Ok(TlasInfo {
        kind,
        load_site,
        tlas_lo_vals,
        tlas_shr8_lo_vals,
    })
}


pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn find_bvh32_active_mask_and_preloop(
    ir: &IrIndex<'_>,
    st: &crate::ShaderIr::Structure::Structured,
    outer_header: usize,
    outer_blocks: &HashSet<usize>,
) -> (Option<Value>, Vec<Value>) {
    let mut preloop_regs = Vec::new();
    let blk = &ir.p.blocks[outer_header];
    let mut lane_bit_vals: HashSet<Value> = HashSet::new();
    for inst in &blk.insts {
        if inst.name() == "v_lshlrev_b32"
            && let Fields::Valu(v) = &inst.fields
            && v.src.len() >= 2
            && const_u32(&v.src[1]) == Some(1)
            && let Some(w) = primary_write(inst)
        {
            lane_bit_vals.insert(w);
            if let Some(mb) = read_op(inst, &v.src[0]) {
                preloop_regs.push(mb);
            }
        }
    }
    for inst in &blk.insts {
        if inst.name() == "v_and_b32"
            && let Fields::Valu(v) = &inst.fields
            && v.src.len() >= 2
        {
            let a = read_op(inst, &v.src[0]);
            let b = read_op(inst, &v.src[1]);
            let s_act = if b.is_some_and(|x| lane_bit_vals.contains(&x)) {
                a
            } else if a.is_some_and(|x| lane_bit_vals.contains(&x)) {
                b
            } else {
                continue;
            };
            if let Some(sa) = s_act
                && let Some(sa_phi) = ir.trace_to_header_phi(sa, outer_header, outer_blocks)
                && let Some(entry_act) = ir.header_phi_entry_val(sa_phi, outer_blocks)
            {
                let m = if st.masks.contains_key(&entry_act) {
                    Some(entry_act)
                } else {
                    let s = ir.strip_mov(entry_act);
                    st.masks.contains_key(&s).then_some(s)
                };
                if m.is_some() {
                    return (m, preloop_regs);
                }
            }
        }
    }
    (None, preloop_regs)
}


pub(in crate::ShaderIr::Emit::Lower::RayQuery) struct LeafFetchInfo {
    pub(in crate::ShaderIr::Emit::Lower::RayQuery) dw0_vals: HashSet<Value>,

    pub(in crate::ShaderIr::Emit::Lower::RayQuery) cur_inst_vals: HashSet<Value>,

    pub(in crate::ShaderIr::Emit::Lower::RayQuery) cur_tri_vals: HashSet<Value>,

    pub(in crate::ShaderIr::Emit::Lower::RayQuery) tri_dw12_vals: HashSet<Value>,
}


pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn expand_forward_in_loop(
    ir: &IrIndex<'_>,
    root: Value,
    header: usize,
    loop_blocks: &HashSet<usize>,
) -> HashSet<Value> {
    let mut set = HashSet::from([root]);
    let mut work = vec![root];
    while let Some(v) = work.pop() {
        if let Some(uses) = ir.inst_uses.get(&v) {
            for &u in uses {
                if !loop_blocks.contains(&u.0) {
                    continue;
                }
                let ui = ir.inst(u);
                let is_mov = match (ui.name(), &ui.fields) {
                    ("v_mov_b32", Fields::Valu(val)) if val.src.len() == 1 => {
                        read_op(ui, &val.src[0]) == Some(v)
                    }
                    ("s_mov_b32", Fields::Sop { src, .. }) if src.len() == 1 => {
                        read_op(ui, &src[0]) == Some(v)
                    }
                    _ => false,
                };
                if is_mov
                    && let Some(w) = primary_write(ui)
                    && set.insert(w)
                {
                    work.push(w);
                }
            }
        }
        if let Some(puses) = ir.phi_uses.get(&v) {
            for &(pb, pi) in puses {
                if pb != header && loop_blocks.contains(&pb) {
                    let pv = ir.p.blocks[pb].phis[pi].value;
                    if set.insert(pv) {
                        work.push(pv);
                    }
                }
            }
        }
    }
    set
}

