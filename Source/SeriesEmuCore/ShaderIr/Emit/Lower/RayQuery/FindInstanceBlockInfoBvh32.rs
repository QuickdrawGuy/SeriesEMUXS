use super::*;

pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn find_leaf_fetch_info_bvh32(
    ir: &IrIndex<'_>,
    inner_bvh: Site,
    inner_v_node: Value,
    s_node_phi: Value,
    outer_header: usize,
    outer_blocks: &HashSet<usize>,
    inner_blocks: &HashSet<usize>,
) -> Result<LeafFetchInfo, String> {
    let mut dw0_vals = HashSet::new();
    for &b in outer_blocks {
        if inner_blocks.contains(&b) {
            continue;
        }
        for inst in &ir.p.blocks[b].insts {
            if inst.name() == "s_load_dwordx4"
                && let Fields::Smem {
                    data: Some(Operand::Scalar { code, .. }),
                    soffset,
                    offset,
                    ..
                } = &inst.fields
                && *offset == 0
                && const_u32(soffset) == Some(0)
                && let Some(d0) = inst.write(Reg::S(*code))
            {
                dw0_vals.extend(expand_forward_in_loop(ir, d0, outer_header, outer_blocks));
            }
        }
    }
    if dw0_vals.is_empty() {
        return Err("no outer s_load_dwordx4 instance fetch in bvh32 loop".to_owned());
    }

    let cur_inst_vals = expand_forward_in_loop(ir, s_node_phi, outer_header, outer_blocks);

    let mut cur_tri_val = None;
    let mut tri_dw12_val = None;
    for &b in inner_blocks {
        if !ir.dominates(inner_bvh.0, b) {
            continue;
        }
        let blk = &ir.p.blocks[b];
        let mut blk_has_tri_load = false;
        for inst in &blk.insts {
            if inst.name() == "global_load_dword"
                && let Fields::Flat {
                    addr: Some(addr_op),
                    ..
                } = &inst.fields
                && let Some(alo) = read_op_word(inst, addr_op, 0)
            {
                let (_, off) = strip_const_byte_offset(ir, alo, 0);
                if off == 48 {
                    blk_has_tri_load = true;
                    tri_dw12_val = primary_write(inst);
                }
            }
        }
        if blk_has_tri_load {
            for inst in &blk.insts {
                if inst.name() == "v_mov_b32"
                    && let Fields::Valu(v) = &inst.fields
                    && v.src.len() == 1
                    && read_op(inst, &v.src[0]) == Some(inner_v_node)
                {
                    cur_tri_val = primary_write(inst);
                    break;
                }
            }
            if cur_tri_val.is_some() {
                break;
            }
        }
    }
    let cur_tri_val =
        cur_tri_val.ok_or("cannot find inner bvh32 cur_tri copy beside [tri+48] load")?;
    let cur_tri_vals = expand_forward_in_loop(ir, cur_tri_val, outer_header, outer_blocks);
    let tri_dw12_vals = tri_dw12_val
        .map(|v| expand_forward_in_loop(ir, v, outer_header, outer_blocks))
        .unwrap_or_default();

    Ok(LeafFetchInfo {
        dw0_vals,
        cur_inst_vals,
        cur_tri_vals,
        tri_dw12_vals,
    })
}


pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn find_leaf_fetch_info(
    ir: &IrIndex<'_>,
    bvh_site: Site,
    header: usize,
    loop_blocks: &HashSet<usize>,
) -> Result<LeafFetchInfo, String> {
    let mut found = None;
    for &b in loop_blocks {
        if !ir.dominates(bvh_site.0, b) {
            continue;
        }
        let block = &ir.p.blocks[b];
        for (i, inst) in block.insts.iter().enumerate() {
            if inst.name() == "global_load_dwordx4" {
                if found.is_some() {
                    return Err("multiple global_load_dwordx4 inside BVH loop".to_owned());
                }
                found = Some((b, i));
            }
        }
    }
    let load_site = found.ok_or("no global_load_dwordx4 leaf/instance fetch in BVH loop")?;
    let load_inst = ir.inst(load_site);
    let Fields::Flat {
        dst: Some(Operand::Vector { reg, .. }),
        ..
    } = load_inst.fields
    else {
        return Err("leaf global_load_dwordx4 has non-vector dst".to_owned());
    };
    let inst_dwords: [Value; 4] = [0, 1, 2, 3]
        .map(|k| {
            load_inst
                .write(Reg::V(reg + k))
                .ok_or("missing dwordx4 dst")
        })
        .into_iter()
        .collect::<Result<Vec<_>, _>>()
        .map_err(|s| s.to_owned())?
        .try_into()
        .unwrap();

    let blk = &ir.p.blocks[load_site.0];
    let mut is_inst_mask = None;
    let mut cur_node_val = None;
    for inst in &blk.insts {
        if inst.name() == "v_lshrrev_b32"
            && let Fields::Valu(v) = &inst.fields
            && v.src.len() >= 2
            && const_u32(&v.src[0]) == Some(3)
        {
            cur_node_val = read_op(inst, &v.src[1]);
        }
        if inst.name() == "v_cmp_eq_u32"
            && let Fields::Valu(v) = &inst.fields
            && v.src.len() >= 2
            && (const_u32(&v.src[0]) == Some(6) || const_u32(&v.src[1]) == Some(6))
        {
            is_inst_mask = primary_write(inst);
        }
    }
    let is_inst_mask =
        is_inst_mask.ok_or("cannot find v_cmp_eq_u32(..., 6, kind) in leaf fetch block")?;
    let cur_node_val = cur_node_val.ok_or("cannot find cur_node in leaf fetch block")?;

    let mut cur_inst_val = None;
    let mut cur_tri_val = None;
    for inst in &blk.insts {
        if inst.name() == "v_cndmask_b32"
            && let Fields::Valu(v) = &inst.fields
            && v.src.len() >= 3
            && read_op(inst, &v.src[2]) == Some(is_inst_mask)
        {
            let s0 = read_op(inst, &v.src[0]);
            let s1 = read_op(inst, &v.src[1]);
            if s1 == Some(cur_node_val) {
                cur_inst_val = primary_write(inst);
            } else if s0 == Some(cur_node_val) {
                cur_tri_val = primary_write(inst);
            }
        }
    }
    let cur_inst_val = cur_inst_val.ok_or("cannot find cur_inst cndmask in leaf fetch block")?;
    let cur_tri_val = cur_tri_val.ok_or("cannot find cur_tri cndmask in leaf fetch block")?;
    let dw0_vals = expand_forward_in_loop(ir, inst_dwords[0], header, loop_blocks);
    let cur_inst_vals = expand_forward_in_loop(ir, cur_inst_val, header, loop_blocks);
    let cur_tri_vals = expand_forward_in_loop(ir, cur_tri_val, header, loop_blocks);

    Ok(LeafFetchInfo {
        tri_dw12_vals: dw0_vals.clone(),
        dw0_vals,
        cur_inst_vals,
        cur_tri_vals,
    })
}


pub(in crate::ShaderIr::Emit::Lower::RayQuery) struct InstanceBlockInfo {
    pub(in crate::ShaderIr::Emit::Lower::RayQuery) mask: InstanceMask,

    pub(in crate::ShaderIr::Emit::Lower::RayQuery) cull_flags: u32,

    pub(in crate::ShaderIr::Emit::Lower::RayQuery) opacity_flags: u32,

    pub(in crate::ShaderIr::Emit::Lower::RayQuery) dyn_ray_flags: Option<Value>,

    pub(in crate::ShaderIr::Emit::Lower::RayQuery) flags_bfi_val: Value,
}


pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn find_instance_block_info(
    ir: &IrIndex<'_>,
    leaf: &LeafFetchInfo,
    loop_blocks: &HashSet<usize>,
) -> Result<InstanceBlockInfo, String> {
    let mut mask = None;
    'mask_search: for &dw0 in &leaf.dw0_vals {
        let Some(uses) = ir.inst_uses.get(&dw0) else {
            continue;
        };
        for &u in uses {
            if !loop_blocks.contains(&u.0) {
                continue;
            }
            let inst = ir.inst(u);
            let Fields::Valu(v) = &inst.fields else {
                continue;
            };
            match inst.name() {
                "v_lshrrev_b32" if v.src.len() >= 2 => {
                    if let Some(shift) = const_u32(&v.src[0])
                        && (24..=31).contains(&shift)
                        && read_op(inst, &v.src[1]) == Some(dw0)
                    {
                        mask = Some(InstanceMask::Const(1u8 << (shift - 24)));
                        break 'mask_search;
                    }
                }
                "v_and_b32" if v.src.len() >= 2 => {
                    let other = if read_op(inst, &v.src[0]) == Some(dw0) {
                        &v.src[1]
                    } else if read_op(inst, &v.src[1]) == Some(dw0) {
                        &v.src[0]
                    } else {
                        continue;
                    };
                    let imm_opt = const_u32(other)
                        .or_else(|| read_op(inst, other).and_then(|x| ir.const_val(x)));
                    if let Some(imm) = imm_opt {
                        if imm != 0 && (imm & 0x00ff_ffff) == 0 {
                            mask = Some(InstanceMask::Const((imm >> 24) as u8));
                            break 'mask_search;
                        }
                    } else if let Some(sv) = read_op(inst, other) {
                        if let Some(&shl_site) = ir.def_inst.get(&sv) {
                            let shl_inst = ir.inst(shl_site);
                            let shifted = match (shl_inst.name(), &shl_inst.fields) {
                                ("s_lshl_b32", Fields::Sop { src, .. })
                                    if src.len() >= 2 && const_u32(&src[1]) == Some(24) =>
                                {
                                    read_op(shl_inst, &src[0])
                                }
                                ("v_lshlrev_b32", Fields::Valu(sv2))
                                    if sv2.src.len() >= 2 && const_u32(&sv2.src[0]) == Some(24) =>
                                {
                                    read_op(shl_inst, &sv2.src[1])
                                }
                                _ => None,
                            };
                            if let Some(raw) = shifted
                                && !ir
                                    .def_block
                                    .get(&raw)
                                    .is_some_and(|b| loop_blocks.contains(b))
                            {
                                mask = Some(InstanceMask::Value(raw));
                                break 'mask_search;
                            }
                        }
                        if !ir
                            .def_block
                            .get(&sv)
                            .is_some_and(|b| loop_blocks.contains(b))
                        {
                            mask = Some(InstanceMask::ValueShr24(sv));
                            break 'mask_search;
                        }
                    }
                }
                "v_cmp_lt_u32" if v.src.len() >= 2 => {
                    if let Some(k) = const_u32(&v.src[0])
                        && read_op(inst, &v.src[1]) == Some(dw0)
                        && k >= 0x00ff_ffff
                        && k.wrapping_add(1).is_power_of_two()
                    {
                        let m = ((!k) >> 24) as u8;
                        if m != 0 {
                            mask = Some(InstanceMask::Const(m));
                            break 'mask_search;
                        }
                    }
                }
                _ => {}
            }
        }
    }
    let mask = mask.ok_or("cannot determine instance mask in kind==6 block")?;
    let (cull_flags, opacity_flags, dyn_ray_flags, flags_bfi_val) =
        extract_cull_opacity_from_bfi60(ir, loop_blocks)?;

    Ok(InstanceBlockInfo {
        mask,
        cull_flags,
        opacity_flags,
        dyn_ray_flags,
        flags_bfi_val,
    })
}


pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn find_instance_block_info_bvh32(
    ir: &IrIndex<'_>,
    leaf: &LeafFetchInfo,
    outer_blocks: &HashSet<usize>,
    inner_blocks: &HashSet<usize>,
) -> Result<InstanceBlockInfo, String> {
    let mut mask = None;
    'mask_search: for &dw0 in &leaf.dw0_vals {
        let Some(uses) = ir.inst_uses.get(&dw0) else {
            continue;
        };
        for &u in uses {
            if !outer_blocks.contains(&u.0) || inner_blocks.contains(&u.0) {
                continue;
            }
            let inst = ir.inst(u);
            let Fields::Sop { src, .. } = &inst.fields else {
                continue;
            };
            match inst.name() {
                "s_and_b32" if src.len() >= 2 => {
                    let other = if read_op(inst, &src[0]) == Some(dw0) {
                        &src[1]
                    } else if read_op(inst, &src[1]) == Some(dw0) {
                        &src[0]
                    } else {
                        continue;
                    };
                    let imm_opt = const_u32(other)
                        .or_else(|| read_op(inst, other).and_then(|x| ir.const_val(x)));
                    if let Some(imm) = imm_opt {
                        if imm != 0 && (imm & 0x00ff_ffff) == 0 {
                            mask = Some(InstanceMask::Const((imm >> 24) as u8));
                            break 'mask_search;
                        }
                    } else if let Some(sv) = read_op(inst, other) {
                        if let Some(&shl_site) = ir.def_inst.get(&sv) {
                            let shl_inst = ir.inst(shl_site);
                            if shl_inst.name() == "s_lshl_b32"
                                && let Fields::Sop { src: ss, .. } = &shl_inst.fields
                                && ss.len() >= 2
                                && const_u32(&ss[1]) == Some(24)
                                && let Some(raw) = read_op(shl_inst, &ss[0])
                                && !ir
                                    .def_block
                                    .get(&raw)
                                    .is_some_and(|b| outer_blocks.contains(b))
                            {
                                mask = Some(InstanceMask::Value(raw));
                                break 'mask_search;
                            }
                        }
                        if !ir
                            .def_block
                            .get(&sv)
                            .is_some_and(|b| outer_blocks.contains(b))
                        {
                            mask = Some(InstanceMask::ValueShr24(sv));
                            break 'mask_search;
                        }
                    }
                }

                "s_cmp_lt_i32" | "s_cmp_ge_i32"
                    if src.len() >= 2
                        && read_op(inst, &src[0]) == Some(dw0)
                        && const_u32(&src[1]) == Some(0) =>
                {
                    mask = Some(InstanceMask::Const(0x80));
                    break 'mask_search;
                }
                "s_cmp_gt_i32" | "s_cmp_le_i32"
                    if src.len() >= 2
                        && const_u32(&src[0]) == Some(0)
                        && read_op(inst, &src[1]) == Some(dw0) =>
                {
                    mask = Some(InstanceMask::Const(0x80));
                    break 'mask_search;
                }

                "s_lshr_b32"
                    if src.len() >= 2
                        && read_op(inst, &src[0]) == Some(dw0)
                        && const_u32(&src[1]).is_some_and(|s| (24..=31).contains(&s)) =>
                {
                    let shift = const_u32(&src[1]).unwrap();
                    let mut m = 1u32 << (shift - 24);

                    if let Some(w) = primary_write(inst)
                        && let Some(wuses) = ir.inst_uses.get(&w)
                    {
                        for &wu in wuses {
                            let wui = ir.inst(wu);
                            if wui.name() == "s_and_b32"
                                && let Fields::Sop { src: ws, .. } = &wui.fields
                                && ws.len() >= 2
                                && let Some(k) = const_u32(&ws[0]).or_else(|| const_u32(&ws[1]))
                            {
                                m = (k << (shift - 24)) & 0xff;
                                break;
                            }
                        }
                    }
                    if m != 0 {
                        mask = Some(InstanceMask::Const(m as u8));
                        break 'mask_search;
                    }
                }
                "s_bfe_u32" if src.len() >= 2 && read_op(inst, &src[0]) == Some(dw0) => {
                    if let Some(imm) = const_u32(&src[1]) {
                        let off = imm & 0x1f;
                        let width = (imm >> 16) & 0x7f;
                        if off >= 24 && (1..=8).contains(&width) {
                            let m = (((1u32 << width) - 1) << (off - 24)) & 0xff;
                            if m != 0 {
                                mask = Some(InstanceMask::Const(m as u8));
                                break 'mask_search;
                            }
                        }
                    }
                }
                "s_bitcmp1_b32" if src.len() >= 2 && read_op(inst, &src[0]) == Some(dw0) => {
                    if let Some(bit) = const_u32(&src[1])
                        && (24..=31).contains(&bit)
                    {
                        mask = Some(InstanceMask::Const(1u8 << (bit - 24)));
                        break 'mask_search;
                    }
                }
                "s_cmp_lt_u32" if src.len() >= 2 && read_op(inst, &src[1]) == Some(dw0) => {
                    let k_opt = const_u32(&src[0])
                        .or_else(|| read_op(inst, &src[0]).and_then(|x| ir.const_val(x)));
                    if let Some(k) = k_opt
                        && k >= 0x00ff_ffff
                        && k.wrapping_add(1).is_power_of_two()
                    {
                        let m = ((!k) >> 24) as u8;
                        if m != 0 {
                            mask = Some(InstanceMask::Const(m));
                            break 'mask_search;
                        }
                    }
                }
                "s_cmp_gt_u32" if src.len() >= 2 && read_op(inst, &src[0]) == Some(dw0) => {
                    let k_opt = const_u32(&src[1])
                        .or_else(|| read_op(inst, &src[1]).and_then(|x| ir.const_val(x)));
                    if let Some(k) = k_opt
                        && k >= 0x00ff_ffff
                        && k.wrapping_add(1).is_power_of_two()
                    {
                        let m = ((!k) >> 24) as u8;
                        if m != 0 {
                            mask = Some(InstanceMask::Const(m));
                            break 'mask_search;
                        }
                    }
                }
                _ => {}
            }
        }
    }
    let mask = mask.ok_or("cannot determine scalar instance mask in bvh32 outer loop")?;
    let (cull_flags, opacity_flags, dyn_ray_flags, flags_bfi_val) =
        extract_cull_opacity_from_bfi60(ir, outer_blocks)?;

    Ok(InstanceBlockInfo {
        mask,
        cull_flags,
        opacity_flags,
        dyn_ray_flags,
        flags_bfi_val,
    })
}

