use super::*;

impl WebPair {
    pub(in crate::ShaderIr::IrCore) fn sites(&self) -> impl Iterator<Item = usize> + '_ {
        self.saves
            .iter()
            .chain(&self.restores)
            .flat_map(|&(a, b)| [a, b])
    }

    pub(in crate::ShaderIr::IrCore) fn edits(&self, parks: &[Option<Park>]) -> Vec<(usize, Option<(bool, u8, u8)>)> {
        let code_of = |i: usize| parks[i].map_or(0, |p| p.2);
        let mut edits = Vec::new();
        for &(first, second) in &self.saves {
            edits.push((second, Some((true, self.code, code_of(first)))));
            edits.push((first, None));
        }
        for &(first, second) in &self.restores {
            edits.push((first, Some((true, code_of(first), self.code))));
            edits.push((second, None));
        }
        edits
    }
}


pub(in crate::ShaderIr::IrCore) struct BlockGraph {
    pub(in crate::ShaderIr::IrCore) block_of: Vec<usize>,
    pub(in crate::ShaderIr::IrCore) succ: Vec<Vec<usize>>,
}


impl BlockGraph {
    pub(in crate::ShaderIr::IrCore) fn new(list: &[Gfx10::Instruction], leaders: &[usize], flows: &[Flow]) -> Self {
        let block_of: Vec<usize> = list
            .iter()
            .map(|i| leaders.partition_point(|&l| l <= i.offset) - 1)
            .collect();
        let mut succ = vec![Vec::new(); leaders.len()];
        let block_at = |offset: usize| leaders.binary_search(&offset).ok();
        for (i, flow) in flows.iter().enumerate() {
            let b = block_of[i];
            let fall = block_of.get(i + 1).copied();
            if fall == Some(b) {
                continue;
            }
            match *flow {
                Flow::Next => succ[b].extend(fall),
                Flow::Jump(t) => succ[b].extend(block_at(t)),
                Flow::Branch(t) => {
                    succ[b].extend(block_at(t));
                    succ[b].extend(fall);
                }
                Flow::Stop => {}
            }
        }
        Self { block_of, succ }
    }
}


pub(in crate::ShaderIr::IrCore) fn reach_blocks(graph: &BlockGraph, last_save: &[Option<u64>], entry: u64) -> Vec<u64> {
    let mut reach = vec![0u64; graph.succ.len()];
    reach[0] = entry;
    let mut changed = true;
    while changed {
        changed = false;
        for (b, succ) in graph.succ.iter().enumerate() {
            let out = last_save[b].unwrap_or(reach[b]);
            for &s in succ {
                let seen = reach[s];
                reach[s] |= out;
                changed |= reach[s] != seen;
            }
        }
    }
    reach
}


pub(in crate::ShaderIr::IrCore) fn reaching_saves(
    parks: &[Option<Park>],
    graph: &BlockGraph,
    slot: (u8, u32),
) -> Option<Vec<(usize, Vec<Option<usize>>)>> {
    let here = |i: usize| parks[i].filter(|p| (p.1, p.3) == slot);
    let saves: Vec<usize> = (0..parks.len())
        .filter(|&i| here(i).is_some_and(|p| p.0))
        .collect();
    if saves.len() >= 63 {
        return None;
    }
    let mut last_save: Vec<Option<u64>> = vec![None; graph.succ.len()];
    for (k, &i) in saves.iter().enumerate() {
        last_save[graph.block_of[i]] = Some(1 << k);
    }
    let reach = reach_blocks(graph, &last_save, 1 << saves.len());
    let restores = (0..parks.len()).filter(|&i| here(i).is_some_and(|p| !p.0));
    Some(
        restores
            .map(|r| {
                let b = graph.block_of[r];
                let mut before = saves
                    .iter()
                    .enumerate()
                    .filter(|&(_, &i)| graph.block_of[i] == b && i < r);
                let bits = before.next_back().map_or(reach[b], |(k, _)| 1 << k);
                let defs = (0..=saves.len()).filter(|k| bits >> k & 1 != 0);
                (r, defs.map(|k| saves.get(k).copied()).collect())
            })
            .collect(),
    )
}


pub(in crate::ShaderIr::IrCore) fn root_of(parent: &mut [usize], mut x: usize) -> usize {
    while parent[x] != x {
        parent[x] = parent[parent[x]];
        x = parent[x];
    }
    x
}


pub(in crate::ShaderIr::IrCore) fn site_webs(
    candidates: &[(u8, u32)],
    parks: &[Option<Park>],
    partner: &dyn Fn(usize) -> Option<usize>,
    graph: &BlockGraph,
) -> Vec<WebPair> {
    let mut webs: Vec<WebPair> = Vec::new();
    for &candidate in candidates {
        let claimed: Vec<usize> = webs.iter().flat_map(WebPair::sites).collect();
        let fresh = site_pairs(parks, partner, graph, candidate)
            .into_iter()
            .filter(|web| !web.sites().any(|i| claimed.contains(&i)));
        webs.extend(fresh);
    }
    webs
}


pub(in crate::ShaderIr::IrCore) fn restores_read_their_pair(
    restores: &[(usize, usize)],
    reaching: &[(usize, Vec<Option<usize>>)],
    partner: &dyn Fn(usize) -> Option<usize>,
) -> bool {
    let reads = |i: usize| -> Vec<Option<usize>> {
        let mut saves = reaching
            .iter()
            .find(|r| r.0 == i)
            .map_or_else(Vec::new, |r| r.1.clone());
        saves.sort_unstable();
        saves
    };
    restores.iter().all(|&(first, second)| {
        let mut want: Vec<Option<usize>> =
            reads(first).iter().map(|d| d.and_then(partner)).collect();
        want.sort_unstable();
        want == reads(second)
    })
}


pub(in crate::ShaderIr::IrCore) fn site_pairs(
    parks: &[Option<Park>],
    partner: &dyn Fn(usize) -> Option<usize>,
    graph: &BlockGraph,
    (reg, lane): (u8, u32),
) -> Vec<WebPair> {
    let in_lane = |i: usize, l: u32| parks[i].is_some_and(|p| p.1 == reg && p.3 == l);
    let sites: Vec<usize> = (0..parks.len())
        .filter(|&i| in_lane(i, lane) || in_lane(i, lane + 1))
        .collect();
    let at = |i: usize| sites.binary_search(&i).expect("a site of the lanes");
    let is_save = |i: usize| parks[i].is_some_and(|p| p.0);
    let mut parent: Vec<usize> = (0..sites.len()).collect();
    let mut broken = vec![false; sites.len()];
    let join = |parent: &mut [usize], a: usize, b: usize| {
        let (a, b) = (root_of(parent, at(a)), root_of(parent, at(b)));
        parent[a] = b;
    };
    let mut partners = Vec::new();
    for &i in sites.iter().filter(|&&i| in_lane(i, lane)) {
        match partner(i) {
            Some(j) => {
                join(&mut parent, i, j);
                partners.push(j);
            }
            None => broken[at(i)] = true,
        }
    }
    for &j in sites
        .iter()
        .filter(|&&j| in_lane(j, lane + 1) && !partners.contains(&j))
    {
        broken[at(j)] = true;
    }
    let mut reaching: Vec<(usize, Vec<Option<usize>>)> = Vec::new();
    for l in [lane, lane + 1] {
        let Some(found) = reaching_saves(parks, graph, (reg, l)) else {
            return Vec::new();
        };
        reaching.extend(found);
    }
    for (r, defs) in &reaching {
        for def in defs {
            match def {
                Some(d) => join(&mut parent, *r, *d),
                None => broken[at(*r)] = true,
            }
        }
    }
    let mut components: Vec<usize> = (0..sites.len()).map(|k| root_of(&mut parent, k)).collect();
    components.sort_unstable();
    components.dedup();
    let mut webs = Vec::new();
    for component in components {
        let members: Vec<usize> = sites
            .iter()
            .copied()
            .filter(|&i| root_of(&mut parent, at(i)) == component)
            .collect();
        if members.iter().any(|&i| broken[at(i)]) {
            continue;
        }
        let (saves, restores): (Vec<usize>, Vec<usize>) = members
            .iter()
            .copied()
            .filter(|&i| in_lane(i, lane))
            .partition(|&i| is_save(i));
        let (upper_saves, upper_restores): (Vec<usize>, Vec<usize>) = members
            .iter()
            .copied()
            .filter(|&i| in_lane(i, lane + 1))
            .partition(|&i| is_save(i));
        if saves.is_empty()
            || restores.is_empty()
            || saves.len() != upper_saves.len()
            || restores.len() != upper_restores.len()
        {
            continue;
        }
        let pairs = |sites: &[usize]| -> Vec<(usize, usize)> {
            sites
                .iter()
                .filter_map(|&i| Some((i, partner(i)?)))
                .collect()
        };
        let restores = pairs(&restores);
        if restores_read_their_pair(&restores, &reaching, partner) {
            webs.push(WebPair {
                saves: pairs(&saves),
                restores,
                code: 0,
            });
        }
    }
    webs
}


pub(in crate::ShaderIr::IrCore) fn rename(mut blocks: Vec<Block>, wave64: bool, vgprs: u16) -> Program {
    let order = reverse_postorder(&blocks);
    let (live_in, live_out) = liveness(&blocks, &order);
    let mut values = 0u32;
    let mut new_value = || {
        values += 1;
        Value(values - 1)
    };
    let mut inputs = Vec::new();
    let mut outs: Vec<Vec<(Reg, Value)>> = vec![Vec::new(); blocks.len()];
    let mut current = [NONE; REGS];
    for &b in &order {
        current.fill(NONE);
        let block = &mut blocks[b];
        for reg in members(&live_in[b]) {
            current[index(reg)] = match block.preds[..] {
                [] => {
                    let v = new_value();
                    inputs.push((reg, v));
                    v
                }

                [p] => lookup(&outs[p], reg),
                _ => {
                    let value = new_value();
                    block.phis.push(Phi {
                        reg,
                        value,
                        args: Vec::new(),
                    });
                    value
                }
            };
        }
        for inst in &mut block.insts {
            for (reg, v) in &mut inst.reads {
                *v = current[index(*reg)];
                debug_assert_ne!(*v, NONE, "{reg:?} read at {:#x}", inst.machine.offset);
            }
            for (reg, v) in &mut inst.writes {
                *v = new_value();
                current[index(*reg)] = *v;
            }
        }
        outs[b] = members(&live_out[b])
            .map(|reg| (reg, current[index(reg)]))
            .collect();
    }
    for block in &mut blocks {
        for phi in &mut block.phis {
            phi.args = block
                .preds
                .iter()
                .map(|&p| lookup(&outs[p], phi.reg))
                .collect();
            debug_assert!(!phi.args.contains(&NONE), "{phi:?}");
        }
    }
    remove_trivial_phis(&mut blocks, values);
    Program {
        wave64,
        vgprs,
        blocks,
        inputs,
    }
}


#[allow(dead_code)]
pub(crate) fn rebuilt(
    p: &Program,
    edit: impl FnOnce(&mut Vec<Block>) -> Result<(), &'static str>,
) -> Result<Program, ShaderError> {
    let mut blocks = p.blocks.clone();
    for block in &mut blocks {
        block.phis.clear();
    }
    edit(&mut blocks).map_err(|what| ShaderError::Unsupported { offset: 0, what })?;
    link(&mut blocks);
    split_irreducible(&mut blocks)?;
    Ok(rename(blocks, p.wave64, p.vgprs))
}


#[allow(dead_code)]
pub(crate) fn inst_of(
    machine: Instruction,
    wave64: bool,
    vgprs: u16,
) -> Result<Option<Inst>, ShaderError> {
    let lanes = 1 + u8::from(wave64);
    let name = machine.name().ok_or(ShaderError::Unsupported {
        offset: machine.offset,
        what: "unknown opcode",
    })?;
    let fields = machine.fields(wave64);
    let Some((mut reads, writes)) = effects(&machine, &fields, name, lanes, vgprs)? else {
        return Ok(None);
    };
    for w in writes.iter().filter(|w| matches!(w, Reg::V(_))) {
        if !reads.contains(w) {
            reads.push(*w);
        }
    }
    let unset = |regs: Vec<Reg>| regs.into_iter().map(|r| (r, NONE)).collect();
    Ok(Some(Inst {
        machine,
        fields,
        name,
        reads: unset(reads),
        writes: unset(writes),
    }))
}


pub(crate) fn thread_edges(
    p: &Program,
    edges: &[(usize, usize, usize)],
) -> Result<Program, ShaderError> {
    let mut blocks = p.blocks.clone();
    for block in &mut blocks {
        block.phis.clear();
    }
    for &(pred, join, dest) in edges {
        let mut copy = blocks[join].clone();
        copy.exit = Exit::Jump(dest);
        let target = blocks.len();
        match &mut blocks[pred].exit {
            Exit::Jump(t) => *t = target,
            Exit::Branch { taken, not_taken } => {
                if *taken == join {
                    *taken = target;
                }
                if *not_taken == join {
                    *not_taken = target;
                }
            }
            _ => unreachable!("threading an incoming edge"),
        }
        blocks.push(copy);
    }
    link(&mut blocks);
    split_irreducible(&mut blocks)?;
    Ok(rename(blocks, p.wave64, p.vgprs))
}


pub(crate) fn without_early_outs(p: &Program) -> Option<Program> {
    let which = (0..p.blocks.len())
        .filter_map(|b| Some((b, early_out_continuation(p, b)?)))
        .collect();
    strip(p, which)
}


pub(in crate::ShaderIr::IrCore) fn strip(p: &Program, mut which: Vec<(usize, usize)>) -> Option<Program> {
    loop {
        if which.is_empty() {
            return None;
        }
        let mut blocks = p.blocks.clone();
        for &(b, next) in &which {
            leave_out(p, &mut blocks, b, next);
        }
        for block in &mut blocks {
            block.phis.clear();
        }
        link(&mut blocks);
        split_irreducible(&mut blocks).ok()?;
        let stripped = rename(blocks, p.wave64, p.vgprs);
        if !gone_on() {
            return Some(stripped);
        }
        let bad = unfit(&stripped);
        if bad.is_empty() {
            return Some(stripped);
        }
        let mark = |b: usize| p.blocks[b].insts.last().map(|i| i.machine.offset);
        let before = which.len();
        which.retain(|&(b, _)| mark(b).is_none_or(|m| !bad.contains(&m)));
        if which.len() == before {
            return None;
        }
    }
}


pub(in crate::ShaderIr::IrCore) fn leave_out(p: &Program, blocks: &mut [Block], b: usize, next: usize) {
    blocks[b].exit = Exit::Jump(next);
    if !gone_on() || !is_mark(p, b) {
        blocks[b].insts.pop();
    }
    if let Exit::Branch { taken, not_taken } = p.blocks[b].exit
        && next == taken
        && p.blocks[not_taken].preds == [b]
    {
        blocks[not_taken].insts.clear();
        blocks[not_taken].exit = Exit::End;
    }
}


pub(crate) fn gone_on() -> bool {
    GONE.get()
}


pub(crate) fn with_gone<R>(on: bool, f: impl FnOnce() -> R) -> R {
    let before = GONE.replace(on);
    let r = f();
    GONE.set(before);
    r
}


pub(crate) fn stall_guard_off() -> bool {
    STALL_GUARD_OFF.get()
}


pub(crate) fn with_stall_guard_off<R>(f: impl FnOnce() -> R) -> R {
    struct Guard(bool);
    impl Drop for Guard {
        fn drop(&mut self) {
            STALL_GUARD_OFF.set(self.0);
        }
    }
    let _guard = Guard(STALL_GUARD_OFF.replace(true));
    f()
}


pub(in crate::ShaderIr::IrCore) fn loops(blocks: &[Block]) -> Vec<(usize, Vec<bool>)> {
    let n = blocks.len();
    let order = reverse_postorder(blocks);
    let mut index = vec![usize::MAX; n];
    for (i, &b) in order.iter().enumerate() {
        index[b] = i;
    }
    let mut out: Vec<(usize, Vec<bool>)> = Vec::new();
    for &q in &order {
        for h in blocks[q].exit.successors() {
            if index[h] > index[q] {
                continue;
            }
            let k = match out.iter().position(|l| l.0 == h) {
                Some(k) => k,
                None => {
                    let mut body = vec![false; n];
                    body[h] = true;
                    out.push((h, body));
                    out.len() - 1
                }
            };
            let body = &mut out[k].1;
            let mut stack = vec![q];
            while let Some(x) = stack.pop() {
                if body[x] || index[x] == usize::MAX {
                    continue;
                }
                body[x] = true;
                stack.extend(blocks[x].preds.iter().copied());
            }
        }
    }
    out
}


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Way {
    pub to: usize,

    pub header: usize,

    pub against: bool,
}

