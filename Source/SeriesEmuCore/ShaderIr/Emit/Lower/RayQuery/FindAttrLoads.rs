use super::*;

pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn is_pure_bvh_internal_scratch(
    ir: &IrIndex<'_>,
    start: Value,
    loop_blocks: &HashSet<usize>,
    hit_and_cb_blocks: &HashSet<usize>,
) -> bool {
    let mut visited = HashSet::new();
    let mut work = vec![start];
    let mut saw_bvh_internal_def = false;
    while let Some(v) = work.pop() {
        if !visited.insert(v) {
            continue;
        }
        if let Some(&site) = ir.def_inst.get(&v) {
            if !loop_blocks.contains(&site.0) {
                continue;
            }
            if hit_and_cb_blocks.contains(&site.0) {
                return false;
            }
            saw_bvh_internal_def = true;
        } else if let Some(&(pb, pi)) = ir.def_phi.get(&v) {
            if !loop_blocks.contains(&pb) {
                continue;
            }
            if hit_and_cb_blocks.contains(&pb) {
                return false;
            }
            for &arg in &ir.p.blocks[pb].phis[pi].args {
                work.push(arg);
            }
        }
    }
    saw_bvh_internal_def
}


pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn is_used_outside(ir: &IrIndex<'_>, v: Value, loop_blocks: &HashSet<usize>) -> bool {
    if let Some(uses) = ir.inst_uses.get(&v)
        && uses.iter().any(|&(b, _)| !loop_blocks.contains(&b))
    {
        return true;
    }
    if let Some(puses) = ir.phi_uses.get(&v)
        && puses.iter().any(|&(b, _)| !loop_blocks.contains(&b))
    {
        return true;
    }
    false
}


pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn is_only_exec_or_dead_outside(ir: &IrIndex<'_>, v: Value, loop_blocks: &HashSet<usize>) -> bool {
    if let Some(uses) = ir.inst_uses.get(&v) {
        for &(b, i) in uses {
            if loop_blocks.contains(&b) {
                continue;
            }
            let inst = ir.inst((b, i));
            let is_exec_restore = matches!(inst.name(), "s_mov_b32" | "s_mov_b64")
                && inst
                    .writes
                    .iter()
                    .all(|&(r, _)| matches!(r, Reg::S(c) if c == EXEC || c == EXEC + 1));
            if !is_exec_restore {
                return false;
            }
        }
    }
    if let Some(puses) = ir.phi_uses.get(&v) {
        for &(b, pi) in puses {
            if loop_blocks.contains(&b) {
                continue;
            }
            let phi = &ir.p.blocks[b].phis[pi];

            if ir.inst_uses.contains_key(&phi.value) || ir.phi_uses.contains_key(&phi.value) {
                return false;
            }
        }
    }
    true
}


pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn find_callback_accumulator_next(
    ir: &IrIndex<'_>,
    hp: Value,
    out_v: Value,
    cb: &Callback,
    loop_blocks: &HashSet<usize>,
) -> Option<Value> {
    let cb_sites: HashSet<Site> = callback_sites(ir.p, cb).into_iter().collect();
    let cb_blocks: HashSet<usize> = match &cb.kind {
        CallbackKind::Blocks { blocks, .. } => blocks.iter().copied().collect(),
        CallbackKind::Inline { block, .. } => HashSet::from([*block]),
    };

    let mut visited = HashSet::new();
    let mut work = vec![out_v];
    let mut found = None;
    while let Some(v) = work.pop() {
        if !visited.insert(v) || v == hp {
            continue;
        }
        if let Some(&site) = ir.def_inst.get(&v) {
            if cb_sites.contains(&site) {
                found = Some(v);
                break;
            }

            if loop_blocks.contains(&site.0)
                && ir.inst(site).name() == "v_mov_b32"
                && let Fields::Valu(val) = &ir.inst(site).fields
                && val.src.len() == 1
                && let Some(src) = read_op(ir.inst(site), &val.src[0])
            {
                work.push(src);
            }
        } else if let Some(&(pb, pi)) = ir.def_phi.get(&v) {
            if cb_blocks.contains(&pb) && !matches!(cb.kind, CallbackKind::Inline { .. }) {
                found = Some(v);
                break;
            }
            if loop_blocks.contains(&pb) {
                for &arg in &ir.p.blocks[pb].phis[pi].args {
                    if arg != hp {
                        work.push(arg);
                    }
                }
            }
        }
    }
    found
}


pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn accumulator_is_min_t(
    ir: &IrIndex<'_>,
    hp: Value,
    old: &[Value],
    next_val: Value,
    cb: &Callback,
    loop_blocks: &HashSet<usize>,
) -> bool {
    let is_old = |v: Value| v == hp || old.contains(&v);
    let mut t_vals: HashSet<Value> = HashSet::from([cb.cand_t]);
    let (mut saw_t, mut saw_min) = (false, false);
    let mut seen = HashSet::new();
    let mut work = vec![next_val];
    while let Some(v) = work.pop() {
        if !seen.insert(v) || is_old(v) {
            continue;
        }
        if v == cb.cand_t {
            saw_t = true;
            continue;
        }
        if let Some(&site) = ir.def_inst.get(&v) {
            let inst = ir.inst(site);
            let Fields::Valu(val) = &inst.fields else {
                return false;
            };
            if !loop_blocks.contains(&site.0)
                || val.neg != 0
                || val.abs != 0
                || val.clamp
                || val.omod != 0
                || val.sdwa.is_some()
                || val.dpp.is_some()
            {
                return false;
            }
            let n = match inst.name() {
                "v_mov_b32" => 1,
                "v_cndmask_b32" => 2,
                "v_min_f32" => {
                    saw_min = true;
                    2
                }
                _ => return false,
            };
            if val.src.len() < n {
                return false;
            }
            for op in &val.src[..n] {
                let Some(x) = read_op(inst, op) else {
                    return false;
                };
                if inst.name() == "v_mov_b32" && x == cb.cand_t {
                    t_vals.insert(v);
                }
                work.push(x);
            }
        } else if let Some(&(pb, pi)) = ir.def_phi.get(&v) {
            if !loop_blocks.contains(&pb) {
                return false;
            }
            work.extend(ir.p.blocks[pb].phis[pi].args.iter().copied());
        } else {
            return false;
        }
    }
    if !saw_t {
        return false;
    }
    if saw_min {
        return true;
    }

    callback_sites(ir.p, cb).into_iter().any(|site| {
        let inst = ir.inst(site);
        let Fields::Valu(val) = &inst.fields else {
            return false;
        };
        if val.neg != 0 || val.abs != 0 || val.src.len() < 2 {
            return false;
        }
        let (a, b) = (read_op(inst, &val.src[0]), read_op(inst, &val.src[1]));
        let (Some(a), Some(b)) = (a, b) else {
            return false;
        };
        match inst.name() {
            "v_cmp_lt_f32" | "v_cmpx_lt_f32" => t_vals.contains(&a) && is_old(b),
            "v_cmp_gt_f32" | "v_cmpx_gt_f32" => is_old(a) && t_vals.contains(&b),
            _ => false,
        }
    })
}


pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn is_only_implicit_old_dst_outside(
    ir: &IrIndex<'_>,
    start: Value,
    loop_blocks: &HashSet<usize>,
    other_skipped: &HashSet<usize>,
) -> bool {
    let mut seen = HashSet::new();
    let mut work = vec![start];
    while let Some(v) = work.pop() {
        if !seen.insert(v) {
            continue;
        }
        if let Some(us) = ir.inst_uses.get(&v) {
            for &u in us {
                if loop_blocks.contains(&u.0) || other_skipped.contains(&u.0) {
                    continue;
                }
                let ui = ir.inst(u);
                if ui
                    .reads
                    .iter()
                    .any(|&(reg, rv)| rv == v && is_explicit_read(ui, reg))
                {
                    return false;
                }
            }
        }
        if let Some(ps) = ir.phi_uses.get(&v) {
            for &(pb, pi) in ps {
                if loop_blocks.contains(&pb) || other_skipped.contains(&pb) {
                    continue;
                }
                work.push(ir.p.blocks[pb].phis[pi].value);
            }
        }
    }
    true
}


#[allow(clippy::too_many_arguments)]
pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn find_attr_loads(
    ir: &IrIndex<'_>,
    st: &crate::ShaderIr::Structure::Structured,
    sites: &[Site],
    tlas: &TlasInfo,
    inst_ptr_roots: &HashSet<Value>,
    tri_ptr_roots: &HashSet<Value>,
    candidate: bool,
    attr_loads: &mut Vec<(Site, AttrLoad)>,
    dead_sites: &mut Vec<Site>,
) -> Result<(), String> {
    let site_blocks: HashSet<usize> = sites.iter().map(|&(b, _)| b).collect();
    let inst_ptrs = expand_ptr_vals(ir, inst_ptr_roots, &site_blocks);
    let tri_ptrs = expand_ptr_vals(ir, tri_ptr_roots, &site_blocks);
    let mut meets = crate::ShaderIr::Structure::Meets::default();

    let mut blas_base_loads: Vec<(Site, Value)> = Vec::new();
    let mut blas_base_vals: HashSet<Value> = HashSet::new();
    let mut handled_loads: HashSet<Site> = HashSet::new();

    for &site in sites {
        let inst = ir.inst(site);
        if !inst.name().starts_with("global_load_") {
            continue;
        }
        let Fields::Flat {
            addr: Some(addr_op),
            offset: inst_off,
            ..
        } = &inst.fields
        else {
            continue;
        };
        let Some(addr_lo) = read_op_word(inst, addr_op, 0) else {
            continue;
        };
        let Some(addr_hi) = read_op_word(inst, addr_op, 1) else {
            continue;
        };
        let load_cond = make_load_cond(st, site);

        if let Some(byte_off) = match_instance_addr(
            ir,
            st,
            addr_lo,
            addr_hi,
            *inst_off,
            tlas,
            &inst_ptrs,
            &site_blocks,
            &load_cond,
            &mut meets,
        ) {
            match (inst.name(), byte_off) {
                ("global_load_dword", 48) => {
                    attr_loads.push((
                        site,
                        AttrLoad {
                            source: AttrSource::Single(0),
                            candidate,
                            kind: AttrKind::InstanceId,
                        },
                    ));
                    handled_loads.insert(site);
                }
                ("global_load_dword", 52) => {
                    attr_loads.push((
                        site,
                        AttrLoad {
                            source: AttrSource::Single(0),
                            candidate,
                            kind: AttrKind::InstanceContribution,
                        },
                    ));
                    handled_loads.insert(site);
                }
                ("global_load_dword", 112) => {
                    attr_loads.push((
                        site,
                        AttrLoad {
                            source: AttrSource::Single(0),
                            candidate,
                            kind: AttrKind::InstanceIndex,
                        },
                    ));
                    handled_loads.insert(site);
                }
                ("global_load_dword", 60) => {
                    if let Some(w) = primary_write(inst) {
                        blas_base_loads.push((site, w));
                        blas_base_vals.insert(w);
                    }
                    handled_loads.insert(site);
                }
                ("global_load_dwordx4", 0) => {
                    attr_loads.push((
                        site,
                        AttrLoad {
                            source: AttrSource::Single(0),
                            candidate,
                            kind: AttrKind::ObjToWorldRow(0),
                        },
                    ));
                    handled_loads.insert(site);
                }
                ("global_load_dwordx4", 16) => {
                    attr_loads.push((
                        site,
                        AttrLoad {
                            source: AttrSource::Single(0),
                            candidate,
                            kind: AttrKind::ObjToWorldRow(1),
                        },
                    ));
                    handled_loads.insert(site);
                }
                ("global_load_dwordx4", 32) => {
                    attr_loads.push((
                        site,
                        AttrLoad {
                            source: AttrSource::Single(0),
                            candidate,
                            kind: AttrKind::ObjToWorldRow(2),
                        },
                    ));
                    handled_loads.insert(site);
                }
                (op, off) => {
                    return Err(format!(
                        "unsupported instance node load {op} at offset {off}"
                    ));
                }
            }
        }
    }

    let mut vertex_loads_by_block: BTreeMap<usize, Vec<Site>> = BTreeMap::new();
    for &site in sites {
        if handled_loads.contains(&site) {
            continue;
        }
        let inst = ir.inst(site);
        if !inst.name().starts_with("global_load_") {
            continue;
        }
        let Fields::Flat {
            addr: Some(addr_op),
            offset: inst_off,
            ..
        } = &inst.fields
        else {
            continue;
        };
        let Some(addr_lo) = read_op_word(inst, addr_op, 0) else {
            continue;
        };
        let Some(addr_hi) = read_op_word(inst, addr_op, 1) else {
            continue;
        };
        let load_cond = make_load_cond(st, site);

        if let Some(tri_off) = match_blas_tri_addr(
            ir,
            st,
            addr_lo,
            addr_hi,
            *inst_off,
            &blas_base_vals,
            &tri_ptrs,
            &load_cond,
            &mut meets,
        ) {
            match (inst.name(), tri_off) {
                ("global_load_dword", TriNodeOff::Fixed(48)) => {
                    attr_loads.push((
                        site,
                        AttrLoad {
                            source: AttrSource::Single(0),
                            candidate,
                            kind: AttrKind::GeometryIndexShl8,
                        },
                    ));
                    handled_loads.insert(site);
                }
                ("global_load_dword", TriNodeOff::Fixed(52) | TriNodeOff::PrimIdDynamic) => {
                    attr_loads.push((
                        site,
                        AttrLoad {
                            source: AttrSource::Single(0),
                            candidate,
                            kind: AttrKind::PrimitiveIndex,
                        },
                    ));
                    handled_loads.insert(site);
                }
                ("global_load_dword", TriNodeOff::Fixed(60)) => {
                    attr_loads.push((
                        site,
                        AttrLoad {
                            source: AttrSource::Single(0),
                            candidate,
                            kind: AttrKind::ConstU32(0x0404_0404),
                        },
                    ));
                    handled_loads.insert(site);
                }
                ("global_load_dword", TriNodeOff::BlasHeader(60)) => {
                    attr_loads.push((
                        site,
                        AttrLoad {
                            source: AttrSource::Single(0),
                            candidate,
                            kind: AttrKind::ConstU32(0x00ff_ffff),
                        },
                    ));
                    handled_loads.insert(site);
                }
                ("global_load_dwordx3", TriNodeOff::VertexDynamic) => {
                    vertex_loads_by_block.entry(site.0).or_default().push(site);
                    handled_loads.insert(site);
                }
                (op, off) => {
                    return Err(format!(
                        "unsupported BLAS triangle node load {op} at {off:?}"
                    ));
                }
            }
        }
    }

    for (_, v_sites) in vertex_loads_by_block {
        if v_sites.len() != 3 {
            return Err(format!(
                "expected 3 BLAS vertex loads in block B{}, found {}",
                v_sites[0].0,
                v_sites.len()
            ));
        }
        let roles =
            classify_tri_vertex_loads(ir, [v_sites[0], v_sites[1], v_sites[2]], &site_blocks);
        for (site, role) in v_sites.into_iter().zip(roles) {
            attr_loads.push((
                site,
                AttrLoad {
                    source: AttrSource::Single(0),
                    candidate,
                    kind: AttrKind::SynthTriVertex(role),
                },
            ));
        }
    }

    for (site, bv) in blas_base_loads {
        if blas_base_has_unhandled_load(ir, bv, &handled_loads, &site_blocks) {
            return Err(format!(
                "BLAS base from B{}:{} feeds an unrecognized global_load (e.g. vertex fetch)",
                site.0, site.1
            ));
        }
        dead_sites.push(site);
    }

    Ok(())
}

