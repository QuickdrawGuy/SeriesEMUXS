use super::super::*;

pub(in crate::ShaderIr::Emit) fn with_made<R>(f: impl FnOnce() -> R) -> R {
    let was = MADE.replace(true);
    let r = f();
    MADE.set(was);
    r
}


pub(in crate::ShaderIr::Emit) fn made_on() -> bool {
    MADE.get()
}


pub(in crate::ShaderIr::Emit) fn with_console_branches<R>(f: impl FnOnce() -> R) -> R {
    let was = CONSOLE_BRANCHES.replace(true);
    let r = f();
    CONSOLE_BRANCHES.set(was);
    r
}


pub(in crate::ShaderIr::Emit) fn with_local_waves_any<R>(f: impl FnOnce() -> R) -> R {
    let was = LOCAL_ANY.replace(true);
    let r = with_local_waves(f);
    LOCAL_ANY.set(was);
    r
}


pub(in crate::ShaderIr::Emit) fn with_local_waves<R>(f: impl FnOnce() -> R) -> R {
    let was = LOCAL_WAVES.replace(true);
    let r = f();
    LOCAL_WAVES.set(was);
    r
}


pub(in crate::ShaderIr::Emit) const ONLY_DATA: &str = "a descriptor read only as data";


pub(in crate::ShaderIr::Emit) fn with_measured_descriptors<R>(f: impl FnOnce() -> R) -> R {
    let was = MEASURED.replace(true);
    let r = f();
    MEASURED.set(was);
    r
}


pub(in crate::ShaderIr::Emit) fn with_quad_mask<R>(f: impl FnOnce() -> R) -> R {
    let was = QUAD_MASK.replace(true);
    let r = f();
    QUAD_MASK.set(was);
    r
}


pub(in crate::ShaderIr::Emit) fn with_lane_pairs<R>(f: impl FnOnce() -> R) -> R {
    let was = LANE_PAIRS.replace(true);
    let r = f();
    LANE_PAIRS.set(was);
    r
}


pub(in crate::ShaderIr::Emit::Lower) fn implicit_derivatives(name: &str) -> bool {
    matches!(
        name,
        "image_sample"
            | "image_sample_o"
            | "image_sample_cl"
            | "image_sample_b"
            | "image_sample_b_cl"
    )
}


pub(in crate::ShaderIr::Emit::Lower) fn quad_swizzle(offset: u32) -> bool {
    offset & 0x8000 != 0 || offset & 0x1C == 0x1C && offset & 0x380 == 0 && offset >> 10 & 0x1F < 4
}


pub(in crate::ShaderIr::Emit) fn lane_reads(p: &Program, stage: HwStage, wave64: bool) -> [usize; 3] {
    let mut n = [0; 3];
    for inst in p.blocks.iter().flat_map(|b| &b.insts) {
        let name = inst.name();
        match (stage, &inst.fields) {
            (
                HwStage::Ps,
                Fields::Ds {
                    offset0, offset1, ..
                },
            ) if name == "ds_swizzle_b32" => {
                n[0] += usize::from(quad_swizzle(u32::from(*offset0) | u32::from(*offset1) << 8));
            }
            (HwStage::Ps, Fields::Valu(v)) => {
                n[0] += usize::from(matches!(v.dpp, Some(Dpp::Row { ctrl: 0..=0xFF, .. })));
            }
            (HwStage::Cs, _) if implicit_derivatives(name) => n[1] += 1,
            (HwStage::Cs, _) if wave64 && name == "ds_bpermute_b32" => n[2] += 1,
            _ => {}
        }
    }
    n
}


pub fn host_uses_wave32() -> bool {
    if LANE_PAIRS.get() {
        return false;
    }
    #[cfg(test)]
    if let Some(lanes) = TEST_HOST_WAVE.get() {
        return lanes == 32;
    }
    HOST_MAX_WAVE.load(std::sync::atomic::Ordering::Relaxed) == 32
}


pub(in crate::ShaderIr::Emit) fn reads_mask_as_data(st: &Structured, i: &Inst) -> bool {
    let is_mask = |v: Value| st.masks.contains_key(&v) || st.highs.contains_key(&v);
    let ops: Vec<&Operand> = match &i.fields {
        Fields::Sop { .. }
            if i.writes
                .iter()
                .any(|&(r, w)| matches!(r, Reg::S(_)) && is_mask(w)) =>
        {
            return false;
        }
        Fields::Sop { src, .. } => src.iter().collect(),
        Fields::Valu(v)
            if !matches!(i.name(), "v_cndmask_b32") && !i.name().contains("_co_ci_") =>
        {
            v.src.iter().collect()
        }
        _ => return false,
    };
    ops.into_iter().any(|op| match *op {
        Operand::Scalar { code, .. } if code != NULL => i.read(Reg::S(code)).is_some_and(is_mask),
        _ => false,
    })
}


pub(in crate::ShaderIr::Emit::Lower) type PackedLayout = Vec<(u8, Vec<(u8, u8, u8, u8)>)>;


pub(in crate::ShaderIr::Emit::Lower) fn packed_layout(elements: &[SigElement], packs: &[(u8, Option<u8>)]) -> PackedLayout {
    let of_row = |r: u8| {
        let mut of: Vec<&SigElement> = elements
            .iter()
            .filter(|e| e.row == Some(u32::from(r)))
            .collect();
        of.sort_by_key(|e| e.col);
        of
    };
    let mut packs = packs.to_vec();
    packs.sort_unstable();
    packs.dedup_by_key(|p| p.0);

    let mut layout: Vec<(u8, u8, Vec<(u8, u8, u8, u8)>)> = Vec::new();
    let mut behind = Vec::new();
    for &(a, b) in &packs {
        let mut placed = Vec::new();
        let mut at = 0u8;
        if !of_row(a).is_empty() {
            for r in [Some(a), b].into_iter().flatten() {
                let of = of_row(r);
                let Some((lead, more)) = of.split_first() else {
                    continue;
                };
                placed.push((at, r, lead.col, lead.cols));
                at += lead.cols.div_ceil(2);
                behind.extend(more.iter().map(|e| (r, e.col, e.cols)));
            }
        }
        layout.push((a, at, placed));
    }
    behind.sort_unstable();
    for (r, col, cols) in behind {
        let need = cols.div_ceil(2);
        if let Some(p) = layout.iter_mut().find(|p| p.1 + need <= 4) {
            p.2.push((p.1, r, col, cols));
            p.1 += need;
        }
    }
    layout.into_iter().map(|(a, _, of)| (a, of)).collect()
}


pub(in crate::ShaderIr::Emit::Lower) fn packed_half(
    elements: &[SigElement],
    packs: &[(u8, Option<u8>)],
    a: u8,
    h: u8,
) -> Option<(u8, u8)> {
    let layout = packed_layout(elements, packs);
    let (_, of) = layout.iter().find(|p| p.0 == a)?;
    of.iter().find_map(|&(dword, row, col, cols)| {
        let k = h.checked_sub(2 * dword)?;
        (k < cols).then_some((row, col + k))
    })
}


pub(in crate::ShaderIr::Emit::Lower) fn input_packs(io: &StageIo, inputs: &[SigElement]) -> Vec<(u8, Option<u8>)> {
    let StageIo::Ps {
        inputs: entries, ..
    } = io
    else {
        return Vec::new();
    };
    let partners = half_input_partners(io, inputs);
    entries
        .iter()
        .filter(|i| i.fp16 && i.pack2)
        .map(|i| {
            let b = if i.row2 != i.row {
                Some(i.row2)
            } else {
                partners.get(&i.row).copied()
            };
            (i.row, b)
        })
        .collect()
}


pub(in crate::ShaderIr::Emit::Lower) fn half_outputs(io: &StageIo, outputs: &[SigElement]) -> HashMap<u8, (bool, Option<u8>)> {
    let entries = match io {
        StageIo::Vs { outputs, .. } => outputs,
        StageIo::Ms(ms) => &ms.outputs,
        _ => return HashMap::new(),
    };
    let per_vertex = || entries.iter().filter(|o| o.param & 0x80 == 0);
    let mut free: Vec<u8> = outputs
        .iter()
        .filter(|e| e.half && e.kind == 0)
        .filter_map(|e| u8::try_from(e.row?).ok())
        .filter(|&r| !per_vertex().any(|o| o.row == r))
        .collect();
    free.sort_unstable();
    free.dedup();
    let mut halves: Vec<_> = per_vertex().filter(|o| o.fp16).collect();
    halves.sort_by_key(|o| o.row);
    halves
        .into_iter()
        .map(|o| {
            let b = o
                .pack2
                .then(|| free.iter().position(|&r| r > o.row))
                .flatten();
            (o.row, (o.pack2, b.map(|i| free.remove(i))))
        })
        .collect()
}


pub(in crate::ShaderIr::Emit::Lower) fn half_input_partners(io: &StageIo, inputs: &[SigElement]) -> HashMap<u8, u8> {
    let StageIo::Ps {
        inputs: entries, ..
    } = io
    else {
        return HashMap::new();
    };
    let packed = || entries.iter().filter(|i| i.fp16 && i.pack2);
    let mut free: Vec<u8> = inputs
        .iter()
        .filter(|e| e.half && e.kind == 0)
        .filter_map(|e| u8::try_from(e.row?).ok())
        .filter(|&r| !entries.iter().any(|i| i.row == r))
        .filter(|&r| !packed().any(|i| i.row2 != i.row && i.row2 == r))
        .collect();
    free.sort_unstable();
    free.dedup();
    let mut missing: Vec<_> = packed().filter(|i| i.row2 == i.row).collect();
    missing.sort_by_key(|i| i.row);
    let mut partners = HashMap::new();
    for i in missing {
        if let Some(k) = free.iter().position(|&r| r > i.row) {
            partners.insert(i.row, free.remove(k));
        }
    }
    partners
}


pub(in crate::ShaderIr::Emit::Lower) fn unsupported(offset: usize, what: Why) -> Stop {
    Stop::Fail(ShaderError::Unsupported { offset, what })
}


pub(in crate::ShaderIr::Emit) fn early_depth(io: &StageIo, outputs: &[SigElement]) -> bool {
    const DEPTH_BEFORE_SHADER: u32 = 1 << 12;

    const EXPORTS: u32 = 0b111 | 1 << 8;
    let StageIo::Ps {
        db_shader_control, ..
    } = io
    else {
        return false;
    };

    db_shader_control & DEPTH_BEFORE_SHADER != 0
        && db_shader_control & EXPORTS == 0
        && !outputs
            .iter()
            .any(|o| matches!(o.kind, 14 | 17 | 18 | 19 | 20))
}


/// Maps each hardware color export slot to its DXIL output signature element.
///
/// Pixel shaders may pack color exports densely across the `N` targets enabled in
/// `CB_SHADER_MASK` (`mrt0..mrtN-1`). Dense remapping is applied only when every
/// enabled target has a signature output and the shader exports that exact contiguous
/// prefix; partial export subsets retain direct row indexing.
#[inline]
pub(in crate::ShaderIr::Emit::Lower) fn color_outputs(
    stage: &StageIo,
    outputs: &[SigElement],
    exports: &[Export],
) -> [Option<usize>; 8] {
    let mut direct = [None; 8];
    let StageIo::Ps { cb_shader_mask, .. } = stage else {
        return direct;
    };

    let mut present_mask = 0u8;
    for (id, elem) in outputs.iter().enumerate() {
        if elem.kind == 16
            && let Some(row @ 0..=7) = elem.row
        {
            let bit = 1u8 << row;
            if (present_mask & bit) == 0 {
                present_mask |= bit;
                direct[row as usize] = Some(id);
                if present_mask == 0xff {
                    break;
                }
            }
        }
    }

    // Collapse each 4-bit CB_SHADER_MASK nibble into an 8-bit enabled-target mask.
    let raw_mask = *cb_shader_mask as u32;
    let mut enabled_mask = 0u8;
    for row in 0..8u8 {
        enabled_mask |= u8::from(((raw_mask >> (row * 4)) & 0xf) != 0) << row;
    }

    // Every enabled target must have a backing signature output to remap densely.
    if (present_mask & enabled_mask) != enabled_mask {
        return direct;
    }

    // If present and enabled targets are identical and already contiguous from slot 0,
    // the compacted table equals `direct` regardless of exports.
    let expected_slots = ((1u16 << enabled_mask.count_ones()) - 1) as u8;
    if present_mask == enabled_mask && enabled_mask == expected_slots {
        return direct;
    }

    let mut exported_slots = 0u8;
    for export in exports {
        if let Target::Color(n @ 0..=7) = export.target {
            let bit = 1u8 << n;
            if (bit & !expected_slots) != 0 {
                return direct;
            }
            exported_slots |= bit;
        }
    }

    if exported_slots != expected_slots {
        return direct;
    }

    let mut compact = [None; 8];
    let mut remaining = enabled_mask;
    let mut dst = 0usize;
    while remaining != 0 {
        let row = remaining.trailing_zeros() as usize;
        remaining &= remaining - 1;
        compact[dst] = direct[row];
        dst += 1;
    }
    compact
}
