use super::*;

#[cfg_attr(not(test), allow(dead_code))]
pub(in crate::ShaderIr::Emit) fn lds_barrier_phases_safe(
    p: &Program,
    st: &Structured,
    threads: [u32; 3],
) -> bool
{
    let n = p.blocks.len();
    if n == 0 || threads.contains(&0)
    {
        return false;
    }

    let order = crate::ShaderIr::IrCore::reverse_postorder(&p.blocks);
    let mut phaseStarts: Vec<(usize, usize)> = Vec::new();
    for &b in &order
    {
        for (i, inst) in p.blocks[b].insts.iter().enumerate()
        {
            if inst.name() == "s_barrier"
            {
                phaseStarts.push((b, i + 1));
            }
        }
    }
    if phaseStarts.is_empty()
    {
        return false;
    }
    phaseStarts.push((0, 0));

    let plainValu = |v: &crate::ShaderIr::Gfx10::Valu| {
        v.abs == 0
            && v.neg == 0
            && v.opsel == 0
            && !v.clamp
            && v.omod == 0
            && v.sdwa.is_none()
            && v.dpp.is_none()
    };
    let immOf = |op: &Operand| -> Option<u32> {
        match *op
        {
            Operand::Const(c) => crate::ShaderIr::Resource::inline(c),
            Operand::Literal(x) => Some(x),
            _ => None,
        }
    };

    let mut constVals: FxMap<Value, u32> = FxMap::default();
    let mut guardedConsts: FxMap<Value, (usize, Bool, u32)> = FxMap::default();
    let mut maxSmall: FxMap<Value, u32> = FxMap::default();
    let mut minBase: FxMap<Value, u32> = FxMap::default();
    let mut guardedMinBase: FxMap<Value, (usize, Bool, u32)> = FxMap::default();

    let mut requiredTidMask: u8 = 0;
    for (c, &dim) in threads.iter().enumerate()
    {
        if dim > 1
        {
            requiredTidMask |= 1 << c;
        }
    }

    let mut zeroIff: FxMap<Value, u8> = FxMap::default();
    for &(reg, val) in &p.inputs
    {
        if let Reg::V(c @ 0..=2) = reg
        {
            let dim = threads[usize::from(c)];
            if dim > 1
            {
                zeroIff.insert(val, 1 << c);
                maxSmall.insert(val, (dim - 1).min(1023));
            }
        }
    }

    let opConstAt = |inst: &Inst,
                     op: &Operand,
                     b: usize,
                     guard: Option<Bool>,
                     constVals: &FxMap<Value, u32>,
                     guardedConsts: &FxMap<Value, (usize, Bool, u32)>|
     -> Option<u32> {
        if let Some(k) = immOf(op)
        {
            return Some(k);
        }
        let rv = match *op
        {
            Operand::Scalar { code, .. } if code != NULL => inst.read(Reg::S(code))?,
            Operand::Vector { reg, dwords: 1 } => inst.read(Reg::V(reg))?,
            _ => return None,
        };
        if let Some(&k) = constVals.get(&rv)
        {
            return Some(k);
        }
        if let Some(g) = guard
            && let Some(&(gb, gg, k)) = guardedConsts.get(&rv)
            && gb == b
            && gg == g
        {
            return Some(k);
        }
        None
    };

    let opReadVal = |inst: &Inst, op: &Operand| -> Option<Value> {
        match *op
        {
            Operand::Scalar { code, .. } if code != NULL => inst.read(Reg::S(code)),
            Operand::Vector { reg, dwords: 1 } => inst.read(Reg::V(reg)),
            _ => None,
        }
    };

    for _ in 0..4
    {
        let before = (
            constVals.len(),
            guardedConsts.len(),
            maxSmall.len(),
            minBase.len(),
            guardedMinBase.len(),
            zeroIff.len(),
        );
        for &b in &order
        {
            let blk = &p.blocks[b];
            for phi in &blk.phis
            {
                let mut same: Option<u32> = None;
                let mut ok = false;
                for &a in &phi.args
                {
                    if a == phi.value
                    {
                        continue;
                    }
                    if let Some(&k) = constVals.get(&a)
                    {
                        match same
                        {
                            None =>
                            {
                                same = Some(k);
                                ok = true;
                            }
                            Some(prev) if prev == k => {}
                            Some(_) =>
                            {
                                ok = false;
                                break;
                            }
                        }
                    }
                    else
                    {
                        ok = false;
                        break;
                    }
                }
                if ok && let Some(k) = same
                {
                    constVals.insert(phi.value, k);
                    if k < 0x10000
                    {
                        maxSmall.insert(phi.value, k);
                    }
                }
            }

            let blkGuards = st.guards.get(b);
            for (i, inst) in blk.insts.iter().enumerate()
            {
                let guard = blkGuards.and_then(|g| g.get(i)).copied().flatten();
                let name = inst.name();
                match (name, &inst.fields)
                {
                    (
                        "s_mov_b32",
                        Fields::Sop {
                            dst: Some(Operand::Scalar { code: dc, .. }),
                            src,
                            ..
                        },
                    ) if *dc != NULL =>
                    {
                        if let Some(op) = src.first()
                            && let Some(w) = inst.write(Reg::S(*dc))
                            && let Some(k) =
                                opConstAt(inst, op, b, None, &constVals, &guardedConsts)
                        {
                            constVals.insert(w, k);
                            if k < 0x10000
                            {
                                maxSmall.insert(w, k);
                            }
                        }
                    }
                    (
                        "s_movk_i32",
                        Fields::Sop {
                            dst: Some(Operand::Scalar { code: dc, .. }),
                            imm: Some(im),
                            ..
                        },
                    ) if *dc != NULL =>
                    {
                        if let Some(w) = inst.write(Reg::S(*dc))
                        {
                            let k = i32::from(*im as i16) as u32;
                            constVals.insert(w, k);
                            if k < 0x10000
                            {
                                maxSmall.insert(w, k);
                            }
                        }
                    }
                    (
                        "s_add_u32" | "s_add_i32" | "s_sub_u32" | "s_sub_i32" | "s_or_b32"
                        | "s_lshl_b32",
                        Fields::Sop {
                            dst: Some(Operand::Scalar { code: dc, .. }),
                            src,
                            ..
                        },
                    ) if *dc != NULL && src.len() >= 2 =>
                    {
                        if let Some(w) = inst.write(Reg::S(*dc))
                            && let Some(a) =
                                opConstAt(inst, &src[0], b, None, &constVals, &guardedConsts)
                            && let Some(c) =
                                opConstAt(inst, &src[1], b, None, &constVals, &guardedConsts)
                        {
                            let k = match name
                            {
                                "s_add_u32" | "s_add_i32" => a.wrapping_add(c),
                                "s_sub_u32" | "s_sub_i32" => a.wrapping_sub(c),
                                "s_or_b32" => a | c,
                                "s_lshl_b32" => a.wrapping_shl(c & 31),
                                _ => unreachable!(),
                            };
                            constVals.insert(w, k);
                            if k < 0x10000
                            {
                                maxSmall.insert(w, k);
                            }
                        }
                    }
                    ("v_mov_b32", Fields::Valu(v)) if plainValu(v) =>
                    {
                        if let (Some(Operand::Vector { reg: dr, dwords: 1 }), Some(op)) =
                            (v.dst, v.src.first())
                            && let Some(w) = inst.write(Reg::V(dr))
                        {
                            if let Some(k) =
                                opConstAt(inst, op, b, guard, &constVals, &guardedConsts)
                            {
                                let sameOld = inst
                                    .read(Reg::V(dr))
                                    .and_then(|o| constVals.get(&o).copied())
                                    == Some(k);
                                if guard.is_none() || sameOld
                                {
                                    constVals.insert(w, k);
                                    if k < 0x10000
                                    {
                                        maxSmall.insert(w, k);
                                    }
                                }
                                else if let Some(g) = guard
                                {
                                    guardedConsts.insert(w, (b, g, k));
                                }
                            }
                            else if guard.is_none()
                                && let Some(rv) = opReadVal(inst, op)
                            {
                                if let Some(&m) = maxSmall.get(&rv)
                                {
                                    maxSmall.insert(w, m);
                                }
                                if let Some(&mb) = minBase.get(&rv)
                                {
                                    minBase.insert(w, mb);
                                }
                                if let Some(&zm) = zeroIff.get(&rv)
                                {
                                    zeroIff.insert(w, zm);
                                }
                            }
                        }
                    }
                    ("v_or_b32", Fields::Valu(v)) if plainValu(v) && v.src.len() >= 2 =>
                    {
                        if let Some(Operand::Vector { reg: dr, dwords: 1 }) = v.dst
                            && let Some(w) = inst.write(Reg::V(dr))
                        {
                            if let (Some(a), Some(c)) = (
                                opConstAt(inst, &v.src[0], b, guard, &constVals, &guardedConsts),
                                opConstAt(inst, &v.src[1], b, guard, &constVals, &guardedConsts),
                            )
                            {
                                let k = a | c;
                                if guard.is_none()
                                {
                                    constVals.insert(w, k);
                                    if k < 0x10000
                                    {
                                        maxSmall.insert(w, k);
                                    }
                                }
                                else if let Some(g) = guard
                                {
                                    guardedConsts.insert(w, (b, g, k));
                                }
                            }
                            else if guard.is_none()
                                && let (Some(ra), Some(rb)) =
                                    (opReadVal(inst, &v.src[0]), opReadVal(inst, &v.src[1]))
                            {
                                if let (Some(&za), Some(&zb)) =
                                    (zeroIff.get(&ra), zeroIff.get(&rb))
                                {
                                    zeroIff.insert(w, za | zb);
                                }
                                if let (Some(&ma), Some(&mb)) =
                                    (maxSmall.get(&ra), maxSmall.get(&rb))
                                {
                                    let m = ma | mb;
                                    if m < 0x10000
                                    {
                                        maxSmall.insert(w, m);
                                    }
                                }
                            }
                        }
                    }
                    ("v_or3_b32", Fields::Valu(v))
                        if plainValu(v) && v.src.len() >= 3 && guard.is_none() =>
                    {
                        if let Some(Operand::Vector { reg: dr, dwords: 1 }) = v.dst
                            && let Some(w) = inst.write(Reg::V(dr))
                            && let (Some(r0), Some(r1), Some(r2)) = (
                                opReadVal(inst, &v.src[0]),
                                opReadVal(inst, &v.src[1]),
                                opReadVal(inst, &v.src[2]),
                            )
                            && let (Some(&z0), Some(&z1), Some(&z2)) =
                                (zeroIff.get(&r0), zeroIff.get(&r1), zeroIff.get(&r2))
                        {
                            zeroIff.insert(w, z0 | z1 | z2);
                        }
                    }
                    ("v_lshl_or_b32", Fields::Valu(v))
                        if plainValu(v) && v.src.len() >= 3 && guard.is_none() =>
                    {
                        if let Some(Operand::Vector { reg: dr, dwords: 1 }) = v.dst
                            && let Some(w) = inst.write(Reg::V(dr))
                            && let Some(r0) = opReadVal(inst, &v.src[0])
                            && let Some(sh) =
                                opConstAt(inst, &v.src[1], b, None, &constVals, &guardedConsts)
                            && let Some(r2) = opReadVal(inst, &v.src[2])
                            && sh <= 10
                            && let (Some(&z0), Some(&z2)) = (zeroIff.get(&r0), zeroIff.get(&r2))
                        {
                            zeroIff.insert(w, z0 | z2);
                        }
                    }
                    ("v_and_b32", Fields::Valu(v))
                        if plainValu(v) && v.src.len() >= 2 && guard.is_none() =>
                    {
                        if let Some(Operand::Vector { reg: dr, dwords: 1 }) = v.dst
                            && let Some(w) = inst.write(Reg::V(dr))
                        {
                            let a = opConstAt(inst, &v.src[0], b, None, &constVals, &guardedConsts);
                            let c = opConstAt(inst, &v.src[1], b, None, &constVals, &guardedConsts);
                            if let (Some(a), Some(c)) = (a, c)
                            {
                                let k = a & c;
                                constVals.insert(w, k);
                                if k < 0x10000
                                {
                                    maxSmall.insert(w, k);
                                }
                            }
                            else if let Some(m) = a.or(c)
                                && m < 0x10000
                            {
                                maxSmall.insert(w, m);
                            }
                        }
                    }
                    ("v_bfe_u32", Fields::Valu(v))
                        if plainValu(v) && v.src.len() >= 3 && guard.is_none() =>
                    {
                        if let Some(Operand::Vector { reg: dr, dwords: 1 }) = v.dst
                            && let Some(w) = inst.write(Reg::V(dr))
                            && let Some(width) =
                                opConstAt(inst, &v.src[2], b, None, &constVals, &guardedConsts)
                            && width <= 15
                        {
                            let bound = if width == 0 { 0 } else { (1u32 << width) - 1 };
                            maxSmall.insert(w, bound);
                        }
                    }
                    ("v_lshlrev_b32", Fields::Valu(v)) if plainValu(v) && v.src.len() >= 2 =>
                    {
                        if let Some(Operand::Vector { reg: dr, dwords: 1 }) = v.dst
                            && let Some(w) = inst.write(Reg::V(dr))
                            && let Some(sh) =
                                opConstAt(inst, &v.src[0], b, guard, &constVals, &guardedConsts)
                        {
                            if let Some(val) =
                                opConstAt(inst, &v.src[1], b, guard, &constVals, &guardedConsts)
                            {
                                let k = val.wrapping_shl(sh & 31);
                                if guard.is_none()
                                {
                                    constVals.insert(w, k);
                                    if k < 0x10000
                                    {
                                        maxSmall.insert(w, k);
                                    }
                                }
                                else if let Some(g) = guard
                                {
                                    guardedConsts.insert(w, (b, g, k));
                                }
                            }
                            else if guard.is_none()
                                && sh <= 4
                                && let Some(rv) = opReadVal(inst, &v.src[1])
                                && let Some(&m) = maxSmall.get(&rv)
                                && let Some(scaled) = m.checked_shl(sh)
                                && scaled < 0x10000
                            {
                                maxSmall.insert(w, scaled);
                            }
                        }
                    }
                    ("v_mul_lo_u32" | "v_mul_u32_u24", Fields::Valu(v))
                        if plainValu(v) && v.src.len() >= 2 && guard.is_none() =>
                    {
                        if let Some(Operand::Vector { reg: dr, dwords: 1 }) = v.dst
                            && let Some(w) = inst.write(Reg::V(dr))
                        {
                            let a = opConstAt(inst, &v.src[0], b, None, &constVals, &guardedConsts);
                            let c = opConstAt(inst, &v.src[1], b, None, &constVals, &guardedConsts);
                            match (a, c)
                            {
                                (Some(a), Some(c)) =>
                                {
                                    let k = a.wrapping_mul(c);
                                    constVals.insert(w, k);
                                    if k < 0x10000
                                    {
                                        maxSmall.insert(w, k);
                                    }
                                }
                                (Some(k), None) | (None, Some(k)) =>
                                {
                                    let other = if a.is_some() { &v.src[1] } else { &v.src[0] };
                                    if let Some(rv) = opReadVal(inst, other)
                                        && let Some(&m) = maxSmall.get(&rv)
                                        && let Some(prod) = m.checked_mul(k)
                                        && prod < 0x10000
                                    {
                                        maxSmall.insert(w, prod);
                                    }
                                }
                                (None, None) => {}
                            }
                        }
                    }
                    ("v_add_nc_u32" | "v_add_co_u32", Fields::Valu(v))
                        if plainValu(v) && v.src.len() >= 2 =>
                    {
                        if let Some(Operand::Vector { reg: dr, dwords: 1 }) = v.dst
                            && let Some(w) = inst.write(Reg::V(dr))
                        {
                            let a =
                                opConstAt(inst, &v.src[0], b, guard, &constVals, &guardedConsts);
                            let c =
                                opConstAt(inst, &v.src[1], b, guard, &constVals, &guardedConsts);
                            match (a, c)
                            {
                                (Some(a), Some(c)) =>
                                {
                                    let k = a.wrapping_add(c);
                                    if guard.is_none()
                                    {
                                        constVals.insert(w, k);
                                        if k < 0x10000
                                        {
                                            maxSmall.insert(w, k);
                                        }
                                    }
                                    else if let Some(g) = guard
                                    {
                                        guardedConsts.insert(w, (b, g, k));
                                    }
                                }
                                (Some(k), None) | (None, Some(k)) if k < 0x10000 =>
                                {
                                    let other = if a.is_some() { &v.src[1] } else { &v.src[0] };
                                    if let Some(rv) = opReadVal(inst, other)
                                        && let Some(&m) = maxSmall.get(&rv)
                                    {
                                        let prev = minBase.get(&rv).copied().unwrap_or(0);
                                        let base = k.saturating_add(prev);
                                        if guard.is_none()
                                        {
                                            minBase.insert(w, base);
                                            if let Some(sum) = m.checked_add(k)
                                                && sum < 0x10000
                                            {
                                                maxSmall.insert(w, sum);
                                            }
                                        }
                                        else if let Some(g) = guard
                                        {
                                            guardedMinBase.insert(w, (b, g, base));
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    ("v_lshl_add_u32", Fields::Valu(v)) if plainValu(v) && v.src.len() >= 3 =>
                    {
                        if let Some(Operand::Vector { reg: dr, dwords: 1 }) = v.dst
                            && let Some(w) = inst.write(Reg::V(dr))
                            && let Some(sh) =
                                opConstAt(inst, &v.src[1], b, guard, &constVals, &guardedConsts)
                            && let Some(k) =
                                opConstAt(inst, &v.src[2], b, guard, &constVals, &guardedConsts)
                        {
                            if let Some(a) =
                                opConstAt(inst, &v.src[0], b, guard, &constVals, &guardedConsts)
                            {
                                let res = a.wrapping_shl(sh & 31).wrapping_add(k);
                                if guard.is_none()
                                {
                                    constVals.insert(w, res);
                                    if res < 0x10000
                                    {
                                        maxSmall.insert(w, res);
                                    }
                                }
                                else if let Some(g) = guard
                                {
                                    guardedConsts.insert(w, (b, g, res));
                                }
                            }
                            else if k < 0x10000
                                && sh <= 4
                                && let Some(rv) = opReadVal(inst, &v.src[0])
                                && let Some(&m) = maxSmall.get(&rv)
                                && let Some(scaled) = m.checked_shl(sh)
                                && scaled < 0x10000
                            {
                                if guard.is_none()
                                {
                                    minBase.insert(w, k);
                                    if let Some(sum) = scaled.checked_add(k)
                                        && sum < 0x10000
                                    {
                                        maxSmall.insert(w, sum);
                                    }
                                }
                                else if let Some(g) = guard
                                {
                                    guardedMinBase.insert(w, (b, g, k));
                                }
                            }
                        }
                    }
                    ("v_mad_u32_u24", Fields::Valu(v)) if plainValu(v) && v.src.len() >= 3 =>
                    {
                        if let Some(Operand::Vector { reg: dr, dwords: 1 }) = v.dst
                            && let Some(w) = inst.write(Reg::V(dr))
                            && let Some(k) =
                                opConstAt(inst, &v.src[2], b, guard, &constVals, &guardedConsts)
                        {
                            let a =
                                opConstAt(inst, &v.src[0], b, guard, &constVals, &guardedConsts);
                            let c =
                                opConstAt(inst, &v.src[1], b, guard, &constVals, &guardedConsts);
                            match (a, c)
                            {
                                (Some(a), Some(c)) =>
                                {
                                    let res =
                                        (a & 0xFF_FFFF).wrapping_mul(c & 0xFF_FFFF).wrapping_add(k);
                                    if guard.is_none()
                                    {
                                        constVals.insert(w, res);
                                        if res < 0x10000
                                        {
                                            maxSmall.insert(w, res);
                                        }
                                    }
                                    else if let Some(g) = guard
                                    {
                                        guardedConsts.insert(w, (b, g, res));
                                    }
                                }
                                (Some(scale), None) | (None, Some(scale)) if k < 0x10000 =>
                                {
                                    let other = if a.is_some() { &v.src[1] } else { &v.src[0] };
                                    if let Some(rv) = opReadVal(inst, other)
                                        && let Some(&m) = maxSmall.get(&rv)
                                        && let Some(prod) = m.checked_mul(scale & 0xFF_FFFF)
                                        && prod < 0x10000
                                    {
                                        if guard.is_none()
                                        {
                                            minBase.insert(w, k);
                                            if let Some(sum) = prod.checked_add(k)
                                                && sum < 0x10000
                                            {
                                                maxSmall.insert(w, sum);
                                            }
                                        }
                                        else if let Some(g) = guard
                                        {
                                            guardedMinBase.insert(w, (b, g, k));
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        if (
            constVals.len(),
            guardedConsts.len(),
            maxSmall.len(),
            minBase.len(),
            guardedMinBase.len(),
            zeroIff.len(),
        ) == before
        {
            break;
        }
    }

    fn holds_only_when(
        st: &Structured,
        b: Bool,
        a: Atom,
        want: bool,
        memo: &mut FxMap<(Bool, Atom, bool), bool>,
    ) -> bool
    {
        if b == Bool::FALSE
        {
            return true;
        }
        if let Some(&r) = memo.get(&(b, a, want))
        {
            return r;
        }
        let r = match st.bools.node(b)
        {
            None => false,
            Some((x, lo, hi)) if x == a => (if want { lo } else { hi }) == Bool::FALSE,
            Some((_, lo, hi)) =>
            {
                holds_only_when(st, lo, a, want, memo) && holds_only_when(st, hi, a, want, memo)
            }
        };
        memo.insert((b, a, want), r);
        r
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum DsKind
    {
        Read,
        Write,
        Atomic,
    }
    #[derive(Clone, Copy)]
    enum DsAddr
    {
        Const { off: u32, end: u32 },
        Dynamic { minOff: u32 },
    }
    struct DsOp
    {
        kind: DsKind,
        addr: DsAddr,
        block: usize,
        inst: usize,
    }

    let dsWidthBytes = |name: &str| -> u32 {
        let base = name.trim_end_matches("_hi").trim_end_matches("_d16");
        match base.rsplit('_').next()
        {
            Some("b8" | "u8" | "i8") => 1,
            Some("b16" | "u16" | "i16") => 2,
            Some("b64" | "u64" | "i64" | "f64") => 8,
            Some("b96") => 12,
            Some("b128") => 16,
            _ => 4,
        }
    };

    let scanBlock = |cb: usize, from: usize, ops: &mut Vec<DsOp>| -> Result<bool, ()> {
        let blkGuards = st.guards.get(cb);
        for (i, inst) in p.blocks[cb].insts.iter().enumerate().skip(from)
        {
            let name = inst.name();
            if name == "s_barrier"
            {
                return Ok(true);
            }
            match &inst.fields
            {
                Fields::Buffer { lds: true, .. } | Fields::Flat { lds: true, .. } =>
                {
                    return Err(());
                }
                Fields::Ds {
                    addr,
                    offset0,
                    offset1,
                    gds,
                    ..
                } =>
                {
                    if name.starts_with("ds_swizzle")
                        || name.contains("permute")
                        || name == "ds_nop"
                    {
                        continue;
                    }
                    if *gds
                        || name.starts_with("ds_gws")
                        || matches!(name, "ds_append" | "ds_consume" | "ds_ordered_count")
                    {
                        return Err(());
                    }
                    let kind = if name.starts_with("ds_read")
                    {
                        DsKind::Read
                    }
                    else if name.starts_with("ds_write")
                    {
                        DsKind::Write
                    }
                    else
                    {
                        DsKind::Atomic
                    };
                    let guard = blkGuards.and_then(|g| g.get(i)).copied().flatten();
                    let baseConst = addr.as_ref().and_then(|a| {
                        opConstAt(inst, a, cb, guard, &constVals, &guardedConsts)
                    });
                    let baseMin = if baseConst.is_some()
                    {
                        0
                    }
                    else
                    {
                        addr.as_ref()
                            .and_then(|a| opReadVal(inst, a))
                            .and_then(|rv| {
                                minBase.get(&rv).copied().or_else(|| {
                                    guard.and_then(|g| {
                                        guardedMinBase
                                            .get(&rv)
                                            .filter(|&&(gb, gg, _)| gb == cb && gg == g)
                                            .map(|&(_, _, mb)| mb)
                                    })
                                })
                            })
                            .unwrap_or(0)
                    };
                    let w = dsWidthBytes(name);
                    let isPair = name.starts_with("ds_read2")
                        || name.starts_with("ds_write2")
                        || name.starts_with("ds_wrxchg2");
                    let elemOffsets: [Option<u32>; 2] = if isPair
                    {
                        let scale = w * if name.contains("st64") { 64 } else { 1 };
                        [
                            Some(u32::from(*offset0) * scale),
                            Some(u32::from(*offset1) * scale),
                        ]
                    }
                    else
                    {
                        [Some(u32::from(*offset0) | (u32::from(*offset1) << 8)), None]
                    };
                    for immOff in elemOffsets.into_iter().flatten()
                    {
                        let dsAddr = match baseConst
                        {
                            Some(c) =>
                            {
                                let Some(rawOff) = c.checked_add(immOff) else
                                {
                                    return Err(());
                                };
                                let alignedOff = rawOff & !3;
                                let alignedEnd = rawOff.saturating_add(w).saturating_add(3) & !3;
                                DsAddr::Const {
                                    off: alignedOff,
                                    end: alignedEnd,
                                }
                            }
                            None => DsAddr::Dynamic {
                                minOff: baseMin.saturating_add(immOff) & !3,
                            },
                        };
                        ops.push(DsOp {
                            kind,
                            addr: dsAddr,
                            block: cb,
                            inst: i,
                        });
                    }
                }
                _ => {}
            }
        }
        Ok(false)
    };

    /*Lazily populated only if a phase has mixed LDS access kinds*/
    let mut tidZeroAtoms: Option<Vec<(Atom, bool, u8)>> = None;
    let mut memo: FxMap<(Bool, Atom, bool), bool> = FxMap::default();
    let mut visited = vec![false; n];
    let mut stack = Vec::with_capacity(n.min(64));
    let mut ops: Vec<DsOp> = Vec::with_capacity(32);

    for &(startB, startI) in &phaseStarts
    {
        visited.fill(false);
        stack.clear();
        ops.clear();

        if startI == 0
        {
            visited[startB] = true;
        }
        let Ok(hitBarrier) = scanBlock(startB, startI, &mut ops) else
        {
            return false;
        };
        if !hitBarrier
        {
            for succ in p.blocks[startB].exit.successors()
            {
                if succ < n && !visited[succ]
                {
                    visited[succ] = true;
                    stack.push(succ);
                }
            }
        }
        while let Some(cb) = stack.pop()
        {
            let Ok(hitBarrier) = scanBlock(cb, 0, &mut ops) else
            {
                return false;
            };
            if !hitBarrier
            {
                for succ in p.blocks[cb].exit.successors()
                {
                    if succ < n && !visited[succ]
                    {
                        visited[succ] = true;
                        stack.push(succ);
                    }
                }
            }
        }

        let mut hasRead = false;
        let mut hasWrite = false;
        let mut hasAtomic = false;
        for o in &ops
        {
            match o.kind
            {
                DsKind::Read => hasRead = true,
                DsKind::Write => hasWrite = true,
                DsKind::Atomic => hasAtomic = true,
            }
        }
        if usize::from(hasRead) + usize::from(hasWrite) + usize::from(hasAtomic) <= 1
        {
            continue;
        }

        if requiredTidMask != 0
        {
            let atoms = tidZeroAtoms.get_or_insert_with(|| {
                let mut found = Vec::new();
                for &b in &order
                {
                    let blkGuards = st.guards.get(b);
                    for (i, inst) in p.blocks[b].insts.iter().enumerate()
                    {
                        let Fields::Valu(v) = &inst.fields else
                        {
                            continue;
                        };
                        if !plainValu(v) || v.src.len() < 2
                        {
                            continue;
                        }
                        let name = inst.name();
                        let Some(rest) = name
                            .strip_prefix("v_cmpx_")
                            .or_else(|| name.strip_prefix("v_cmp_"))
                        else
                        {
                            continue;
                        };
                        let (test, unsigned) = if let Some(t) = rest.strip_suffix("_u32")
                        {
                            (t, true)
                        }
                        else if let Some(t) = rest.strip_suffix("_i32")
                        {
                            (t, false)
                        }
                        else
                        {
                            continue;
                        };
                        let guard = blkGuards.and_then(|g| g.get(i)).copied().flatten();
                        let z0 = opReadVal(inst, &v.src[0])
                            .and_then(|rv| zeroIff.get(&rv).copied());
                        let z1 = opReadVal(inst, &v.src[1])
                            .and_then(|rv| zeroIff.get(&rv).copied());
                        let k0 = opConstAt(inst, &v.src[0], b, guard, &constVals, &guardedConsts);
                        let k1 = opConstAt(inst, &v.src[1], b, guard, &constVals, &guardedConsts);
                        let (mask, test, k) = match (z0, k1, k0, z1)
                        {
                            (Some(m), Some(k), _, _) => (m, test, k),
                            (_, _, Some(k), Some(m)) =>
                            {
                                let flipped = match test
                                {
                                    "eq" => "eq",
                                    "ne" => "ne",
                                    "lt" => "gt",
                                    "le" => "ge",
                                    "gt" => "lt",
                                    "ge" => "le",
                                    _ => continue,
                                };
                                (m, flipped, k)
                            }
                            _ => continue,
                        };
                        let want = match (test, unsigned, k)
                        {
                            ("eq", _, 0) => true,
                            ("ne", _, 0) => false,
                            ("le", true, 0) | ("lt", true, 1) => true,
                            ("gt", true, 0) | ("ge", true, 1) => false,
                            _ => continue,
                        };
                        let atomVal = if name.starts_with("v_cmpx")
                        {
                            inst.write(Reg::S(EXEC))
                        }
                        else if let Some(Operand::Scalar { code, .. }) = v.dst
                            && code != NULL
                        {
                            inst.write(Reg::S(code))
                        }
                        else
                        {
                            None
                        };
                        if let Some(av) = atomVal
                        {
                            found.push((Atom::Lane(av), want, mask));
                        }
                    }
                }
                found
            });

            if !atoms.is_empty()
                && ops.iter().all(|o| {
                    let reach = st.reach.get(o.block).copied().unwrap_or(Bool::TRUE);
                    let guard = st
                        .guards
                        .get(o.block)
                        .and_then(|g| g.get(o.inst))
                        .copied()
                        .flatten();
                    let mut proven: u8 = 0;
                    for &(atom, want, mask) in atoms.iter()
                    {
                        if (proven & mask) == mask
                        {
                            continue;
                        }
                        if holds_only_when(st, reach, atom, want, &mut memo)
                            || guard.is_some_and(|g| holds_only_when(st, g, atom, want, &mut memo))
                        {
                            proven |= mask;
                            if (proven & requiredTidMask) == requiredTidMask
                            {
                                return true;
                            }
                        }
                    }
                    false
                })
            {
                continue;
            }
        }

        if !hasWrite
        {
            let disjoint = ops
                .iter()
                .filter(|o| o.kind == DsKind::Atomic)
                .all(|a| match a.addr
                {
                    DsAddr::Const { off: aOff, end: aEnd } => ops
                        .iter()
                        .filter(|o| o.kind == DsKind::Read)
                        .all(|r| match r.addr
                        {
                            DsAddr::Const { off: rOff, end: rEnd } => rEnd <= aOff || aEnd <= rOff,
                            DsAddr::Dynamic { minOff } => minOff >= aEnd,
                        }),
                    DsAddr::Dynamic { .. } => false,
                });
            if disjoint
            {
                continue;
            }
        }
        return false;
    }

    true
}
