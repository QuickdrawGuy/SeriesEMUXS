use super::*;

pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn extract_cull_opacity_from_bfi60(
    ir: &IrIndex<'_>,
    loop_blocks: &HashSet<usize>,
) -> Result<(u32, u32, Option<Value>, Value), String> {
    let mut bfi_site = None;
    for &b in loop_blocks {
        for (i, inst) in ir.p.blocks[b].insts.iter().enumerate() {
            if inst.name() == "v_bfi_b32"
                && let Fields::Valu(v) = &inst.fields
                && v.src.len() >= 3
                && const_u32(&v.src[0]) == Some(60)
            {
                bfi_site = Some((b, i));
                break;
            }
        }
    }
    let bfi_site = bfi_site.ok_or("cannot find v_bfi_b32(..., 60, ...) in instance block")?;
    let bfi_inst = ir.inst(bfi_site);
    let Fields::Valu(bfi_v) = &bfi_inst.fields else {
        unreachable!()
    };
    let flags_bfi_val = primary_write(bfi_inst).ok_or("missing bfi dst")?;
    let shl2_val = read_op(bfi_inst, &bfi_v.src[1]).ok_or("missing bfi src1")?;
    let shl2_site = *ir.def_inst.get(&shl2_val).ok_or("no def for bfi src1")?;
    let shl2_inst = ir.inst(shl2_site);
    if shl2_inst.name() != "v_lshlrev_b32" {
        return Err(format!(
            "expected v_lshlrev_b32 feeding bfi 60, got {}",
            shl2_inst.name()
        ));
    }
    let Fields::Valu(shl2_v) = &shl2_inst.fields else {
        unreachable!()
    };
    let packed_val = read_op(shl2_inst, &shl2_v.src[1]).ok_or("missing shl2 src1")?;
    let packed_site = *ir
        .def_inst
        .get(&packed_val)
        .ok_or("no def for packed flags")?;
    let packed_inst = ir.inst(packed_site);

    let (cull_val, opacity_op) = match (packed_inst.name(), &packed_inst.fields) {
        ("v_and_or_b32", Fields::Valu(v))
            if v.src.len() >= 3 && const_u32(&v.src[1]) == Some(3) =>
        {
            (
                read_op(packed_inst, &v.src[0]).ok_or("missing and_or src0")?,
                v.src[2],
            )
        }
        ("v_or_b32", Fields::Valu(v)) if v.src.len() >= 2 => {
            let mut found = None;
            for (a, b) in [(0, 1), (1, 0)] {
                if let Some(av) = read_op(packed_inst, &v.src[a])
                    && let Some(&and_site) = ir.def_inst.get(&av)
                    && ir.inst(and_site).name() == "v_and_b32"
                    && let Fields::Valu(av2) = &ir.inst(and_site).fields
                    && av2.src.len() >= 2
                {
                    if const_u32(&av2.src[0]) == Some(3)
                        && let Some(cv) = read_op(ir.inst(and_site), &av2.src[1])
                    {
                        found = Some((cv, v.src[b]));
                    } else if const_u32(&av2.src[1]) == Some(3)
                        && let Some(cv) = read_op(ir.inst(and_site), &av2.src[0])
                    {
                        found = Some((cv, v.src[b]));
                    }
                }
            }
            found.ok_or("cannot parse v_or_b32 opacity/cull pattern")?
        }
        _ => {
            return Err(format!(
                "unexpected packed flags op: {}",
                packed_inst.name()
            ));
        }
    };

    let mut dyn_ray_flags = None;
    let opacity_flags = if let Some(c) = const_u32(&opacity_op) {
        match c {
            0 => RayFlag::NONE,
            4 => RayFlag::FORCE_OPAQUE,
            8 => RayFlag::FORCE_NON_OPAQUE,
            other => return Err(format!("unknown constant opacity bits {other}")),
        }
    } else {
        if let Some(ov) = read_op(packed_inst, &opacity_op)
            && let Some(&cm_site) = ir.def_inst.get(&ov)
            && ir.inst(cm_site).name() == "v_cndmask_b32"
            && let Fields::Valu(cm_v) = &ir.inst(cm_site).fields
            && cm_v.src.len() >= 2
        {
            for op in [&cm_v.src[0], &cm_v.src[1]] {
                if let Some(av) = read_op(ir.inst(cm_site), op)
                    && let Some(&asite) = ir.def_inst.get(&av)
                    && ir.inst(asite).name() == "v_and_b32"
                    && let Fields::Valu(av2) = &ir.inst(asite).fields
                    && av2.src.len() >= 2
                {
                    let inner = if const_u32(&av2.src[0]) == Some(12) {
                        read_op(ir.inst(asite), &av2.src[1])
                    } else if const_u32(&av2.src[1]) == Some(12) {
                        read_op(ir.inst(asite), &av2.src[0])
                    } else {
                        None
                    };
                    if let Some(shv) = inner
                        && let Some(&ssite) = ir.def_inst.get(&shv)
                        && ir.inst(ssite).name() == "v_lshlrev_b32"
                        && let Fields::Valu(sv2) = &ir.inst(ssite).fields
                        && sv2.src.len() >= 2
                        && const_u32(&sv2.src[0]) == Some(2)
                        && let Some(df) = read_op(ir.inst(ssite), &sv2.src[1])
                        && !ir
                            .def_block
                            .get(&df)
                            .is_some_and(|b| loop_blocks.contains(b))
                    {
                        dyn_ray_flags = Some(df);
                    }
                }
            }
        }

        RayFlag::NONE
    };

    let cull_site = *ir.def_inst.get(&cull_val).ok_or("no def for cull_val")?;
    let cull_inst = ir.inst(cull_site);
    if cull_inst.name() != "v_mul_i32_i24" {
        return Err(format!(
            "expected v_mul_i32_i24 for cull, got {}",
            cull_inst.name()
        ));
    }
    let Fields::Valu(cv) = &cull_inst.fields else {
        unreachable!()
    };
    let cull_flags = if let Some(k) = const_u32(&cv.src[0]).or_else(|| const_u32(&cv.src[1])) {
        match k as i32 {
            0 => RayFlag::NONE,
            1 => RayFlag::CULL_BACK_FACING_TRIANGLES,
            -1 => RayFlag::CULL_FRONT_FACING_TRIANGLES,
            other => return Err(format!("unexpected cull multiplier {other}")),
        }
    } else if dyn_ray_flags.is_some() {
        RayFlag::NONE
    } else {
        let mut dyn_cull_flags = None;
        for op in [&cv.src[0], &cv.src[1]] {
            if let Some(mv) = read_op(cull_inst, op)
                && let Some(&msite) = ir.def_inst.get(&mv)
                && ir.inst(msite).name() == "v_max_i32"
                && let Fields::Valu(mv2) = &ir.inst(msite).fields
                && mv2.src.len() >= 2
            {
                let inner = if const_u32(&mv2.src[0]) == Some(u32::MAX) {
                    read_op(ir.inst(msite), &mv2.src[1])
                } else if const_u32(&mv2.src[1]) == Some(u32::MAX) {
                    read_op(ir.inst(msite), &mv2.src[0])
                } else {
                    None
                };
                if let Some(bv) = inner
                    && let Some(&bsite) = ir.def_inst.get(&bv)
                    && ir.inst(bsite).name() == "v_bfe_i32"
                    && let Fields::Valu(bv2) = &ir.inst(bsite).fields
                    && bv2.src.len() >= 3
                    && const_u32(&bv2.src[1]) == Some(4)
                    && const_u32(&bv2.src[2]) == Some(2)
                    && let Some(df) = read_op(ir.inst(bsite), &bv2.src[0])
                    && !ir
                        .def_block
                        .get(&df)
                        .is_some_and(|b| loop_blocks.contains(b))
                {
                    dyn_cull_flags = Some(df);
                }
            }
        }
        if let Some(df) = dyn_cull_flags {
            dyn_ray_flags = Some(df);
            RayFlag::NONE
        } else {
            return Err("dynamic cull multiplier not yet supported".to_owned());
        }
    };

    Ok((cull_flags, opacity_flags, dyn_ray_flags, flags_bfi_val))
}


pub(in crate::ShaderIr::Emit::Lower::RayQuery) struct TriHitInfo {
    pub(in crate::ShaderIr::Emit::Lower::RayQuery) tmin: TMin,
    pub(in crate::ShaderIr::Emit::Lower::RayQuery) accept_first_hit: bool,
    pub(in crate::ShaderIr::Emit::Lower::RayQuery) cull_non_opaque: bool,
    pub(in crate::ShaderIr::Emit::Lower::RayQuery) cull_opaque: bool,
    pub(in crate::ShaderIr::Emit::Lower::RayQuery) hit_tri_phi: Option<Value>,
    pub(in crate::ShaderIr::Emit::Lower::RayQuery) hit_inst_phi: Option<Value>,
    pub(in crate::ShaderIr::Emit::Lower::RayQuery) hit_u_phi: Option<Value>,
    pub(in crate::ShaderIr::Emit::Lower::RayQuery) hit_v_phi: Option<Value>,
    pub(in crate::ShaderIr::Emit::Lower::RayQuery) hit_ff_phi: Option<Value>,
    pub(in crate::ShaderIr::Emit::Lower::RayQuery) callback: Option<Callback>,

    pub(in crate::ShaderIr::Emit::Lower::RayQuery) flags_phi: Option<Value>,

    pub(in crate::ShaderIr::Emit::Lower::RayQuery) hit_and_cb_blocks: HashSet<usize>,
}

