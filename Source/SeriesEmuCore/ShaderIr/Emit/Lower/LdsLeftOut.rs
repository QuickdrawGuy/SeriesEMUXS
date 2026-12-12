use super::*;

pub(in crate::ShaderIr::Emit::Lower) fn lds_left_out(
    p: &Program,
    st: &Structured,
    all: &[bool],
    meet: Option<&[Meetings]>,
    sections: &[HashMap<usize, super::super::Wave::Section>],
) -> LdsLeft {
    let n = p.blocks.len().min(st.exits.len()).min(all.len());
    let none = Meetings::default();
    let meet_at = |b: usize| meet.map_or(none, |m| m.get(b).copied().unwrap_or(none));

    let own = |b: usize| meet.is_none() || all[b];

    let walk = |b: usize, mut dirty: bool, mut left: Option<&mut LdsLeft>| -> bool {
        let m = meet_at(b);
        if m.start {
            if !dirty && let Some(l) = left.as_deref_mut() {
                l.start[b] = true;
            }
            dirty = false;
        }
        let block_secs = &sections[b];
        for (i, inst) in p.blocks[b].insts.iter().enumerate() {
            let lowered = block_secs.is_empty()
                || !block_secs
                    .iter()
                    .any(|(&start, sec)| i > start && i < sec.end);
            match lds_use(inst) {
                LdsUse::Write => dirty = true,
                LdsUse::Read if lowered && own(b) => {
                    if !dirty && let Some(l) = left.as_deref_mut() {
                        l.reads.insert((b, i));
                    }
                    dirty = false;
                }
                LdsUse::Barrier if lowered && all[b] => dirty = false,
                _ => {}
            }
        }
        if m.exit {
            if !dirty
                && !m.exit_writes
                && let Some(l) = left.as_deref_mut()
            {
                l.exit[b] = true;
            }
            dirty = false;
        }
        dirty
    };

    let transfer: Vec<[bool; 2]> = (0..n)
        .map(|b| [walk(b, false, None), walk(b, true, None)])
        .collect();

    let mut dirty_in = vec![false; n];
    loop {
        let mut changed = false;
        for b in 0..n {
            if !transfer[b][usize::from(dirty_in[b])] {
                continue;
            }
            match st.exits[b] {
                LaneExit::Jump(t) => {
                    if t < n && !dirty_in[t] {
                        dirty_in[t] = true;
                        changed = true;
                    }
                }
                LaneExit::Branch {
                    taken, not_taken, ..
                } => {
                    for t in [taken, not_taken] {
                        if t < n && !dirty_in[t] {
                            dirty_in[t] = true;
                            changed = true;
                        }
                    }
                }
                LaneExit::End | LaneExit::Indirect => {}
            }
        }
        if !changed {
            break;
        }
    }
    let mut left = LdsLeft {
        reads: FxSet::default(),
        start: vec![false; n],
        exit: vec![false; n],
    };
    for b in 0..n {
        walk(b, dirty_in[b], Some(&mut left));
    }
    left
}


pub(in crate::ShaderIr::Emit::Lower) fn lds_init_hoist_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| None::<std::ffi::OsString>.is_none_or(|v| v != "0"))
}


pub(in crate::ShaderIr::Emit::Lower) fn accumulator_identity(name: &str) -> Option<u32> {
    Some(match name.replace("_rtn", "").as_str() {
        "ds_min_u32" | "ds_and_b32" => u32::MAX,
        "ds_max_u32" | "ds_add_u32" | "ds_or_b32" | "ds_xor_b32" => 0,
        "ds_min_i32" => 0x7FFF_FFFF,
        "ds_max_i32" => 0x8000_0000,
        _ => return None,
    })
}


pub(in crate::ShaderIr::Emit::Lower) fn lds_init_hoists(p: &Program, dwords: u32) -> Vec<(u32, u32)> {
    let constant = |insts: &[Inst], i: usize, x: Value| -> Option<u32> {
        let d = insts[..i]
            .iter()
            .rposition(|j| j.writes.iter().any(|w| w.1 == x))?;
        let Fields::Valu(f) = &insts[d].fields else {
            return None;
        };
        let plain = insts[d].name() == "v_mov_b32"
            && f.abs == 0
            && f.neg == 0
            && !f.clamp
            && f.omod == 0
            && f.opsel == 0
            && f.sdwa.is_none()
            && f.dpp.is_none()
            && insts[d + 1..i]
                .iter()
                .all(|j| j.write(Reg::S(EXEC)).is_none() && j.write(Reg::S(EXEC + 1)).is_none());
        if !plain {
            return None;
        }
        match f.src.first()? {
            Operand::Const(c) => crate::ShaderIr::Resource::inline(*c),
            Operand::Literal(k) => Some(*k),
            _ => None,
        }
    };
    let operand = |insts: &[Inst], i: usize, o: Option<&Operand>| -> Option<u32> {
        let &Operand::Vector { reg, .. } = o? else {
            return None;
        };
        constant(insts, i, insts[i].read(Reg::V(reg))?)
    };
    let mut stores: std::collections::BTreeMap<u32, Vec<u32>> = std::collections::BTreeMap::new();
    let mut atomics: std::collections::BTreeMap<u32, Vec<u32>> = std::collections::BTreeMap::new();
    for block in &p.blocks {
        let insts = &block.insts;
        for (i, inst) in insts.iter().enumerate() {
            let Fields::Ds {
                addr,
                data,
                offset0,
                offset1,
                gds,
                ..
            } = &inst.fields
            else {
                continue;
            };
            let name = inst.name();
            if *gds
                || name.starts_with("ds_swizzle")
                || name.contains("permute")
                || name.starts_with("ds_read")
            {
                continue;
            }
            let Some(base) = operand(insts, i, addr.as_ref()) else {
                return Vec::new();
            };
            let single = u32::from(*offset0) | u32::from(*offset1) << 8;
            let dword = |bytes: u32| base.wrapping_add(bytes) / 4;
            match name {
                "ds_write_b32" | "ds_write2_b32" => {
                    let at: &[u32] = if name == "ds_write_b32" {
                        &[single]
                    } else {
                        &[u32::from(*offset0) * 4, u32::from(*offset1) * 4]
                    };
                    for (n, &bytes) in at.iter().enumerate() {
                        let Some(k) = operand(insts, i, data.get(n)) else {
                            return Vec::new();
                        };
                        stores.entry(dword(bytes)).or_default().push(k);
                    }
                }
                _ => {
                    let Some(identity) = accumulator_identity(name) else {
                        return Vec::new();
                    };
                    atomics.entry(dword(single)).or_default().push(identity);
                }
            }
        }
    }
    stores
        .into_iter()
        .filter_map(|(dword, values)| {
            let k = values[0];
            let ids = atomics.get(&dword)?;
            (dword < dwords && values.iter().all(|&v| v == k) && ids.iter().all(|&v| v == k))
                .then_some((dword, k))
        })
        .collect()
}


pub(in crate::ShaderIr::Emit::Lower) fn half_lane(p: &Program, native: &crate::ShaderIr::Native::NativeProgram) -> Option<Value> {
    let StageIo::Cs(cs) = &native.io else {
        return None;
    };
    if !native.wave64 || cs.threads != [64, 1, 1] {
        return None;
    }
    p.inputs.iter().find(|i| i.0 == Reg::V(0)).map(|i| i.1)
}


pub(in crate::ShaderIr::Emit::Lower) fn half_atoms(p: &Program, lane: Value) -> (Vec<Atom>, Vec<Atom>) {
    let (mut lower, mut upper) = (Vec::new(), Vec::new());
    for inst in p.blocks.iter().flat_map(|b| &b.insts) {
        let Fields::Valu(v) = &inst.fields else {
            continue;
        };
        let name = inst.name();
        let Some(rest) = name
            .strip_prefix("v_cmpx_")
            .or_else(|| name.strip_prefix("v_cmp_"))
        else {
            continue;
        };
        let Some(test) = rest
            .strip_suffix("_u32")
            .or_else(|| rest.strip_suffix("_i32"))
        else {
            continue;
        };
        if v.dpp.is_some() || v.sdwa.is_some() {
            continue;
        }
        let k = |o: &Operand| match *o {
            Operand::Const(c) => crate::ShaderIr::Resource::inline(c).filter(|&k| k < 64),
            Operand::Literal(x) if x < 64 => Some(x),
            _ => None,
        };
        let is_lane = |o: &Operand| matches!(*o, Operand::Vector { reg, .. } if inst.read(Reg::V(reg)) == Some(lane));

        let (test, k) = match &v.src[..] {
            [a, b] if is_lane(b) => match (k(a), test) {
                (Some(k), "gt") => ("lt", k),
                (Some(k), "lt") => ("gt", k),
                (Some(k), "ge") => ("le", k),
                (Some(k), "le") => ("ge", k),
                (Some(k), "eq") => ("eq", k),
                _ => continue,
            },
            [a, b] if is_lane(a) => match k(b) {
                Some(k) => (test, k),
                None => continue,
            },
            _ => continue,
        };
        let low = match test {
            "lt" if k <= 32 => true,
            "le" if k <= 31 => true,
            "eq" => k <= 31,
            "gt" if k >= 31 => false,
            "ge" if k >= 32 => false,
            _ => continue,
        };
        let atoms = inst
            .writes
            .iter()
            .filter(|w| matches!(w.0, Reg::S(_)))
            .map(|w| Atom::Lane(w.1));
        if low {
            lower.extend(atoms)
        } else {
            upper.extend(atoms)
        }
    }
    (lower, upper)
}


pub(in crate::ShaderIr::Emit::Lower) fn holds_only_with(
    st: &Structured,
    b: Bool,
    a: Atom,
    memo: &mut HashMap<(Bool, Atom), bool>,
) -> bool {
    if b == Bool::FALSE {
        return true;
    }
    if let Some(&r) = memo.get(&(b, a)) {
        return r;
    }
    let r = match st.bools.node(b) {
        None => false,
        Some((x, lo, _)) if x == a => lo == Bool::FALSE,
        Some((_, lo, hi)) => holds_only_with(st, lo, a, memo) && holds_only_with(st, hi, a, memo),
    };
    memo.insert((b, a), r);
    r
}


pub(in crate::ShaderIr::Emit::Lower) fn lane_constant_masks(st: &Structured) -> bool {
    let whens = st.exits.iter().filter_map(|e| match *e {
        LaneExit::Branch { when, .. } => Some(when),
        _ => None,
    });
    let mut work: Vec<Bool> = st
        .guards
        .iter()
        .flatten()
        .flatten()
        .copied()
        .chain(whens)
        .collect();

    let (mut seen, mut joins) = (HashSet::new(), HashSet::new());
    while let Some(g) = work.pop() {
        if !seen.insert(g) {
            continue;
        }
        for a in st.bools.support(g) {
            match a {
                Atom::Opaque(..) | Atom::Constant(_) => return true,
                Atom::Phi(id) if joins.insert(id) => {
                    if let Some(edges) = st.phi_masks.get(&id) {
                        work.extend(edges.iter().copied());
                    }
                }
                _ => {}
            }
        }
    }
    false
}


pub(in crate::ShaderIr::Emit) const MAX_LDS_DWORDS: u32 = 8192;


#[cfg_attr(not(test), allow(dead_code))]
pub(in crate::ShaderIr::Emit) fn crosses_halves(p: &Program, st: &Structured) -> bool {
    p.blocks.iter().flat_map(|b| &b.insts).any(|i| {
        let n = i.name();
        n.starts_with("v_mbcnt")
            || matches!(n, "v_readlane_b32" | "v_writelane_b32")
            || n.starts_with("ds_permute")
            || reads_mask_as_data(st, i)
    }) || lane_constant_masks(st)
        || !st.wide.is_empty()
}


#[cfg_attr(not(test), allow(dead_code))]
pub(in crate::ShaderIr::Emit) fn prefer_local_waves(p: &Program, st: &Structured, res: &Resources) -> bool {
    if !crosses_halves(p, st) || wave_local(p, st).is_err() {
        return false;
    }
    let has_idiom_op = p.blocks.iter().enumerate().any(|(b, blk)| {
        !super::super::Wave::sections(p, b).is_empty()
            || blk.insts.iter().any(|i| {
                let n = i.name();
                n.starts_with("s_bcnt1_i32_")
                    || n.starts_with("s_ff1_i32_")
                    || (n.starts_with("v_mbcnt_")
                        && matches!(&i.fields, Fields::Valu(v) if matches!(v.src.first(), Some(Operand::Scalar { .. }))))
            })
    });
    if has_idiom_op {
        return true;
    }
    !p.blocks.iter().flat_map(|b| &b.insts).any(|i| {
        i.name() == "v_readfirstlane_b32"
            && !i
                .writes
                .first()
                .is_some_and(|w| res.waterfall.reads.contains(&w.1))
    })
}


pub(in crate::ShaderIr::Emit) fn with_mask_ops_on_numbers<R>(f: impl FnOnce() -> R) -> R {
    let was = MASK_OPS_ON_NUMBERS.replace(true);
    let r = f();
    MASK_OPS_ON_NUMBERS.set(was);
    r
}


pub(in crate::ShaderIr::Emit::Lower) static HOST_MAX_WAVE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);


pub fn set_host_max_wave(lanes: u32) {
    HOST_MAX_WAVE.store(lanes, std::sync::atomic::Ordering::Relaxed);
}

/// The host card is AMD's: set once when the host device is made, before the first
/// translation. A few translations take a form AMD's shader compiler gets right (see
/// [`host_is_amd`]'s users); the shader cache keys on it.
static HOST_AMD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_host_amd(amd: bool) {
    HOST_AMD.store(amd, std::sync::atomic::Ordering::Relaxed);
}

pub fn host_is_amd() -> bool {
    HOST_AMD.load(std::sync::atomic::Ordering::Relaxed)
}


pub(in crate::ShaderIr::Emit::Lower) static HOST_MIN_WAVE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(32);


pub fn set_wave_lane_count_min(lanes: u32) {
    HOST_MIN_WAVE.store(lanes, std::sync::atomic::Ordering::Relaxed);
}


pub fn wave_lane_count_min() -> u32 {
    #[cfg(test)]
    if let Some(lanes) = TEST_HOST_MIN_WAVE.get() {
        return lanes;
    }
    HOST_MIN_WAVE.load(std::sync::atomic::Ordering::Relaxed)
}


#[cfg_attr(not(test), allow(dead_code))]
pub(in crate::ShaderIr::Emit) fn with_own_barriers<R>(f: impl FnOnce() -> R) -> R {
    let was = OWN_BARRIERS.replace(true);
    let r = f();
    OWN_BARRIERS.set(was);
    r
}

