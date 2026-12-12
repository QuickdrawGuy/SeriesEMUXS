use super::*;

#[cfg_attr(not(test), allow(dead_code))]
pub(in crate::ShaderIr::Emit) fn lds_barrier_phases_safe(p: &Program, st: &Structured, threads: [u32; 3]) -> bool {
    let n = p.blocks.len();
    if n == 0 || threads.contains(&0) {
        return false;
    }
    let order = crate::ShaderIr::IrCore::reverse_postorder(&p.blocks);
    let mut reachable = vec![false; n];
    for &b in &order {
        reachable[b] = true;
    }

    let mut phase_starts: Vec<(usize, usize)> = Vec::new();
    let mut has_barrier = false;
    for &b in &order {
        for (i, inst) in p.blocks[b].insts.iter().enumerate() {
            if inst.name() == "s_barrier" {
                has_barrier = true;
                phase_starts.push((b, i + 1));
            }
        }
    }
    if !has_barrier {
        return false;
    }
    phase_starts.push((0, 0));

    let plain_valu = |v: &crate::ShaderIr::Gfx10::Valu| {
        v.abs == 0
            && v.neg == 0
            && v.opsel == 0
            && !v.clamp
            && v.omod == 0
            && v.sdwa.is_none()
            && v.dpp.is_none()
    };
    let imm_of = |op: &Operand| -> Option<u32> {
        match *op {
            Operand::Const(c) => crate::ShaderIr::Resource::inline(c),
            Operand::Literal(x) => Some(x),
            _ => None,
        }
    };

    let mut const_vals: FxMap<Value, u32> = FxMap::default();
    let mut guarded_consts: FxMap<Value, (usize, Bool, u32)> = FxMap::default();
    let mut max_small: FxMap<Value, u32> = FxMap::default();
    let mut min_base: FxMap<Value, u32> = FxMap::default();
    let mut guarded_min_base: FxMap<Value, (usize, Bool, u32)> = FxMap::default();

    let mut required_tid_mask: u8 = 0;
    for (c, &dim) in threads.iter().enumerate() {
        if dim > 1 {
            required_tid_mask |= 1 << c;
        }
    }
    let mut zero_iff: FxMap<Value, u8> = FxMap::default();
    for &(reg, val) in &p.inputs {
        if let Reg::V(c @ 0..=2) = reg {
            let dim = threads[usize::from(c)];
            if dim > 1 {
                zero_iff.insert(val, 1 << c);
                max_small.insert(val, (dim - 1).min(1023));
            }
        }
    }

    let op_const_at = |inst: &Inst,
                       op: &Operand,
                       b: usize,
                       guard: Option<Bool>,
                       const_vals: &FxMap<Value, u32>,
                       guarded_consts: &FxMap<Value, (usize, Bool, u32)>|
     -> Option<u32> {
        if let Some(k) = imm_of(op) {
            return Some(k);
        }
        let rv = match *op {
            Operand::Scalar { code, .. } if code != NULL => inst.read(Reg::S(code))?,
            Operand::Vector { reg, dwords: 1 } => inst.read(Reg::V(reg))?,
            _ => return None,
        };
        if let Some(&k) = const_vals.get(&rv) {
            return Some(k);
        }
        if let Some(g) = guard
            && let Some(&(gb, gg, k)) = guarded_consts.get(&rv)
            && gb == b
            && gg == g
        {
            return Some(k);
        }
        None
    };

    let op_read_val = |inst: &Inst, op: &Operand| -> Option<Value> {
        match *op {
            Operand::Scalar { code, .. } if code != NULL => inst.read(Reg::S(code)),
            Operand::Vector { reg, dwords: 1 } => inst.read(Reg::V(reg)),
            _ => None,
        }
    };

    for _ in 0..4 {
        let before = (
            const_vals.len(),
            guarded_consts.len(),
            max_small.len(),
            min_base.len(),
            guarded_min_base.len(),
            zero_iff.len(),
        );
        for &b in &order {
            let blk = &p.blocks[b];
            for phi in &blk.phis {
                let mut same: Option<u32> = None;
                let mut ok = false;
                for &a in &phi.args {
                    if a == phi.value {
                        continue;
                    }
                    if let Some(&k) = const_vals.get(&a) {
                        match same {
                            None => {
                                same = Some(k);
                                ok = true;
                            }
                            Some(prev) if prev == k => {}
                            Some(_) => {
                                ok = false;
                                break;
                            }
                        }
                    } else {
                        ok = false;
                        break;
                    }
                }
                if ok && let Some(k) = same {
                    const_vals.insert(phi.value, k);
                    if k < 0x10000 {
                        max_small.insert(phi.value, k);
                    }
                }
            }
            for (i, inst) in blk.insts.iter().enumerate() {
                let guard = st.guards.get(b).and_then(|g| g.get(i)).copied().flatten();
                let name = inst.name();
                match (name, &inst.fields) {
                    (
                        "s_mov_b32",
                        Fields::Sop {
                            dst: Some(Operand::Scalar { code: dc, .. }),
                            src,
                            ..
                        },
                    ) if *dc != NULL => {
                        if let Some(op) = src.first()
                            && let Some(w) = inst.write(Reg::S(*dc))
                            && let Some(k) =
                                op_const_at(inst, op, b, None, &const_vals, &guarded_consts)
                        {
                            const_vals.insert(w, k);
                            if k < 0x10000 {
                                max_small.insert(w, k);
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
                    ) if *dc != NULL => {
                        if let Some(w) = inst.write(Reg::S(*dc)) {
                            let k = i32::from(*im as i16) as u32;
                            const_vals.insert(w, k);
                            if k < 0x10000 {
                                max_small.insert(w, k);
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
                    ) if *dc != NULL && src.len() >= 2 => {
                        if let Some(w) = inst.write(Reg::S(*dc))
                            && let Some(a) =
                                op_const_at(inst, &src[0], b, None, &const_vals, &guarded_consts)
                            && let Some(c) =
                                op_const_at(inst, &src[1], b, None, &const_vals, &guarded_consts)
                        {
                            let k = match name {
                                "s_add_u32" | "s_add_i32" => a.wrapping_add(c),
                                "s_sub_u32" | "s_sub_i32" => a.wrapping_sub(c),
                                "s_or_b32" => a | c,
                                "s_lshl_b32" => a.wrapping_shl(c & 31),
                                _ => unreachable!(),
                            };
                            const_vals.insert(w, k);
                            if k < 0x10000 {
                                max_small.insert(w, k);
                            }
                        }
                    }
                    ("v_mov_b32", Fields::Valu(v)) if plain_valu(v) => {
                        if let (Some(Operand::Vector { reg: dr, dwords: 1 }), Some(op)) =
                            (v.dst, v.src.first())
                            && let Some(w) = inst.write(Reg::V(dr))
                        {
                            if let Some(k) =
                                op_const_at(inst, op, b, guard, &const_vals, &guarded_consts)
                            {
                                let same_old = inst
                                    .read(Reg::V(dr))
                                    .and_then(|o| const_vals.get(&o).copied())
                                    == Some(k);
                                if guard.is_none() || same_old {
                                    const_vals.insert(w, k);
                                    if k < 0x10000 {
                                        max_small.insert(w, k);
                                    }
                                } else if let Some(g) = guard {
                                    guarded_consts.insert(w, (b, g, k));
                                }
                            } else if guard.is_none()
                                && let Some(rv) = op_read_val(inst, op)
                            {
                                if let Some(&m) = max_small.get(&rv) {
                                    max_small.insert(w, m);
                                }
                                if let Some(&mb) = min_base.get(&rv) {
                                    min_base.insert(w, mb);
                                }
                                if let Some(&zm) = zero_iff.get(&rv) {
                                    zero_iff.insert(w, zm);
                                }
                            }
                        }
                    }
                    ("v_or_b32", Fields::Valu(v)) if plain_valu(v) && v.src.len() >= 2 => {
                        if let Some(Operand::Vector { reg: dr, dwords: 1 }) = v.dst
                            && let Some(w) = inst.write(Reg::V(dr))
                        {
                            if let (Some(a), Some(c)) = (
                                op_const_at(
                                    inst,
                                    &v.src[0],
                                    b,
                                    guard,
                                    &const_vals,
                                    &guarded_consts,
                                ),
                                op_const_at(
                                    inst,
                                    &v.src[1],
                                    b,
                                    guard,
                                    &const_vals,
                                    &guarded_consts,
                                ),
                            ) {
                                let k = a | c;
                                if guard.is_none() {
                                    const_vals.insert(w, k);
                                    if k < 0x10000 {
                                        max_small.insert(w, k);
                                    }
                                } else if let Some(g) = guard {
                                    guarded_consts.insert(w, (b, g, k));
                                }
                            } else if guard.is_none()
                                && let (Some(ra), Some(rb)) =
                                    (op_read_val(inst, &v.src[0]), op_read_val(inst, &v.src[1]))
                            {
                                if let (Some(&za), Some(&zb)) =
                                    (zero_iff.get(&ra), zero_iff.get(&rb))
                                {
                                    zero_iff.insert(w, za | zb);
                                }
                                if let (Some(&ma), Some(&mb)) =
                                    (max_small.get(&ra), max_small.get(&rb))
                                {
                                    let m = ma | mb;
                                    if m < 0x10000 {
                                        max_small.insert(w, m);
                                    }
                                }
                            }
                        }
                    }
                    ("v_or3_b32", Fields::Valu(v))
                        if plain_valu(v) && v.src.len() >= 3 && guard.is_none() =>
                    {
                        if let Some(Operand::Vector { reg: dr, dwords: 1 }) = v.dst
                            && let Some(w) = inst.write(Reg::V(dr))
                            && let (Some(r0), Some(r1), Some(r2)) = (
                                op_read_val(inst, &v.src[0]),
                                op_read_val(inst, &v.src[1]),
                                op_read_val(inst, &v.src[2]),
                            )
                            && let (Some(&z0), Some(&z1), Some(&z2)) =
                                (zero_iff.get(&r0), zero_iff.get(&r1), zero_iff.get(&r2))
                        {
                            zero_iff.insert(w, z0 | z1 | z2);
                        }
                    }
                    ("v_lshl_or_b32", Fields::Valu(v))
                        if plain_valu(v) && v.src.len() >= 3 && guard.is_none() =>
                    {
                        if let Some(Operand::Vector { reg: dr, dwords: 1 }) = v.dst
                            && let Some(w) = inst.write(Reg::V(dr))
                            && let Some(r0) = op_read_val(inst, &v.src[0])
                            && let Some(sh) =
                                op_const_at(inst, &v.src[1], b, None, &const_vals, &guarded_consts)
                            && let Some(r2) = op_read_val(inst, &v.src[2])
                            && sh <= 10
                            && let (Some(&z0), Some(&z2)) = (zero_iff.get(&r0), zero_iff.get(&r2))
                        {
                            zero_iff.insert(w, z0 | z2);
                        }
                    }
                    ("v_and_b32", Fields::Valu(v))
                        if plain_valu(v) && v.src.len() >= 2 && guard.is_none() =>
                    {
                        if let Some(Operand::Vector { reg: dr, dwords: 1 }) = v.dst
                            && let Some(w) = inst.write(Reg::V(dr))
                        {
                            let a =
                                op_const_at(inst, &v.src[0], b, None, &const_vals, &guarded_consts);
                            let c =
                                op_const_at(inst, &v.src[1], b, None, &const_vals, &guarded_consts);
                            if let (Some(a), Some(c)) = (a, c) {
                                let k = a & c;
                                const_vals.insert(w, k);
                                if k < 0x10000 {
                                    max_small.insert(w, k);
                                }
                            } else if let Some(m) = a.or(c)
                                && m < 0x10000
                            {
                                max_small.insert(w, m);
                            }
                        }
                    }
                    ("v_bfe_u32", Fields::Valu(v))
                        if plain_valu(v) && v.src.len() >= 3 && guard.is_none() =>
                    {
                        if let Some(Operand::Vector { reg: dr, dwords: 1 }) = v.dst
                            && let Some(w) = inst.write(Reg::V(dr))
                            && let Some(width) =
                                op_const_at(inst, &v.src[2], b, None, &const_vals, &guarded_consts)
                            && width <= 15
                        {
                            let bound = if width == 0 { 0 } else { (1u32 << width) - 1 };
                            max_small.insert(w, bound);
                        }
                    }
                    ("v_lshlrev_b32", Fields::Valu(v)) if plain_valu(v) && v.src.len() >= 2 => {
                        if let Some(Operand::Vector { reg: dr, dwords: 1 }) = v.dst
                            && let Some(w) = inst.write(Reg::V(dr))
                            && let Some(sh) =
                                op_const_at(inst, &v.src[0], b, guard, &const_vals, &guarded_consts)
                        {
                            if let Some(val) =
                                op_const_at(inst, &v.src[1], b, guard, &const_vals, &guarded_consts)
                            {
                                let k = val.wrapping_shl(sh & 31);
                                if guard.is_none() {
                                    const_vals.insert(w, k);
                                    if k < 0x10000 {
                                        max_small.insert(w, k);
                                    }
                                } else if let Some(g) = guard {
                                    guarded_consts.insert(w, (b, g, k));
                                }
                            } else if guard.is_none()
                                && sh <= 4
                                && let Some(rv) = op_read_val(inst, &v.src[1])
                                && let Some(&m) = max_small.get(&rv)
                                && let Some(scaled) = m.checked_shl(sh)
                                && scaled < 0x10000
                            {
                                max_small.insert(w, scaled);
                            }
                        }
                    }
                    ("v_mul_lo_u32" | "v_mul_u32_u24", Fields::Valu(v))
                        if plain_valu(v) && v.src.len() >= 2 && guard.is_none() =>
                    {
                        if let Some(Operand::Vector { reg: dr, dwords: 1 }) = v.dst
                            && let Some(w) = inst.write(Reg::V(dr))
                        {
                            let a =
                                op_const_at(inst, &v.src[0], b, None, &const_vals, &guarded_consts);
                            let c =
                                op_const_at(inst, &v.src[1], b, None, &const_vals, &guarded_consts);
                            match (a, c) {
                                (Some(a), Some(c)) => {
                                    let k = a.wrapping_mul(c);
                                    const_vals.insert(w, k);
                                    if k < 0x10000 {
                                        max_small.insert(w, k);
                                    }
                                }
                                (Some(k), None) | (None, Some(k)) => {
                                    let other = if a.is_some() { &v.src[1] } else { &v.src[0] };
                                    if let Some(rv) = op_read_val(inst, other)
                                        && let Some(&m) = max_small.get(&rv)
                                        && let Some(prod) = m.checked_mul(k)
                                        && prod < 0x10000
                                    {
                                        max_small.insert(w, prod);
                                    }
                                }
                                (None, None) => {}
                            }
                        }
                    }
                    ("v_add_nc_u32" | "v_add_co_u32", Fields::Valu(v))
                        if plain_valu(v) && v.src.len() >= 2 =>
                    {
                        if let Some(Operand::Vector { reg: dr, dwords: 1 }) = v.dst
                            && let Some(w) = inst.write(Reg::V(dr))
                        {
                            let a = op_const_at(
                                inst,
                                &v.src[0],
                                b,
                                guard,
                                &const_vals,
                                &guarded_consts,
                            );
                            let c = op_const_at(
                                inst,
                                &v.src[1],
                                b,
                                guard,
                                &const_vals,
                                &guarded_consts,
                            );
                            match (a, c) {
                                (Some(a), Some(c)) => {
                                    let k = a.wrapping_add(c);
                                    if guard.is_none() {
                                        const_vals.insert(w, k);
                                        if k < 0x10000 {
                                            max_small.insert(w, k);
                                        }
                                    } else if let Some(g) = guard {
                                        guarded_consts.insert(w, (b, g, k));
                                    }
                                }
                                (Some(k), None) | (None, Some(k)) if k < 0x10000 => {
                                    let other = if a.is_some() { &v.src[1] } else { &v.src[0] };
                                    if let Some(rv) = op_read_val(inst, other)
                                        && let Some(&m) = max_small.get(&rv)
                                    {
                                        let prev = min_base.get(&rv).copied().unwrap_or(0);
                                        let base = k.saturating_add(prev);
                                        if guard.is_none() {
                                            min_base.insert(w, base);
                                            if let Some(sum) = m.checked_add(k)
                                                && sum < 0x10000
                                            {
                                                max_small.insert(w, sum);
                                            }
                                        } else if let Some(g) = guard {
                                            guarded_min_base.insert(w, (b, g, base));
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    ("v_lshl_add_u32", Fields::Valu(v)) if plain_valu(v) && v.src.len() >= 3 => {
                        if let Some(Operand::Vector { reg: dr, dwords: 1 }) = v.dst
                            && let Some(w) = inst.write(Reg::V(dr))
                            && let Some(sh) =
                                op_const_at(inst, &v.src[1], b, guard, &const_vals, &guarded_consts)
                            && let Some(k) =
                                op_const_at(inst, &v.src[2], b, guard, &const_vals, &guarded_consts)
                        {
                            if let Some(a) =
                                op_const_at(inst, &v.src[0], b, guard, &const_vals, &guarded_consts)
                            {
                                let res = a.wrapping_shl(sh & 31).wrapping_add(k);
                                if guard.is_none() {
                                    const_vals.insert(w, res);
                                    if res < 0x10000 {
                                        max_small.insert(w, res);
                                    }
                                } else if let Some(g) = guard {
                                    guarded_consts.insert(w, (b, g, res));
                                }
                            } else if k < 0x10000
                                && sh <= 4
                                && let Some(rv) = op_read_val(inst, &v.src[0])
                                && let Some(&m) = max_small.get(&rv)
                                && let Some(scaled) = m.checked_shl(sh)
                                && scaled < 0x10000
                            {
                                if guard.is_none() {
                                    min_base.insert(w, k);
                                    if let Some(sum) = scaled.checked_add(k)
                                        && sum < 0x10000
                                    {
                                        max_small.insert(w, sum);
                                    }
                                } else if let Some(g) = guard {
                                    guarded_min_base.insert(w, (b, g, k));
                                }
                            }
                        }
                    }
                    ("v_mad_u32_u24", Fields::Valu(v)) if plain_valu(v) && v.src.len() >= 3 => {
                        if let Some(Operand::Vector { reg: dr, dwords: 1 }) = v.dst
                            && let Some(w) = inst.write(Reg::V(dr))
                            && let Some(k) =
                                op_const_at(inst, &v.src[2], b, guard, &const_vals, &guarded_consts)
                        {
                            let a = op_const_at(
                                inst,
                                &v.src[0],
                                b,
                                guard,
                                &const_vals,
                                &guarded_consts,
                            );
                            let c = op_const_at(
                                inst,
                                &v.src[1],
                                b,
                                guard,
                                &const_vals,
                                &guarded_consts,
                            );
                            match (a, c) {
                                (Some(a), Some(c)) => {
                                    let res =
                                        (a & 0xFF_FFFF).wrapping_mul(c & 0xFF_FFFF).wrapping_add(k);
                                    if guard.is_none() {
                                        const_vals.insert(w, res);
                                        if res < 0x10000 {
                                            max_small.insert(w, res);
                                        }
                                    } else if let Some(g) = guard {
                                        guarded_consts.insert(w, (b, g, res));
                                    }
                                }
                                (Some(scale), None) | (None, Some(scale)) if k < 0x10000 => {
                                    let other = if a.is_some() { &v.src[1] } else { &v.src[0] };
                                    if let Some(rv) = op_read_val(inst, other)
                                        && let Some(&m) = max_small.get(&rv)
                                        && let Some(prod) = m.checked_mul(scale & 0xFF_FFFF)
                                        && prod < 0x10000
                                    {
                                        if guard.is_none() {
                                            min_base.insert(w, k);
                                            if let Some(sum) = prod.checked_add(k)
                                                && sum < 0x10000
                                            {
                                                max_small.insert(w, sum);
                                            }
                                        } else if let Some(g) = guard {
                                            guarded_min_base.insert(w, (b, g, k));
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
            const_vals.len(),
            guarded_consts.len(),
            max_small.len(),
            min_base.len(),
            guarded_min_base.len(),
            zero_iff.len(),
        ) == before
        {
            break;
        }
    }

    let mut tid_zero_atoms: Vec<(Atom, bool, u8)> = Vec::new();
    if required_tid_mask != 0 {
        for &b in &order {
            for (i, inst) in p.blocks[b].insts.iter().enumerate() {
                let Fields::Valu(v) = &inst.fields else {
                    continue;
                };
                if !plain_valu(v) || v.src.len() < 2 {
                    continue;
                }
                let name = inst.name();
                let Some(rest) = name
                    .strip_prefix("v_cmpx_")
                    .or_else(|| name.strip_prefix("v_cmp_"))
                else {
                    continue;
                };
                let (test, unsigned) = if let Some(t) = rest.strip_suffix("_u32") {
                    (t, true)
                } else if let Some(t) = rest.strip_suffix("_i32") {
                    (t, false)
                } else {
                    continue;
                };
                let guard = st.guards.get(b).and_then(|g| g.get(i)).copied().flatten();
                let z0 = op_read_val(inst, &v.src[0]).and_then(|rv| zero_iff.get(&rv).copied());
                let z1 = op_read_val(inst, &v.src[1]).and_then(|rv| zero_iff.get(&rv).copied());
                let k0 = op_const_at(inst, &v.src[0], b, guard, &const_vals, &guarded_consts);
                let k1 = op_const_at(inst, &v.src[1], b, guard, &const_vals, &guarded_consts);
                let (mask, test, k) = match (z0, k1, k0, z1) {
                    (Some(m), Some(k), _, _) => (m, test, k),
                    (_, _, Some(k), Some(m)) => {
                        let flipped = match test {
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
                let want = match (test, unsigned, k) {
                    ("eq", _, 0) => true,
                    ("ne", _, 0) => false,
                    ("le", true, 0) | ("lt", true, 1) => true,
                    ("gt", true, 0) | ("ge", true, 1) => false,
                    _ => continue,
                };
                let atom_val = if name.starts_with("v_cmpx") {
                    inst.write(Reg::S(EXEC))
                } else if let Some(Operand::Scalar { code, .. }) = v.dst
                    && code != NULL
                {
                    inst.write(Reg::S(code))
                } else {
                    None
                };
                if let Some(av) = atom_val {
                    tid_zero_atoms.push((Atom::Lane(av), want, mask));
                }
            }
        }
    }

    fn holds_only_when(
        st: &Structured,
        b: Bool,
        a: Atom,
        want: bool,
        memo: &mut FxMap<(Bool, Atom, bool), bool>,
    ) -> bool {
        if b == Bool::FALSE {
            return true;
        }
        if let Some(&r) = memo.get(&(b, a, want)) {
            return r;
        }
        let r = match st.bools.node(b) {
            None => false,
            Some((x, lo, hi)) if x == a => (if want { lo } else { hi }) == Bool::FALSE,
            Some((_, lo, hi)) => {
                holds_only_when(st, lo, a, want, memo) && holds_only_when(st, hi, a, want, memo)
            }
        };
        memo.insert((b, a, want), r);
        r
    }

    let mut memo: FxMap<(Bool, Atom, bool), bool> = FxMap::default();
    let mut is_tid0 = |b: usize, i: usize| -> bool {
        if required_tid_mask == 0 || tid_zero_atoms.is_empty() {
            return false;
        }
        let reach = st.reach.get(b).copied().unwrap_or(Bool::TRUE);
        let guard = st.guards.get(b).and_then(|g| g.get(i)).copied().flatten();
        let mut proven: u8 = 0;
        for &(atom, want, mask) in &tid_zero_atoms {
            if (proven & mask) == mask {
                continue;
            }
            if holds_only_when(st, reach, atom, want, &mut memo)
                || guard.is_some_and(|g| holds_only_when(st, g, atom, want, &mut memo))
            {
                proven |= mask;
                if (proven & required_tid_mask) == required_tid_mask {
                    return true;
                }
            }
        }
        false
    };

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum DsKind {
        Read,
        Write,
        Atomic,
    }
    #[derive(Clone, Copy)]
    enum DsAddr {
        Const { off: u32, end: u32 },
        Dynamic { min_off: u32 },
    }
    struct DsOp {
        kind: DsKind,
        addr: DsAddr,
        tid0: bool,
    }

    let ds_width_bytes = |name: &str| -> u32 {
        let base = name.trim_end_matches("_hi").trim_end_matches("_d16");
        match base.rsplit('_').next() {
            Some("b8" | "u8" | "i8") => 1,
            Some("b16" | "u16" | "i16") => 2,
            Some("b64" | "u64" | "i64" | "f64") => 8,
            Some("b96") => 12,
            Some("b128") => 16,
            _ => 4,
        }
    };

    let mut scan_block = |cb: usize, from: usize, ops: &mut Vec<DsOp>| -> Result<bool, ()> {
        for (i, inst) in p.blocks[cb].insts.iter().enumerate().skip(from) {
            let name = inst.name();
            if name == "s_barrier" {
                return Ok(true);
            }
            match &inst.fields {
                Fields::Buffer { lds: true, .. } | Fields::Flat { lds: true, .. } => {
                    return Err(());
                }
                Fields::Ds {
                    addr,
                    offset0,
                    offset1,
                    gds,
                    ..
                } => {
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
                    let kind = if name.starts_with("ds_read") {
                        DsKind::Read
                    } else if name.starts_with("ds_write") {
                        DsKind::Write
                    } else {
                        DsKind::Atomic
                    };
                    let tid0 = is_tid0(cb, i);
                    let guard = st.guards.get(cb).and_then(|g| g.get(i)).copied().flatten();
                    let base_const = addr.as_ref().and_then(|a| {
                        op_const_at(inst, a, cb, guard, &const_vals, &guarded_consts)
                    });
                    let base_min = if base_const.is_some() {
                        0
                    } else {
                        addr.as_ref()
                            .and_then(|a| op_read_val(inst, a))
                            .and_then(|rv| {
                                min_base.get(&rv).copied().or_else(|| {
                                    guard.and_then(|g| {
                                        guarded_min_base
                                            .get(&rv)
                                            .filter(|&&(gb, gg, _)| gb == cb && gg == g)
                                            .map(|&(_, _, mb)| mb)
                                    })
                                })
                            })
                            .unwrap_or(0)
                    };
                    let w = ds_width_bytes(name);
                    let is_pair = name.starts_with("ds_read2")
                        || name.starts_with("ds_write2")
                        || name.starts_with("ds_wrxchg2");
                    let elem_offsets: [Option<u32>; 2] = if is_pair {
                        let scale = w * if name.contains("st64") { 64 } else { 1 };
                        [
                            Some(u32::from(*offset0) * scale),
                            Some(u32::from(*offset1) * scale),
                        ]
                    } else {
                        [Some(u32::from(*offset0) | (u32::from(*offset1) << 8)), None]
                    };
                    for imm_off in elem_offsets.into_iter().flatten() {
                        let ds_addr = match base_const {
                            Some(c) => {
                                let Some(raw_off) = c.checked_add(imm_off) else {
                                    return Err(());
                                };
                                let aligned_off = raw_off & !3;
                                let raw_end = raw_off.saturating_add(w);
                                let aligned_end = raw_end.saturating_add(3) & !3;
                                DsAddr::Const {
                                    off: aligned_off,
                                    end: aligned_end,
                                }
                            }
                            None => {
                                let raw_min = base_min.saturating_add(imm_off);
                                DsAddr::Dynamic {
                                    min_off: raw_min & !3,
                                }
                            }
                        };
                        ops.push(DsOp {
                            kind,
                            addr: ds_addr,
                            tid0,
                        });
                    }
                }
                _ => {}
            }
        }
        Ok(false)
    };

    let mut visited_blocks = vec![false; n];
    let mut queue = std::collections::VecDeque::new();
    let mut ops: Vec<DsOp> = Vec::new();

    for &(start_b, start_i) in &phase_starts {
        if !reachable[start_b] {
            continue;
        }
        visited_blocks.fill(false);
        queue.clear();
        ops.clear();

        if start_i == 0 {
            visited_blocks[start_b] = true;
        }
        let Ok(hit_barrier) = scan_block(start_b, start_i, &mut ops) else {
            return false;
        };
        if !hit_barrier {
            for succ in p.blocks[start_b].exit.successors() {
                if succ < n && !visited_blocks[succ] {
                    visited_blocks[succ] = true;
                    queue.push_back(succ);
                }
            }
        }
        while let Some(cb) = queue.pop_front() {
            let Ok(hit_barrier) = scan_block(cb, 0, &mut ops) else {
                return false;
            };
            if !hit_barrier {
                for succ in p.blocks[cb].exit.successors() {
                    if succ < n && !visited_blocks[succ] {
                        visited_blocks[succ] = true;
                        queue.push_back(succ);
                    }
                }
            }
        }

        let has_read = ops.iter().any(|o| o.kind == DsKind::Read);
        let has_write = ops.iter().any(|o| o.kind == DsKind::Write);
        let has_atomic = ops.iter().any(|o| o.kind == DsKind::Atomic);
        let kind_count = usize::from(has_read) + usize::from(has_write) + usize::from(has_atomic);
        if kind_count <= 1 {
            continue;
        }
        if ops.iter().all(|o| o.tid0) {
            continue;
        }
        if !has_write {
            let disjoint = ops
                .iter()
                .filter(|o| o.kind == DsKind::Atomic)
                .all(|a| match a.addr {
                    DsAddr::Const {
                        off: a_off,
                        end: a_end,
                    } => ops
                        .iter()
                        .filter(|o| o.kind == DsKind::Read)
                        .all(|r| match r.addr {
                            DsAddr::Const {
                                off: r_off,
                                end: r_end,
                            } => r_end <= a_off || a_end <= r_off,
                            DsAddr::Dynamic { min_off } => min_off >= a_end,
                        }),
                    DsAddr::Dynamic { .. } => false,
                });
            if disjoint {
                continue;
            }
        }
        return false;
    }

    true
}

