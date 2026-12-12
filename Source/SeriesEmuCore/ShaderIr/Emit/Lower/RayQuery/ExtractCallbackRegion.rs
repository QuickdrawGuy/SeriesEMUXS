use super::*;

pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn eval_pre_callback_lane_bit(
    ir: &IrIndex<'_>,
    site: Site,
    inv_d: Value,
    v_t: Value,
    tmax_phi: Option<Value>,
    header: usize,
    loop_blocks: &HashSet<usize>,
) -> PreboundLane {
    let inst = ir.inst(site);
    let name = inst.name();
    let Fields::Valu(v) = &inst.fields else {
        return PreboundLane::Const(true);
    };
    let s0 = v.src.first().and_then(|o| read_op(inst, o));
    let s1 = v.src.get(1).and_then(|o| read_op(inst, o));
    let c0 = v.src.first().and_then(const_u32);
    let c1 = v.src.get(1).and_then(const_u32);
    let is_tmax_val =
        |x: Value| tmax_phi.is_some() && ir.trace_to_header_phi(x, header, loop_blocks) == tmax_phi;
    match name {
        "v_cmp_lt_f32" if c0 == Some(0) && s1 == Some(inv_d) => PreboundLane::CandFrontFace,

        "v_cmpx_eq_u32" | "v_cmpx_gt_u32" | "v_cmpx_ne_u32" | "v_cmp_ne_u32" => {
            PreboundLane::Const(true)
        }

        "v_cmp_lt_i32" if c0 == Some(u32::MAX) => PreboundLane::Const(true),

        "v_cmp_ge_i32" if c1 == Some(0) => PreboundLane::Const(true),

        "v_cmp_gt_i32" => PreboundLane::Const(false),

        "v_cmp_gt_f32" => {
            if c0 == Some(0) && s1 == Some(v_t) {
                PreboundLane::Const(false)
            } else {
                PreboundLane::Const(true)
            }
        }

        "v_cmp_le_f32" => {
            if c0 == Some(0) && s1 == Some(v_t) {
                PreboundLane::Const(true)
            } else {
                PreboundLane::Const(false)
            }
        }

        "v_cmp_lt_f32" => {
            if s0 == Some(v_t) && s1.is_some_and(is_tmax_val) {
                PreboundLane::Const(true)
            } else {
                PreboundLane::Const(false)
            }
        }

        "v_cmp_ge_f32" => {
            if s0 == Some(v_t) && s1.is_some_and(is_tmax_val) {
                PreboundLane::Const(false)
            } else if c1 == Some(0) || s0 == Some(v_t) {
                PreboundLane::Const(true)
            } else {
                PreboundLane::Const(false)
            }
        }

        _ => PreboundLane::Const(true),
    }
}


pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn feeds_latch_state_check(ir: &IrIndex<'_>, start: Value, loop_blocks: &HashSet<usize>) -> bool {
    let mut seen = HashSet::new();
    let mut work = vec![start];
    while let Some(v) = work.pop() {
        if !seen.insert(v) {
            continue;
        }
        if let Some(uses) = ir.inst_uses.get(&v) {
            for &u in uses {
                if !loop_blocks.contains(&u.0) {
                    continue;
                }
                let ui = ir.inst(u);
                if matches!(ui.name(), "v_cmpx_ne_u32" | "v_cmp_ne_u32")
                    && matches!(&ui.fields, Fields::Valu(val) if val.src.len() >= 2 && const_u32(&val.src[0]) == Some(3))
                {
                    return true;
                }
                if matches!(ui.name(), "v_mov_b32" | "v_cndmask_b32")
                    && let Some(w) = primary_write(ui)
                {
                    work.push(w);
                }
            }
        }
        if let Some(puses) = ir.phi_uses.get(&v) {
            for &(pb, pi) in puses {
                if loop_blocks.contains(&pb) {
                    work.push(ir.p.blocks[pb].phis[pi].value);
                }
            }
        }
    }
    false
}


pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn find_updated_header_phi(
    ir: &IrIndex<'_>,
    start: Value,
    header: usize,
    loop_blocks: &HashSet<usize>,
) -> Option<Value> {
    let mut seen = HashSet::new();
    let mut work = vec![start];
    while let Some(v) = work.pop() {
        if !seen.insert(v) {
            continue;
        }
        if let Some(puses) = ir.phi_uses.get(&v) {
            for &(pb, pi) in puses {
                if pb == header {
                    return Some(ir.p.blocks[pb].phis[pi].value);
                }
                if loop_blocks.contains(&pb) {
                    work.push(ir.p.blocks[pb].phis[pi].value);
                }
            }
        }
        if let Some(uses) = ir.inst_uses.get(&v) {
            for &u in uses {
                if !loop_blocks.contains(&u.0) {
                    continue;
                }
                let ui = ir.inst(u);
                if matches!(ui.name(), "v_mov_b32" | "v_cndmask_b32")
                    && let Some(w) = primary_write(ui)
                {
                    work.push(w);
                }
            }
        }
    }
    None
}


pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn extract_callback_region(
    p: &Program,
    st: &crate::ShaderIr::Structure::Structured,
    ir: &IrIndex<'_>,
    search_blk: usize,
    ni: usize,
    loop_blocks: &HashSet<usize>,
) -> Result<(CallbackKind, usize, Vec<Site>), String> {
    let blk = &p.blocks[search_blk];

    if ni + 2 == blk.insts.len() && blk.insts[ni + 1].name() == "s_cbranch_execz" {
        let LaneExit::Branch {
            taken, not_taken, ..
        } = st.exits[search_blk]
        else {
            return Err("non-opaque branch exit is not LaneExit::Branch".to_owned());
        };

        let crate::ShaderIr::IrCore::Exit::Branch {
            taken: raw_taken,
            not_taken: raw_not_taken,
        } = blk.exit
        else {
            return Err("raw exit of non-opaque block is not Branch".to_owned());
        };
        let _ = (taken, not_taken);
        let merge_block = raw_taken;
        let cb_entry = raw_not_taken;
        if !loop_blocks.contains(&cb_entry) || !loop_blocks.contains(&merge_block) {
            return Err("callback entry or merge outside loop".to_owned());
        }

        let mut cb_set = HashSet::new();
        let mut work = vec![cb_entry];
        while let Some(b) = work.pop() {
            if b == merge_block || !cb_set.insert(b) {
                continue;
            }
            if !loop_blocks.contains(&b) {
                return Err(format!("callback block B{b} escapes loop"));
            }
            match st.exits[b] {
                LaneExit::Jump(t) => work.push(t),
                LaneExit::Branch {
                    taken: t,
                    not_taken: f,
                    ..
                } => {
                    work.push(t);
                    work.push(f);
                }
                _ => return Err(format!("callback block B{b} has unsupported exit")),
            }
        }
        let mut blocks: Vec<usize> = cb_set.into_iter().collect();
        blocks.sort_by_key(|&b| ir.rpo[b]);
        let mut sites = Vec::new();
        for &b in &blocks {
            for i in 0..p.blocks[b].insts.len() {
                sites.push((b, i));
            }
        }
        return Ok((
            CallbackKind::Blocks {
                blocks,
                merge_block,
            },
            merge_block,
            sites,
        ));
    }

    if ni + 1 == blk.insts.len()
        && let crate::ShaderIr::IrCore::Exit::Jump(cb_entry) = blk.exit
        && loop_blocks.contains(&cb_entry)
    {
        let saved_reg = blk.insts[..ni].iter().rev().find_map(|ins| {
            if matches!(
                ins.name(),
                "s_mov_b32" | "s_mov_b64" | "s_and_saveexec_b32" | "s_and_saveexec_b64"
            ) && ins.reads.iter().any(|&(r, _)| r == Reg::S(EXEC))
            {
                ins.writes.iter().find_map(|&(r, _)| match r {
                    Reg::S(sr) if sr != EXEC && sr != EXEC + 1 => Some(sr),
                    _ => None,
                })
            } else {
                None
            }
        });
        if let Some(saved_sr) = saved_reg {
            let is_restore_block = |b: usize| -> bool {
                p.blocks[b].insts.iter().any(|ins| {
                    matches!(ins.name(), "s_mov_b32" | "s_mov_b64")
                        && ins.writes.iter().any(|&(r, _)| r == Reg::S(EXEC))
                        && ins.reads.iter().any(|&(r, _)| r == Reg::S(saved_sr))
                })
            };
            let mut merge_found: Option<usize> = None;
            let mut cb_set = HashSet::new();
            let mut work = vec![cb_entry];
            let mut ok = true;
            while let Some(b) = work.pop() {
                if !loop_blocks.contains(&b) {
                    ok = false;
                    break;
                }
                if is_restore_block(b) {
                    match merge_found {
                        None => merge_found = Some(b),
                        Some(prev) if prev == b => {}
                        Some(_) => {
                            ok = false;
                            break;
                        }
                    }
                    continue;
                }
                if !cb_set.insert(b) {
                    continue;
                }
                match st.exits[b] {
                    LaneExit::Jump(t) => work.push(t),
                    LaneExit::Branch {
                        taken: t,
                        not_taken: f,
                        ..
                    } => {
                        work.push(t);
                        work.push(f);
                    }
                    _ => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok
                && let Some(merge_block) = merge_found
                && !cb_set.is_empty()
            {
                let mut blocks: Vec<usize> = cb_set.into_iter().collect();
                blocks.sort_by_key(|&b| ir.rpo[b]);
                let mut sites = Vec::new();
                for &b in &blocks {
                    for i in 0..p.blocks[b].insts.len() {
                        sites.push((b, i));
                    }
                }
                return Ok((
                    CallbackKind::Blocks {
                        blocks,
                        merge_block,
                    },
                    merge_block,
                    sites,
                ));
            }
        }
    }

    let end = (ni + 1..blk.insts.len())
        .find(|&i| {
            let inst = &blk.insts[i];
            matches!(inst.name(), "s_mov_b32" | "s_mov_b64")
                && inst.writes.iter().any(|&(r, _)| r == Reg::S(EXEC))
        })
        .ok_or("cannot find exec restore ending inline non-opaque callback")?;
    let sites: Vec<Site> = (ni + 1..end).map(|i| (search_blk, i)).collect();
    Ok((
        CallbackKind::Inline {
            block: search_blk,
            start: ni + 1,
            end,
        },
        search_blk,
        sites,
    ))
}


pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn callback_sites(p: &Program, cb: &Callback) -> Vec<Site> {
    match &cb.kind {
        CallbackKind::Blocks { blocks, .. } => blocks
            .iter()
            .flat_map(|&b| (0..p.blocks[b].insts.len()).map(move |i| (b, i)))
            .collect(),
        CallbackKind::Inline { block, start, end } => (*start..*end).map(|i| (*block, i)).collect(),
    }
}


pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn is_explicit_read(inst: &Inst, reg: Reg) -> bool {
    let op_reads = |op: &Operand| match (*op, reg) {
        (Operand::Vector { reg: r, dwords }, Reg::V(q)) => {
            u16::from(q) >= u16::from(r) && u16::from(q) < u16::from(r) + u16::from(dwords)
        }
        (Operand::Scalar { code: c, dwords }, Reg::S(q)) if c != crate::ShaderIr::Gfx10::NULL => {
            q >= c && q < c + dwords
        }
        _ => false,
    };
    let name = inst.name();

    let rmw = matches!(
        name,
        "v_fmac_f32" | "v_mac_f32" | "v_fmac_f16" | "v_dot2c_f32_f16" | "v_dot4c_i32_i8"
    ) || name.contains("atomic")
        || name.contains("wrxchg")
        || name.contains("inc_rtn")
        || name.contains("dec_rtn")
        || name.contains("movrel")
        || name.contains("swaprel");
    match &inst.fields {
        Fields::Valu(v) => {
            v.src.iter().any(op_reads) || (rmw && v.dst.as_ref().is_some_and(op_reads))
        }
        Fields::Sop { src, .. } => src.iter().any(op_reads),
        Fields::Smem {
            base,
            soffset,
            data,
            ..
        } => {
            op_reads(base)
                || op_reads(soffset)
                || (name.contains("store") && data.as_ref().is_some_and(op_reads))
        }
        Fields::Flat {
            addr, data, saddr, ..
        } => {
            addr.as_ref().is_some_and(op_reads)
                || saddr.as_ref().is_some_and(op_reads)
                || data.as_ref().is_some_and(op_reads)
        }
        Fields::Buffer {
            data,
            addr,
            rsrc,
            soffset,
            ..
        } => {
            op_reads(addr)
                || op_reads(rsrc)
                || op_reads(soffset)
                || ((name.contains("store") || name.contains("atomic"))
                    && data.as_ref().is_some_and(op_reads))
        }
        Fields::Image {
            data,
            addr,
            rsrc,
            sampler,
            ..
        } => {
            addr.iter().any(op_reads)
                || op_reads(rsrc)
                || sampler.as_ref().is_some_and(op_reads)
                || ((name.contains("store") || name.contains("atomic")) && op_reads(data))
        }
        Fields::Ds { addr, data, .. } => {
            addr.as_ref().is_some_and(op_reads) || data.iter().any(op_reads)
        }
        Fields::Vintrp { src, .. } => op_reads(src),
        Fields::Exp { src, .. } => src.iter().flatten().any(op_reads),
        Fields::Sopp { .. } => false,
    }
}


pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn is_lane_mask_only_read(
    st: &crate::ShaderIr::Structure::Structured,
    inst: &Inst,
    reg: Reg,
    val: Value,
) -> bool {
    let is_mask_val = st.masks.contains_key(&val) || st.highs.contains_key(&val);
    if !is_mask_val {
        return false;
    }
    let name = inst.name();

    if matches!(
        name,
        "v_cndmask_b32" | "v_add_co_ci_u32" | "v_sub_co_ci_u32" | "v_subrev_co_ci_u32"
    ) && let Fields::Valu(v) = &inst.fields
        && let Some(op) = v.src.get(2)
        && matches!((*op, reg), (Operand::Scalar { code, dwords }, Reg::S(q)) if q >= code && q < code + dwords)
    {
        return true;
    }

    if matches!(
        name,
        "s_mov_b32"
            | "s_mov_b64"
            | "s_and_b32"
            | "s_and_b64"
            | "s_or_b32"
            | "s_or_b64"
            | "s_xor_b32"
            | "s_xor_b64"
            | "s_andn2_b32"
            | "s_andn2_b64"
            | "s_orn2_b32"
            | "s_orn2_b64"
            | "s_nand_b32"
            | "s_nand_b64"
            | "s_nor_b32"
            | "s_nor_b64"
            | "s_xnor_b32"
            | "s_xnor_b64"
            | "s_not_b32"
            | "s_not_b64"
            | "s_and_saveexec_b32"
            | "s_and_saveexec_b64"
            | "s_or_saveexec_b32"
            | "s_or_saveexec_b64"
            | "s_xor_saveexec_b32"
            | "s_xor_saveexec_b64"
            | "s_andn2_saveexec_b32"
            | "s_andn2_saveexec_b64"
            | "s_andn2_wrexec_b32"
            | "s_andn2_wrexec_b64"
            | "s_cselect_b32"
            | "s_cselect_b64"
            | "s_wqm_b32"
            | "s_wqm_b64"
    ) {
        let all_mask_writes = inst.writes.iter().all(|&(r, w)| {
            matches!(r, Reg::S(c) if c == EXEC || c == EXEC + 1)
                || r == Reg::Scc
                || st.masks.contains_key(&w)
                || st.highs.contains_key(&w)
        });
        if all_mask_writes {
            return true;
        }
    }
    false
}


#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::ShaderIr::Emit::Lower::RayQuery) struct ClauseSet(pub(in crate::ShaderIr::Emit::Lower::RayQuery) Vec<(Bool, bool)>);


impl ClauseSet {
    pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn from_pair(a: Bool, b: Bool) -> Self {
        let mut v = Vec::with_capacity(2);
        if a != Bool::TRUE {
            v.push((a, true));
        }
        if b != Bool::TRUE && b != a {
            v.push((b, true));
        }
        Self(v)
    }

    pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn with_lit(&self, b: Bool, pol: bool) -> Self {
        if b == Bool::TRUE && pol {
            return self.clone();
        }
        if self.0.contains(&(b, pol)) || self.0.len() >= 12 {
            return self.clone();
        }
        let mut v = self.0.clone();
        v.push((b, pol));
        Self(v)
    }

    pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn meets_with(
        &self,
        st: &crate::ShaderIr::Structure::Structured,
        extra: &[(Bool, bool)],
        meets: &mut crate::ShaderIr::Structure::Meets,
    ) -> bool {
        let mut all = Vec::with_capacity(self.0.len() + extra.len());
        all.extend_from_slice(&self.0);
        for &(b, p) in extra {
            if !(b == Bool::TRUE && p) {
                all.push((b, p));
            }
        }
        if all.is_empty() {
            return true;
        }
        st.bools.meet_seen(&all, meets)
    }
}


#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::ShaderIr::Emit::Lower::RayQuery) enum ObsState {
    Disj(Vec<ClauseSet>),
    Any,
}

