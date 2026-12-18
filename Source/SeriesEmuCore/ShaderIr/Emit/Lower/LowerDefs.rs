use super::*;

pub(in crate::ShaderIr::Emit::Lower) struct Lower<'a> {
    pub(in crate::ShaderIr::Emit::Lower) s: Shader,
    pub(in crate::ShaderIr::Emit::Lower) x: &'a Parts<'a>,
    pub(in crate::ShaderIr::Emit::Lower) bad: &'a FxMap<Value, Why>,
    pub(in crate::ShaderIr::Emit::Lower) lane_fail: FxMap<Value, Why>,
    pub(in crate::ShaderIr::Emit::Lower) vals: ValMap<Val>,
    pub(in crate::ShaderIr::Emit::Lower) floats: FxMap<Value, V>,

    pub(in crate::ShaderIr::Emit::Lower) block: Vec<Option<usize>>,
    pub(in crate::ShaderIr::Emit::Lower) cur: usize,

    pub(in crate::ShaderIr::Emit::Lower) bools: FxMap<(usize, bool, Bool), V>,

    pub(in crate::ShaderIr::Emit::Lower) reordered: Reordered,
    pub(in crate::ShaderIr::Emit::Lower) lane_bits: FxMap<Value, V>,

    pub(in crate::ShaderIr::Emit::Lower) phi_at: &'a FxMap<Value, (usize, usize)>,

    pub(in crate::ShaderIr::Emit::Lower) readers: &'a Readers,

    pub(in crate::ShaderIr::Emit::Lower) stale: FxSet<Value>,
    pub(in crate::ShaderIr::Emit::Lower) mask_phis: FxMap<Value, V>,
    pub(in crate::ShaderIr::Emit::Lower) pending_masks: Vec<(V, usize, usize)>,
    pub(in crate::ShaderIr::Emit::Lower) data_phis: Vec<(V, usize, usize)>,
    pub(in crate::ShaderIr::Emit::Lower) read_phis: HashSet<Value>,

    pub(in crate::ShaderIr::Emit::Lower) read_phi_sites: FxMap<Value, Vec<Vec<(Bool, bool)>>>,

    pub(in crate::ShaderIr::Emit::Lower) keeping: bool,

    pub(in crate::ShaderIr::Emit::Lower) in_inst_block: Option<usize>,

    pub(in crate::ShaderIr::Emit::Lower) cur_guard_bool: Option<Bool>,
    pub(in crate::ShaderIr::Emit::Lower) params: FxMap<Value, (usize, u32)>,
    pub(in crate::ShaderIr::Emit::Lower) user_data: Option<V>,
    pub(in crate::ShaderIr::Emit::Lower) user_reads: BTreeMap<u32, UserData>,

    pub(in crate::ShaderIr::Emit::Lower) half_views: std::collections::BTreeSet<(u8, u32)>,
    pub(in crate::ShaderIr::Emit::Lower) half_accesses: u32,

    pub(in crate::ShaderIr::Emit::Lower) constant_reads: BTreeMap<(u8, u32), (u32, u32)>,

    pub(in crate::ShaderIr::Emit::Lower) slot_entries: std::collections::BTreeSet<(u8, u32)>,

    pub(in crate::ShaderIr::Emit::Lower) halves_only: std::collections::BTreeSet<(u8, u32)>,
    pub(in crate::ShaderIr::Emit::Lower) samplers: Vec<[u32; 4]>,
    pub(in crate::ShaderIr::Emit::Lower) descriptors: FxMap<(Site, bool), &'a Source>,
    pub(in crate::ShaderIr::Emit::Lower) scalar: FxMap<Site, Address>,
    pub(in crate::ShaderIr::Emit::Lower) exports: FxMap<Site, &'a Export>,
    pub(in crate::ShaderIr::Emit::Lower) interps: FxMap<Site, &'a Interp>,
    pub(in crate::ShaderIr::Emit::Lower) handles: FxMap<(usize, Site, u8, bool, (u32, u32)), V>,

    pub(in crate::ShaderIr::Emit::Lower) strides: FxMap<(usize, Site, u8), V>,

    pub(in crate::ShaderIr::Emit::Lower) shifts: FxMap<(usize, Site, u8), V>,

    pub(in crate::ShaderIr::Emit::Lower) constants: FxMap<(usize, Site, u8), (V, V)>,

    pub(in crate::ShaderIr::Emit::Lower) edges: FxMap<(usize, usize), usize>,

    pub(in crate::ShaderIr::Emit::Lower) exported: Vec<bool>,

    pub(in crate::ShaderIr::Emit::Lower) rpo: Vec<usize>,

    pub(in crate::ShaderIr::Emit::Lower) tail: Vec<Option<usize>>,

    pub(in crate::ShaderIr::Emit::Lower) writes_uavs: bool,

    pub(in crate::ShaderIr::Emit::Lower) src0: Option<V>,

    pub(in crate::ShaderIr::Emit::Lower) console_lanes: bool,

    pub(in crate::ShaderIr::Emit::Lower) flat: Option<V>,

    pub(in crate::ShaderIr::Emit::Lower) no_barrier: FxSet<usize>,

    pub(in crate::ShaderIr::Emit::Lower) split_lds: bool,

    pub(in crate::ShaderIr::Emit::Lower) lds_meet: Option<(Vec<bool>, Vec<Meetings>)>,

    pub(in crate::ShaderIr::Emit::Lower) lds_left: LdsLeft,

    pub(in crate::ShaderIr::Emit::Lower) lds_counts: [u32; 2],

    pub(in crate::ShaderIr::Emit::Lower) exchange: Option<(u32, bool, Vec<bool>)>,

    pub(in crate::ShaderIr::Emit::Lower) local: bool,

    pub(in crate::ShaderIr::Emit::Lower) local_ok: bool,

    pub(in crate::ShaderIr::Emit::Lower) local_any: bool,

    pub(in crate::ShaderIr::Emit::Lower) uniform: FxSet<Value>,

    pub(in crate::ShaderIr::Emit::Lower) alike: Option<super::super::Alike::Alike>,

    pub(in crate::ShaderIr::Emit::Lower) batch_slots: Option<(u32, u32)>,
    pub(in crate::ShaderIr::Emit::Lower) lane_batch: FxMap<(usize, usize), V>,

    pub(in crate::ShaderIr::Emit::Lower) own_bits: super::super::OwnBits::OwnBits,

    pub(in crate::ShaderIr::Emit::Lower) clane: Option<V>,

    pub(in crate::ShaderIr::Emit::Lower) pair: Option<V>,

    pub(in crate::ShaderIr::Emit::Lower) split_wave: bool,

    pub(in crate::ShaderIr::Emit::Lower) halves: Option<u32>,
    pub(in crate::ShaderIr::Emit::Lower) wave_base: Option<V>,

    pub(in crate::ShaderIr::Emit::Lower) pops: bool,

    pub(in crate::ShaderIr::Emit::Lower) half_outputs: HashMap<u8, (bool, Option<u8>)>,

    /// DXIL output element per hardware color export slot ([`color_outputs`]).
    pub(in crate::ShaderIr::Emit::Lower) color_outputs: [Option<usize>; 8],

    pub(in crate::ShaderIr::Emit::Lower) mask_data: MaskData,

    pub(in crate::ShaderIr::Emit::Lower) mask_ok: bool,

    pub(in crate::ShaderIr::Emit::Lower) ballots: FxMap<Value, (V, V)>,

    pub(in crate::ShaderIr::Emit::Lower) balloting: FxSet<Value>,

    pub(in crate::ShaderIr::Emit::Lower) def_block: &'a [u32],

    pub(in crate::ShaderIr::Emit::Lower) cur_ir: usize,

    pub(in crate::ShaderIr::Emit::Lower) cur_site: (usize, usize),

    pub(in crate::ShaderIr::Emit::Lower) made_of: Made,
    pub(in crate::ShaderIr::Emit::Lower) made: FxMap<Value, V>,
    pub(in crate::ShaderIr::Emit::Lower) made_phis: Vec<(V, usize, usize)>,

    pub(in crate::ShaderIr::Emit::Lower) unguarded: bool,

    pub(in crate::ShaderIr::Emit::Lower) cur_inst: usize,

    pub(in crate::ShaderIr::Emit::Lower) scalars: super::super::Made::Made,

    pub(in crate::ShaderIr::Emit::Lower) free: FxMap<Value, V>,

    pub(in crate::ShaderIr::Emit::Lower) free_on: bool,

    pub(in crate::ShaderIr::Emit::Lower) free_phis: Vec<(V, usize, usize)>,

    pub(in crate::ShaderIr::Emit::Lower) free_bits: FxSet<Value>,

    pub(in crate::ShaderIr::Emit::Lower) sections: &'a [HashMap<usize, super::super::Wave::Section>],

    pub(in crate::ShaderIr::Emit::Lower) section_out: &'a FxSet<Value>,

    pub(in crate::ShaderIr::Emit::Lower) code_table: Option<(V, u32, u32)>,

    pub(in crate::ShaderIr::Emit::Lower) counters: HashMap<usize, (V, Vec<(V, usize)>)>,

    pub(in crate::ShaderIr::Emit::Lower) abort: Option<usize>,

    pub(in crate::ShaderIr::Emit::Lower) rules: super::super::ByHash::Rules,

    pub(in crate::ShaderIr::Emit::Lower) meets: Vec<usize>,

    pub(in crate::ShaderIr::Emit::Lower) left: &'a [crate::ShaderIr::IrCore::Left],

    pub(in crate::ShaderIr::Emit::Lower) inner: Vec<Option<usize>>,

    pub(in crate::ShaderIr::Emit::Lower) ways: Vec<Option<crate::ShaderIr::IrCore::Way>>,

    pub(in crate::ShaderIr::Emit::Lower) gone: FxMap<usize, Gone>,

    pub(in crate::ShaderIr::Emit::Lower) ask: &'a FxSet<usize>,

    pub(in crate::ShaderIr::Emit::Lower) together: &'a FxSet<usize>,

    pub(in crate::ShaderIr::Emit::Lower) wavewise: &'a FxSet<usize>,

    pub(in crate::ShaderIr::Emit::Lower) gone_slot: Option<u32>,

    pub(in crate::ShaderIr::Emit::Lower) gone_own: Option<V>,

    pub(in crate::ShaderIr::Emit::Lower) every: Option<Vec<bool>>,

    pub(in crate::ShaderIr::Emit::Lower) quad_live: FxMap<Value, V>,
    pub(in crate::ShaderIr::Emit::Lower) quad_live_on: FxSet<Value>,

    pub(in crate::ShaderIr::Emit::Lower) quad_whole: Option<Option<Vec<bool>>>,

    pub(in crate::ShaderIr::Emit::Lower) quad_pos: Option<V>,

    pub(in crate::ShaderIr::Emit::Lower) quad_every: Option<Option<Vec<bool>>>,

    pub(in crate::ShaderIr::Emit::Lower) span: Option<Span>,

    pub(in crate::ShaderIr::Emit::Lower) live_guards: FxMap<(usize, V), V>,

    pub(in crate::ShaderIr::Emit::Lower) round16: Vec<Option<u8>>,
    pub(in crate::ShaderIr::Emit::Lower) mode16: Option<u8>,

    pub(in crate::ShaderIr::Emit::Lower) rq: &'a RayQuery::Plan,

    pub(in crate::ShaderIr::Emit::Lower) rq_handles: FxMap<usize, V>,

    pub(in crate::ShaderIr::Emit::Lower) rq_merge_phis: HashMap<usize, V>,

    #[cfg(test)]
    pub(in crate::ShaderIr::Emit::Lower) legacy_mul_guard_checks: u32,
}


pub(in crate::ShaderIr::Emit::Lower) fn round16_after(inst: &Inst, mode: Option<u8>) -> Option<u8> {
    match (inst.name(), &inst.fields) {
        ("s_round_mode", Fields::Sopp { imm }) => Some((imm >> 2 & 3) as u8),
        (
            "s_setreg_imm32_b32" | "s_setreg_b32",
            Fields::Sop {
                src, imm: Some(h), ..
            },
        ) => {
            let (id, off, size) = (h & 0x3F, h >> 6 & 0x1F, (h >> 11 & 0x1F) + 1);

            if id != 1 || off >= 4 || off + size <= 2 {
                return mode;
            }
            match src.first() {
                Some(&Operand::Literal(x)) if off <= 2 && off + size >= 4 => {
                    Some((x >> (2 - off) & 3) as u8)
                }
                _ => None,
            }
        }
        _ => mode,
    }
}


pub(in crate::ShaderIr::Emit::Lower) fn round16(p: &Program) -> Vec<Option<u8>> {
    let mut entry: Vec<Option<Option<u8>>> = vec![None; p.blocks.len()];
    entry[0] = Some(Some(0));
    let order = crate::ShaderIr::IrCore::reverse_postorder(&p.blocks);
    loop {
        let mut changed = false;
        for &b in &order {
            let Some(mut m) = entry[b] else { continue };
            for inst in &p.blocks[b].insts {
                m = round16_after(inst, m);
            }
            for s in p.blocks[b].exit.successors() {
                let new = match entry[s] {
                    None => Some(m),
                    Some(old) if old == m => continue,
                    Some(_) => Some(None),
                };
                if entry[s] != new {
                    entry[s] = new;
                    changed = true;
                }
            }
        }
        if !changed {
            return entry.into_iter().map(Option::flatten).collect();
        }
    }
}


#[derive(Debug, Clone, Copy)]
pub(in crate::ShaderIr::Emit::Lower) struct Gone {
    pub(in crate::ShaderIr::Emit::Lower) gone: V,
    pub(in crate::ShaderIr::Emit::Lower) live: V,

    pub(in crate::ShaderIr::Emit::Lower) leaves: V,
    pub(in crate::ShaderIr::Emit::Lower) stays: V,

    pub(in crate::ShaderIr::Emit::Lower) ended: bool,
}


pub(in crate::ShaderIr::Emit::Lower) struct Span {
    pub(in crate::ShaderIr::Emit::Lower) head: usize,
    pub(in crate::ShaderIr::Emit::Lower) join: usize,

    pub(in crate::ShaderIr::Emit::Lower) written: Vec<(Value, V)>,
}


pub(in crate::ShaderIr::Emit) const LOOP_LIMIT: u32 = 1 << 20;


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::ShaderIr::Emit::Lower) enum MaskData {
    Console,

    Host,

    None,
}


pub(in crate::ShaderIr::Emit) const LANE_MASK: Why = "a lane mask read as data";


pub(in crate::ShaderIr::Emit) const MASK_ELSEWHERE: Why = "a lane mask holding lanes elsewhere read as data";


pub(in crate::ShaderIr::Emit) fn all_lane_blocks(st: &Structured) -> Option<Vec<bool>> {
    let n = st.exits.len();
    let mut all = vec![true; n];
    for (_, region) in lane_regions(st)? {
        for b in (0..n).filter(|&b| region[b]) {
            all[b] = false;
        }
    }
    Some(all)
}


/// Like `all_lane_blocks`, but for multi-wave (`group > 64`) compute shaders:
/// an `Atom::Uniform(scc)` branch is only workgroup-uniform when `scc` does not
/// depend on per-wave values (`s_bcnt1`, `v_readfirstlane`, `v_cmp`, `V(_)` etc.).
/// Uses optimistic divergence propagation so workgroup-uniform counted loops
/// remain uniform while wave-divergent `s_cbranch_scc` regions are excluded.
pub(in crate::ShaderIr::Emit) fn all_group_blocks(
    p: &Program,
    st: &Structured,
) -> Option<Vec<bool>> {
    let n = st.exits.len();
    let max_val = p
        .inputs
        .iter()
        .map(|i| i.1.0 as usize + 1)
        .chain(p.blocks.iter().flat_map(|b| {
            b.phis.iter().map(|phi| phi.value.0 as usize + 1).chain(
                b.insts
                    .iter()
                    .flat_map(|i| i.writes.iter().map(|w| w.1.0 as usize + 1)),
            )
        }))
        .max()
        .unwrap_or(0);

    let is_plain_scalar_reg = |r: Reg| match r {
        Reg::S(c) => {
            c != EXEC
                && c != EXEC + 1
                && c != crate::ShaderIr::IrCore::VCC
                && c != crate::ShaderIr::IrCore::VCC + 1
        }
        Reg::Scc => true,
        Reg::V(_) => false,
    };
    let is_mask = |v: Value| st.masks.contains_key(&v) || st.highs.contains_key(&v);
    let is_wave_scalar_op = |name: &str| {
        name.starts_with("s_bcnt1_")
            || name.starts_with("s_bcnt0_")
            || name.starts_with("s_ff1_")
            || name.starts_with("s_ff0_")
            || name.starts_with("s_flbit_")
            || name.contains("saveexec")
            || name.contains("wrexec")
            || name.starts_with("s_wqm_")
            || name.starts_with("s_quadmask_")
            || name.starts_with("s_bitreplicate_")
            || name.starts_with("s_sendmsg")
            || name.starts_with("s_getreg")
            || name.starts_with("s_memtime")
            || name.starts_with("s_memrealtime")
    };

    let mut divergent = vec![false; max_val];
    for &(r, v) in &p.inputs {
        if !is_plain_scalar_reg(r) || is_mask(v) {
            divergent[v.0 as usize] = true;
        }
    }
    for blk in p.blocks.iter().take(n) {
        for phi in &blk.phis {
            if !is_plain_scalar_reg(phi.reg) || is_mask(phi.value) {
                divergent[phi.value.0 as usize] = true;
            }
        }
        for inst in &blk.insts {
            let scalar_op = matches!(inst.fields, Fields::Sop { .. } | Fields::Smem { .. })
                && !is_wave_scalar_op(inst.name())
                && inst.reads.iter().all(|&(r, v)| is_plain_scalar_reg(r) && !is_mask(v));
            for &(r, v) in &inst.writes {
                if !scalar_op || !is_plain_scalar_reg(r) || is_mask(v) {
                    divergent[v.0 as usize] = true;
                }
            }
        }
    }

    loop {
        let mut all = vec![true; n];
        for (_, region) in branch_regions_with(st, false, |v| {
            !divergent.get(v.0 as usize).copied().unwrap_or(true)
        })? {
            for b in (0..n).filter(|&b| region[b]) {
                all[b] = false;
            }
        }

        let mut changed = false;
        loop {
            let mut inner = false;
            for blk in p.blocks.iter().take(n) {
                let pred_divergent = blk
                    .preds
                    .iter()
                    .any(|&pr| !all.get(pr).copied().unwrap_or(false));
                for phi in &blk.phis {
                    let idx = phi.value.0 as usize;
                    if idx < divergent.len() && !divergent[idx] {
                        let any_arg_div = phi
                            .args
                            .iter()
                            .any(|a| divergent.get(a.0 as usize).copied().unwrap_or(true));
                        let ctrl_div = pred_divergent
                            && phi.args.first().is_some_and(|first| {
                                phi.args.iter().any(|a| a != first)
                            });
                        if any_arg_div || ctrl_div {
                            divergent[idx] = true;
                            inner = true;
                        }
                    }
                }
                for inst in &blk.insts {
                    let any_read_div = inst
                        .reads
                        .iter()
                        .any(|&(_, v)| divergent.get(v.0 as usize).copied().unwrap_or(true));
                    if any_read_div {
                        for &(_, v) in &inst.writes {
                            let idx = v.0 as usize;
                            if idx < divergent.len() && !divergent[idx] {
                                divergent[idx] = true;
                                inner = true;
                            }
                        }
                    }
                }
            }
            if !inner {
                break;
            }
            changed = true;
        }
        if !changed {
            return Some(all);
        }
    }
}


pub(in crate::ShaderIr::Emit) fn lane_regions(st: &Structured) -> Option<Vec<(usize, Vec<bool>)>> {
    branch_regions(st, false)
}


pub(in crate::ShaderIr::Emit) fn branch_regions(st: &Structured, every: bool) -> Option<Vec<(usize, Vec<bool>)>> {
    branch_regions_with(st, every, |_| true)
}


fn branch_regions_with(
    st: &Structured,
    every: bool,
    uniform_ok: impl Fn(Value) -> bool,
) -> Option<Vec<(usize, Vec<bool>)>> {
    let n = st.exits.len();
    let mut succ: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (b, e) in st.exits.iter().enumerate() {
        match *e {
            LaneExit::Jump(t) => succ[b].push(t),
            LaneExit::Branch {
                taken, not_taken, ..
            } => {
                succ[b].push(taken);
                succ[b].push(not_taken);
            }
            LaneExit::End => {}
            LaneExit::Indirect => return None,
        }
    }

    let words = n.div_ceil(64);
    let mut pdom = vec![u64::MAX; n * words];
    for b in 0..n {
        if succ[b].is_empty() {
            let row = &mut pdom[b * words..(b + 1) * words];
            row.fill(0);
            row[b / 64] |= 1 << (b % 64);
        }
    }
    let mut v = vec![0u64; words];
    let mut changed = true;
    while changed {
        changed = false;
        for b in (0..n).rev() {
            if succ[b].is_empty() {
                continue;
            }
            v.fill(u64::MAX);
            for &t in &succ[b] {
                let trow = &pdom[t * words..(t + 1) * words];
                for w in 0..words {
                    v[w] &= trow[w];
                }
            }
            v[b / 64] |= 1 << (b % 64);
            let brow = &mut pdom[b * words..(b + 1) * words];
            if brow != v.as_slice() {
                brow.copy_from_slice(&v);
                changed = true;
            }
        }
    }
    let own = CONSOLE_BRANCHES.get();
    let preds = own.then(|| {
        let mut p = vec![Vec::new(); n];
        for (q, targets) in succ.iter().enumerate() {
            for &t in targets {
                if !p[t].contains(&q) {
                    p[t].push(q);
                }
            }
        }
        p
    });
    let mut regions = Vec::new();
    for (d, e) in st.exits.iter().enumerate() {
        let LaneExit::Branch { when, .. } = *e else {
            continue;
        };
        if !every
            && (st.wide.contains(&d)
                || st
                    .bools
                    .support(when)
                    .iter()
                    .all(|a| matches!(a, Atom::Uniform(v) if uniform_ok(*v))))
        {
            continue;
        }

        let mut seen = vec![false; n];
        let mut stack: Vec<usize> = succ[d].clone();
        let drow = &pdom[d * words..(d + 1) * words];
        while let Some(b) = stack.pop() {
            if seen[b] || !(own && b == d) && drow[b / 64] >> (b % 64) & 1 == 1 {
                continue;
            }
            seen[b] = true;
            stack.extend(succ[b].iter().copied());
        }

        if own && seen[d] {
            let preds = preds.as_ref().expect("precomputed when own is true");
            seen[d] = true;
            let reach = |from: usize, inside: Option<&[bool]>, back: bool| {
                let mut r = vec![false; n];
                let mut stack = vec![from];
                while let Some(b) = stack.pop() {
                    if std::mem::replace(&mut r[b], true) || inside.is_some_and(|i| !i[b]) {
                        continue;
                    }
                    if back {
                        stack.extend(preds[b].iter().copied());
                    } else {
                        stack.extend(succ[b].iter().copied());
                    }
                }
                r
            };
            let LaneExit::Branch {
                taken, not_taken, ..
            } = *e
            else {
                unreachable!()
            };
            let sides = match st.wave_any.get(d).copied().flatten() {
                Some(true) => vec![taken],
                Some(false) => vec![not_taken],
                None => vec![taken, not_taken],
            };
            let before = reach(d, None, true);
            for side in sides {
                if seen[side] && reach(side, Some(&seen), false)[d] {
                    continue;
                }
                let after = reach(side, None, false);
                for b in 0..n {
                    seen[b] |= after[b] && before[b];
                }
            }
        }
        regions.push((d, seen));
    }
    Some(regions)
}


pub(in crate::ShaderIr::Emit) fn own_loop_tests(st: &Structured) -> Option<Vec<bool>> {
    let n = st.exits.len();
    let succ = |b: usize| -> Vec<usize> {
        match st.exits[b] {
            LaneExit::Jump(t) => vec![t],
            LaneExit::Branch {
                taken, not_taken, ..
            } => vec![taken, not_taken],
            LaneExit::End | LaneExit::Indirect => Vec::new(),
        }
    };
    let mut tests = vec![false; n];
    for (d, region) in lane_regions(st)? {
        let next: Vec<usize> = (0..n)
            .filter(|&b| b == d || region[b])
            .flat_map(succ)
            .collect();
        let again = region[d] || next.contains(&d);
        let rejoin = next.iter().any(|&b| b != d && !region[b]);
        tests[d] = again && rejoin;
    }
    Some(tests)
}

