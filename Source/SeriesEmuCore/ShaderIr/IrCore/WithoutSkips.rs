use super::*;

pub(crate) fn ways(p: &Program) -> Vec<Option<Way>> {
    let n = p.blocks.len();
    let all = loops(&p.blocks);
    let order = reverse_postorder(&p.blocks);
    let mut index = vec![usize::MAX; n];
    for (i, &b) in order.iter().enumerate() {
        index[b] = i;
    }
    let size = |l: &(usize, Vec<bool>)| l.1.iter().filter(|&&x| x).count();

    let inner: Vec<Option<usize>> = (0..n)
        .map(|b| {
            (0..all.len())
                .filter(|&l| all[l].1[b])
                .min_by_key(|&l| size(&all[l]))
        })
        .collect();
    const NEVER: usize = usize::MAX;
    let mut out = vec![None; n];
    for (l, (header, body)) in all.iter().enumerate() {
        let mut far = vec![NEVER; n];
        let step = |far: &[usize], from: usize, to: usize| {
            if !body[to] {
                0
            } else if index[to] <= index[from] {
                NEVER
            } else {
                far[to]
            }
        };
        for &b in order.iter().rev().filter(|&&b| body[b]) {
            let nearest = p.blocks[b]
                .exit
                .successors()
                .into_iter()
                .map(|t| step(&far, b, t))
                .min();
            far[b] = nearest.map_or(NEVER, |d| d.saturating_add(1));
        }
        for b in (0..n).filter(|&b| inner[b] == Some(l)) {
            let Exit::Branch { taken, not_taken } = p.blocks[b].exit else {
                continue;
            };
            let (t, f) = (step(&far, b, taken), step(&far, b, not_taken));
            let way = |to: usize, against: bool| {
                Some(Way {
                    to,
                    header: *header,
                    against,
                })
            };

            let masked = match p.blocks[b].insts.last().map(Inst::name) {
                Some("s_cbranch_execz" | "s_cbranch_vccz") => Some((taken, t, not_taken, f)),
                Some("s_cbranch_execnz" | "s_cbranch_vccnz") => Some((not_taken, f, taken, t)),
                _ => None,
            };
            out[b] = match masked {
                Some((own, d, _, _)) if d != NEVER => way(own, false),
                Some((_, _, other, d)) if d != NEVER => way(other, true),
                Some(_) => None,
                None => match t.cmp(&f) {
                    std::cmp::Ordering::Less => way(taken, false),
                    std::cmp::Ordering::Greater => way(not_taken, false),
                    std::cmp::Ordering::Equal => None,
                },
            };
        }
    }
    out
}


pub(in crate::ShaderIr::IrCore) fn unfit(p: &Program) -> Vec<usize> {
    let n = p.blocks.len();
    let sites = left(p);
    if sites.is_empty() {
        return Vec::new();
    }
    let order = reverse_postorder(&p.blocks);
    let mut index = vec![usize::MAX; n];
    for (i, &b) in order.iter().enumerate() {
        index[b] = i;
    }
    let idom = idoms(&p.blocks, &order, &index);
    let ways = ways(p);
    let mut bad = Vec::new();
    for site in &sites {
        let behind = (0..n).filter(|&x| site.region[x]).all(|mut x| {
            loop {
                if x == site.block {
                    return true;
                }
                if idom[x] == x || idom[x] == usize::MAX {
                    return false;
                }
                x = idom[x];
            }
        });

        let next = |x: usize| -> Vec<usize> {
            let all = match ways[x] {
                Some(w) if site.region[w.header] => Succs {
                    to: [w.to, 0],
                    len: 1,
                },
                _ => p.blocks[x].exit.successors(),
            };
            all.into_iter().filter(|&t| site.region[t]).collect()
        };

        let mut state = vec![0u8; n];
        let mut round = false;
        for start in (0..n).filter(|&x| site.region[x]) {
            if state[start] != 0 {
                continue;
            }
            let mut stack = vec![(start, 0usize)];
            state[start] = 1;
            while let Some(top) = stack.last_mut() {
                let (x, k) = *top;
                top.1 += 1;
                match next(x).get(k) {
                    Some(&t) if state[t] == 1 => round = true,
                    Some(&t) if state[t] == 0 => {
                        state[t] = 1;
                        stack.push((t, 0));
                    }
                    Some(_) => {}
                    None => {
                        state[x] = 2;
                        stack.pop();
                    }
                }
            }
        }
        if (!behind || round)
            && let Some(mark) = p.blocks[site.block].insts.last()
        {
            bad.push(mark.machine.offset);
        }
    }
    bad
}


pub(in crate::ShaderIr::IrCore) fn is_mark(p: &Program, b: usize) -> bool {
    p.blocks[b]
        .insts
        .last()
        .is_some_and(|i| i.name() == "s_cbranch_execz")
}


pub(in crate::ShaderIr::IrCore) fn ends_program(p: &Program, b: usize) -> bool {
    p.blocks[b].exit == Exit::End
        && p.blocks[b]
            .insts
            .iter()
            .all(|i| matches!(i.fields, crate::ShaderIr::Gfx10::Fields::Sopp { .. }))
}


pub(in crate::ShaderIr::IrCore) fn far_jump_to_end(p: &Program, b: usize) -> bool {
    let block = &p.blocks[b];
    matches!(block.exit, Exit::Jump(target) if ends_program(p, target))
        && block.insts.iter().all(|i| {
            matches!(
                i.name(),
                "s_getpc_b64" | "s_add_u32" | "s_addc_u32" | "s_setpc_b64"
            )
        })
}


pub(in crate::ShaderIr::IrCore) fn early_out_continuation(p: &Program, b: usize) -> Option<usize> {
    let Exit::Branch { taken, not_taken } = p.blocks[b].exit else {
        return None;
    };
    match p.blocks[b].insts.last()?.name() {
        "s_cbranch_execz" if ends_program(p, taken) => Some(not_taken),
        "s_cbranch_execnz" if far_jump_to_end(p, not_taken) => Some(taken),
        _ => None,
    }
}


pub(crate) fn without_skips(p: &Program, deep: bool) -> Option<Program> {
    let n = p.blocks.len();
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

    let mut copy: FxMap<Value, Value> = FxMap::default();

    let mut live: Vec<bool> = vec![false; max_val];
    let idle = |inst: &Inst, live: &[bool]| {
        let name = inst.name();
        matches!(inst.fields, crate::ShaderIr::Gfx10::Fields::Sop { .. })
            && !(name.starts_with("s_setpc")
                || name.starts_with("s_swappc")
                || name.starts_with("s_call")
                || name.starts_with("s_rfe")
                || name.starts_with("s_movrel")
                || name.starts_with("s_subvector"))
            && inst.writes.iter().all(|w| !live[w.1.0 as usize])
    };
    for block in &p.blocks {
        for inst in &block.insts {
            if matches!(inst.name(), "s_mov_b32" | "s_mov_b64")
                && inst.reads.len() == inst.writes.len()
                && inst
                    .reads
                    .iter()
                    .chain(&inst.writes)
                    .all(|r| matches!(r.0, Reg::S(_)))
            {
                copy.extend(inst.writes.iter().zip(&inst.reads).map(|(w, r)| (w.1, r.1)));
            }
        }
    }
    let mut changed = true;
    while changed {
        changed = false;
        for block in &p.blocks {
            for inst in &block.insts {
                if !idle(inst, &live) {
                    for r in &inst.reads {
                        let idx = r.1.0 as usize;
                        if idx < live.len() && !live[idx] {
                            live[idx] = true;
                            changed = true;
                        }
                    }
                }
            }
            for phi in &block.phis {
                if live[phi.value.0 as usize] {
                    for &a in &phi.args {
                        let idx = a.0 as usize;
                        if idx < live.len() && !live[idx] {
                            live[idx] = true;
                            changed = true;
                        }
                    }
                }
            }
        }
    }
    if deep {
        copy_through_phis(p, &mut copy);
    }
    let root = |v: Value| if deep { follow(&copy, v) } else { v };

    let stalls = |b: usize, target: usize, first: usize, inside: &[bool]| -> bool {
        use std::collections::{BTreeMap, BTreeSet};
        type Facts = (BTreeSet<Value>, BTreeMap<Value, bool>);
        type State = (usize, usize, Facts);
        let exec = |r: &(Reg, Value)| matches!(r.0, Reg::S(c) if c == EXEC || c == EXEC + 1);
        let empty_mask = |inst: &Inst, facts: &Facts, low: u8| {
            let mut dwords = inst
                .reads
                .iter()
                .filter(|r| matches!(r.0, Reg::S(c) if c == low || c == low + 1))
                .peekable();
            dwords.peek().is_some() && dwords.all(|r| facts.0.contains(&r.1))
        };
        let Some(branch) = p.blocks[b].insts.last() else {
            return false;
        };
        let mut facts: Facts = Default::default();
        facts
            .0
            .extend(branch.reads.iter().filter(|r| exec(r)).map(|r| r.1));
        if facts.0.is_empty() {
            return false;
        }
        let step = |(x, from, mut facts): State| -> (bool, Vec<State>) {
            let block = &p.blocks[x];
            let at = block.preds.iter().position(|&q| q == from);
            let merged: Vec<(Value, bool, Option<bool>)> = block
                .phis
                .iter()
                .map(|phi| match at.and_then(|at| phi.args.get(at)) {
                    Some(a) => (phi.value, facts.0.contains(a), facts.1.get(a).copied()),
                    None => (phi.value, false, None),
                })
                .collect();
            let set = |facts: &mut Facts, v: Value, empty: bool, scc: Option<bool>| {
                if empty {
                    facts.0.insert(v);
                } else {
                    facts.0.remove(&v);
                }
                match scc {
                    Some(s) => {
                        facts.1.insert(v, s);
                    }
                    None => {
                        facts.1.remove(&v);
                    }
                }
            };
            for (v, empty, scc) in merged {
                set(&mut facts, v, empty, scc);
            }
            for inst in &block.insts {
                let name = inst.name();
                let none = empty_mask(inst, &facts, EXEC);
                let mut empty = vec![false; inst.writes.len()];
                let mut scc = None;
                if matches!(name, "s_mov_b32" | "s_mov_b64")
                    && inst.reads.len() == inst.writes.len()
                    && inst
                        .reads
                        .iter()
                        .chain(&inst.writes)
                        .all(|r| matches!(r.0, Reg::S(_)))
                {
                    for (e, r) in empty.iter_mut().zip(&inst.reads) {
                        *e = facts.0.contains(&r.1);
                    }
                } else if none && name.contains("saveexec") {
                    let narrows =
                        name.starts_with("s_and_saveexec") || name.starts_with("s_andn1_saveexec");
                    for (e, w) in empty.iter_mut().zip(&inst.writes) {
                        *e = match w.0 {
                            Reg::S(_) if exec(w) => narrows,
                            Reg::S(_) => true,
                            _ => false,
                        };
                    }
                    scc = narrows.then_some(false);
                } else if none && name.starts_with("v_cmp") {
                    empty.fill(true);
                }
                for (e, w) in empty.into_iter().zip(&inst.writes) {
                    set(&mut facts, w.1, e, if w.0 == Reg::Scc { scc } else { None });
                }
            }
            let on = |t: usize, facts: Facts| (t != target && inside[t]).then_some((t, x, facts));
            match block.exit {
                Exit::Jump(t) => (true, on(t, facts).into_iter().collect()),
                Exit::Branch { taken, not_taken } => {
                    let decided = block.insts.last().and_then(|last| match last.name() {
                        "s_cbranch_execz" => empty_mask(last, &facts, EXEC).then_some(taken),
                        "s_cbranch_execnz" => empty_mask(last, &facts, EXEC).then_some(not_taken),
                        "s_cbranch_vccz" => empty_mask(last, &facts, VCC).then_some(taken),
                        "s_cbranch_vccnz" => empty_mask(last, &facts, VCC).then_some(not_taken),
                        name @ ("s_cbranch_scc0" | "s_cbranch_scc1") => {
                            last.read(Reg::Scc).and_then(|v| facts.1.get(&v)).map(|&s| {
                                if s == (name == "s_cbranch_scc1") {
                                    taken
                                } else {
                                    not_taken
                                }
                            })
                        }
                        _ => None,
                    });
                    match decided {
                        Some(t) => (true, on(t, facts).into_iter().collect()),
                        None => (
                            false,
                            on(taken, facts.clone())
                                .into_iter()
                                .chain(on(not_taken, facts))
                                .collect(),
                        ),
                    }
                }
                Exit::End | Exit::Indirect => (false, Vec::new()),
            }
        };
        let decided_cycle = |start: State| -> bool {
            let mut seen: FxSet<State> = FxSet::default();
            let mut work = vec![start];
            let mut budget = 20_000u32;
            while let Some(start) = work.pop() {
                if !seen.insert(start.clone()) {
                    continue;
                }
                let mut chain: FxSet<State> = FxSet::default();
                chain.insert(start.clone());
                let mut at = start;
                loop {
                    budget -= 1;
                    if budget == 0 {
                        return false;
                    }
                    let (decided, next) = step(at);
                    if !decided {
                        work.extend(next);
                        break;
                    }
                    let Some(next) = next.into_iter().next() else {
                        break;
                    };
                    if chain.contains(&next) {
                        return true;
                    }
                    if !seen.insert(next.clone()) {
                        break;
                    }
                    chain.insert(next.clone());
                    at = next;
                }
            }
            false
        };
        let any_cycle = |start: State| -> bool {
            let mut visiting: FxSet<State> = FxSet::default();
            let mut finished: FxSet<State> = FxSet::default();
            let mut work = vec![(false, start)];
            let mut budget = 20_000u32;
            while let Some((leaving, state)) = work.pop() {
                if leaving {
                    visiting.remove(&state);
                    finished.insert(state);
                    continue;
                }
                if finished.contains(&state) {
                    continue;
                }
                if budget == 0 || !visiting.insert(state.clone()) {
                    return true;
                }
                budget -= 1;
                let (_, next) = step(state.clone());
                work.push((true, state));
                work.extend(next.into_iter().map(|s| (false, s)));
            }
            false
        };
        let reads_lanes = (0..n).filter(|&x| inside[x]).any(|x| {
            p.blocks[x].insts.iter().any(|i| {
                i.name().starts_with("v_readfirstlane") || i.name().starts_with("v_readlane")
            })
        });
        let start: State = (first, b, facts);
        decided_cycle(start.clone()) || (!stall_guard_off() && reads_lanes && any_cycle(start))
    };

    let skipped = |b: usize, target: usize, first: usize| -> Option<Vec<bool>> {
        let mut inside = vec![false; n];
        let mut stack = vec![first];
        while let Some(x) = stack.pop() {
            if x == target || inside[x] {
                continue;
            }
            if x == b {
                return None;
            }
            inside[x] = true;
            match p.blocks[x].exit {
                Exit::End | Exit::Indirect => return None,
                exit => stack.extend(exit.successors()),
            }
        }

        for x in (0..n).filter(|&x| inside[x]) {
            if p.blocks[x].preds.iter().any(|&q| q != b && !inside[q]) {
                return None;
            }
        }

        let join = &p.blocks[target];
        for phi in &join.phis {
            let scalar = match phi.reg {
                Reg::S(c) => c != 126 && c != 127,
                Reg::Scc => true,
                Reg::V(_) => false,
            };

            if !scalar || deep && !live[phi.value.0 as usize] {
                continue;
            }
            let before: Vec<Value> = join
                .preds
                .iter()
                .zip(&phi.args)
                .filter(|(q, _)| **q == b)
                .map(|(_, a)| root(*a))
                .collect();
            let within = join
                .preds
                .iter()
                .zip(&phi.args)
                .filter(|(q, _)| inside[**q])
                .map(|(_, a)| root(*a));
            if within.into_iter().any(|a| !before.contains(&a)) {
                return None;
            }
        }

        if !deep && join.preds.iter().any(|&q| q != b && !inside[q]) {
            return None;
        }
        if stalls(b, target, first, &inside) {
            return None;
        }
        Some(inside)
    };
    let which = (0..n)
        .filter_map(|b| {
            let Exit::Branch { taken, not_taken } = p.blocks[b].exit else {
                return None;
            };
            let skip = || is_mark(p, b) && skipped(b, taken, not_taken).is_some();
            let next = early_out_continuation(p, b).or_else(|| skip().then_some(not_taken))?;
            Some((b, next))
        })
        .collect();
    strip(p, which)
}


pub(crate) fn sink_wave_skips(p: &Program) -> Option<Program> {
    let n = p.blocks.len();
    let is_pure_wave_block = |b: usize| -> bool {
        let mut has_wave = false;
        for inst in &p.blocks[b].insts {
            let name = inst.name();
            let pure = match &inst.fields {
                Fields::Valu(v) => {
                    if v.dpp.is_some()
                        || matches!(name, "v_readlane_b32" | "v_readfirstlane_b32")
                        || name.starts_with("v_permlane")
                    {
                        has_wave = true;
                    }
                    true
                }
                Fields::Sop { .. } => {
                    if name.starts_with("s_setpc")
                        || name.starts_with("s_swappc")
                        || name.starts_with("s_call")
                        || name.starts_with("s_rfe")
                        || name.starts_with("s_sendmsg")
                        || name.starts_with("s_trap")
                        || name.starts_with("s_endpgm")
                    {
                        return false;
                    }
                    if name.starts_with("s_bcnt1_") || name.starts_with("s_ff1_") {
                        has_wave = true;
                    }
                    true
                }
                _ => false,
            };
            if !pure {
                return false;
            }
        }
        has_wave
    };

    let mut plan: Vec<(usize, usize, usize, bool)> = Vec::new();
    let mut touched = vec![false; n];
    for b in 0..n {
        if touched[b] {
            continue;
        }
        let Exit::Branch { taken, not_taken } = p.blocks[b].exit else {
            continue;
        };
        if taken == not_taken {
            continue;
        }
        let Some(last) = p.blocks[b].insts.last() else {
            continue;
        };
        if !matches!(last.name(), "s_cbranch_scc0" | "s_cbranch_scc1")
            || last.read(Reg::Scc).is_none()
        {
            continue;
        }
        let cand = [
            (not_taken, taken, false),
            (taken, not_taken, true),
        ]
        .into_iter()
        .find(|&(body, join, _)| {
            body != b
                && body != join
                && !touched[body]
                && !touched[join]
                && p.blocks[body].preds.as_slice() == [b]
                && p.blocks[body].phis.is_empty()
                && p.blocks[body].exit == Exit::Jump(join)
                && p.blocks[join].preds.iter().filter(|&&q| q == b).count() == 1
                && is_pure_wave_block(body)
        });
        if let Some((body, join, body_is_taken)) = cand {
            touched[b] = true;
            touched[body] = true;
            touched[join] = true;
            plan.push((b, body, join, body_is_taken));
        }
    }
    if plan.is_empty() {
        return None;
    }

    let mut out = p.clone();
    for (b, body, join, body_is_taken) in plan {
        let stub = out.blocks.len();
        let branch = out.blocks[b].insts.pop().expect("checked s_cbranch_scc*");
        out.blocks[b].exit = Exit::Jump(body);
        out.blocks[body].insts.push(branch);
        out.blocks[body].exit = if body_is_taken {
            Exit::Branch {
                taken: join,
                not_taken: stub,
            }
        } else {
            Exit::Branch {
                taken: stub,
                not_taken: join,
            }
        };
        let join_offset = out.blocks[join].offset;
        out.blocks.push(Block {
            offset: join_offset,
            preds: vec![body],
            phis: Vec::new(),
            insts: Vec::new(),
            exit: Exit::Jump(join),
        });
        for pred in &mut out.blocks[join].preds {
            if *pred == b {
                *pred = stub;
                break;
            }
        }
    }
    Some(out)
}


pub(in crate::ShaderIr::IrCore) fn follow(copy: &FxMap<Value, Value>, mut v: Value) -> Value {
    while let Some(&c) = copy.get(&v) {
        v = c;
    }
    v
}


pub(in crate::ShaderIr::IrCore) fn single_source(copy: &FxMap<Value, Value>, phi: &Phi) -> Option<Value> {
    let mut one = None;
    for x in phi
        .args
        .iter()
        .map(|&a| follow(copy, a))
        .filter(|&x| x != phi.value)
    {
        if *one.get_or_insert(x) != x {
            return None;
        }
    }
    one
}

