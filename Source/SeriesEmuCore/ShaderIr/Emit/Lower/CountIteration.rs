use super::*;

impl<'a> Lower<'a> {
pub(in crate::ShaderIr::Emit::Lower) fn count_iteration(&mut self, to: usize, p: u8) -> V {
        let c = self.cur;
        let (phi, _) = self.counters[&to];
        let one = self.s.m.i32(1);
        let next = self.s.m.bin(c, Bin::Add, phi, one);

        let limit = match super::super::loop_limit() {
            LOOP_LIMIT if self.s.pixel => 1 << 9,
            LOOP_LIMIT if self.s.mesh.is_some() || self.s.threads.is_none() => 1 << 8,
            LOOP_LIMIT => 1 << 12,
            named => named,
        };
        let limit = self.s.m.i32(limit);
        let over = self.s.m.cmp(c, p, next, limit);
        if super::super::loop_report() {
            let stop = if p == Pred::IUGE {
                over
            } else {
                self.s.m.cmp(c, Pred::IUGE, next, limit)
            };
            let at = self.begin_guarded(Some(stop));
            let offset = self.x.p.blocks[to].offset as u32;
            self.s
                .report_loop(self.cur, super::super::ByHash::current_hash(), offset);
            self.end_guarded(at, &[]);
        }
        self.counters
            .get_mut(&to)
            .expect("header")
            .1
            .push((next, self.cur));
        over
    }

    pub(in crate::ShaderIr::Emit::Lower) fn abort_block(&mut self) -> usize {
        if let Some(a) = self.abort {
            return a;
        }
        let a = self.s.m.new_block();
        if self.s.pixel {
            let t = self.s.m.bool(true);
            self.s
                .op(a, "discard", Attr::NoUnwind, self.s.t.void, 82, &[t]);
        }
        self.s.m.terminate(a, Term::Ret);
        self.abort = Some(a);
        a
    }

    pub(in crate::ShaderIr::Emit::Lower) fn edge(&mut self, from: usize, to: usize) -> usize {
        let target = self.block[to].expect("reachable");
        let preds = self.x.p.blocks[to]
            .preds
            .iter()
            .filter(|&&q| self.block[q].is_some())
            .count();

        if preds < 2 || self.rpo[to] <= self.rpo[from] {
            return target;
        }
        let e = self.s.m.new_block();
        self.s.m.terminate(e, Term::Br(target));
        self.edges.insert((from, to), e);
        e
    }

    pub(in crate::ShaderIr::Emit::Lower) fn is_rq_back_edge(&self, b: usize, q: usize) -> bool {
        self.rq
            .by_header
            .get(&b)
            .is_some_and(|&qidx| self.rq.query_list[qidx].loop_blocks.contains(&q))
    }

    pub(in crate::ShaderIr::Emit::Lower) fn live_edges(&self) -> FxSet<(Value, usize)> {
        const MAX_KNOWN: usize = 4;
        const MAX_ALIAS: usize = 4;
        const MAX_STATES_PER_PHI: usize = 16;
        let (p, st) = (self.x.p, self.x.st);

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
                Operand::Scalar { code: NULL, .. } => Some(0),
                _ => None,
            }
        };
        let mut const_vals: FxMap<Value, u32> = FxMap::default();
        let mut copies: HashMap<Value, Value> = HashMap::new();
        let mut def_inst: FxMap<Value, (usize, usize)> = FxMap::default();
        for (b, block) in p.blocks.iter().enumerate() {
            for (i, inst) in block.insts.iter().enumerate() {
                for &(r, w) in &inst.writes {
                    if matches!(r, Reg::Scc | Reg::S(_)) {
                        def_inst.insert(w, (b, i));
                    }
                }
                if st.guards[b][i].is_some() {
                    continue;
                }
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
                        if let (Some(w), Some(op)) = (inst.write(Reg::S(*dc)), src.first()) {
                            if let Some(k) = imm_of(op) {
                                const_vals.insert(w, k);
                            } else if let Operand::Scalar { code: sc, .. } = *op
                                && sc != NULL
                                && let Some(rv) = inst.read(Reg::S(sc))
                            {
                                copies.insert(w, rv);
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
                            const_vals.insert(w, i32::from(*im as i16) as u32);
                        }
                    }
                    ("v_mov_b32", Fields::Valu(v)) if plain_valu(v) => {
                        if let (Some(Operand::Vector { reg: dr, dwords: 1 }), Some(op)) =
                            (v.dst, v.src.first())
                            && let Some(w) = inst.write(Reg::V(dr))
                        {
                            if let Some(k) = imm_of(op) {
                                const_vals.insert(w, k);
                            } else if let Operand::Scalar { code: sc, .. } = *op
                                && sc != NULL
                                && let Some(rv) = inst.read(Reg::S(sc))
                            {
                                copies.insert(w, rv);
                            } else if let Operand::Vector { reg: sr, dwords: 1 } = *op
                                && let Some(rv) = inst.read(Reg::V(sr))
                            {
                                copies.insert(w, rv);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }

        for _ in 0..2 {
            let mut add = Vec::new();
            for (&dst, &src) in &copies {
                if !const_vals.contains_key(&dst)
                    && let Some(&k) = const_vals.get(&src)
                {
                    add.push((dst, k));
                }
            }
            if add.is_empty() {
                break;
            }
            const_vals.extend(add);
        }

        let resolve_val =
            |mut val: Value, b: usize, n: usize, alias: &[(Value, Value)]| -> Option<u32> {
                for _ in 0..4 {
                    if let Some(&(_, next)) = alias.iter().find(|&&(o, _)| o == val) {
                        val = next;
                    } else if let Some(&src) = copies.get(&val) {
                        val = src;
                    } else {
                        break;
                    }
                }
                if let Some(&(pb, pi)) = self.phi_at.get(&val)
                    && pb == b
                {
                    val = p.blocks[b].phis[pi].args[n];
                    for _ in 0..4 {
                        if let Some(&src) = copies.get(&val) {
                            val = src;
                        } else {
                            break;
                        }
                    }
                }
                const_vals.get(&val).copied()
            };

        let eval_atom = |atom: Atom,
                         b: usize,
                         n: usize,
                         alias: &[(Value, Value)]|
         -> Option<bool> {
            let (v, is_lane) = match atom {
                Atom::Uniform(v) => (v, false),
                Atom::Lane(v) => (v, true),
                _ => return None,
            };
            let &(db, di) = def_inst.get(&v)?;
            let inst = &p.blocks[db].insts[di];
            let op_val = |op: &Operand| -> Option<u32> {
                if let Some(k) = imm_of(op) {
                    return Some(k);
                }
                let rv = match *op {
                    Operand::Scalar { code, .. } if code != NULL => inst.read(Reg::S(code))?,
                    Operand::Vector { reg, dwords: 1 } => inst.read(Reg::V(reg))?,
                    _ => return None,
                };
                resolve_val(rv, b, n, alias)
            };
            let name = inst.name();
            if !is_lane {
                if inst.write(Reg::Scc) != Some(v) {
                    return None;
                }
                let Fields::Sop { src, imm, .. } = &inst.fields else {
                    return None;
                };
                let cmp = match name {
                    "s_cmp_eq_u32" | "s_cmp_eq_i32" => {
                        op_val(src.first()?)? == op_val(src.get(1)?)?
                    }
                    "s_cmp_lg_u32" | "s_cmp_lg_i32" => {
                        op_val(src.first()?)? != op_val(src.get(1)?)?
                    }
                    "s_cmp_gt_u32" => op_val(src.first()?)? > op_val(src.get(1)?)?,
                    "s_cmp_ge_u32" => op_val(src.first()?)? >= op_val(src.get(1)?)?,
                    "s_cmp_lt_u32" => op_val(src.first()?)? < op_val(src.get(1)?)?,
                    "s_cmp_le_u32" => op_val(src.first()?)? <= op_val(src.get(1)?)?,
                    "s_cmp_gt_i32" => {
                        (op_val(src.first()?)? as i32) > (op_val(src.get(1)?)? as i32)
                    }
                    "s_cmp_ge_i32" => {
                        (op_val(src.first()?)? as i32) >= (op_val(src.get(1)?)? as i32)
                    }
                    "s_cmp_lt_i32" => {
                        (op_val(src.first()?)? as i32) < (op_val(src.get(1)?)? as i32)
                    }
                    "s_cmp_le_i32" => {
                        (op_val(src.first()?)? as i32) <= (op_val(src.get(1)?)? as i32)
                    }
                    "s_cmpk_eq_i32" => (op_val(src.first()?)? as i32) == i32::from((*imm)? as i16),
                    "s_cmpk_lg_i32" => (op_val(src.first()?)? as i32) != i32::from((*imm)? as i16),
                    "s_cmpk_gt_i32" => (op_val(src.first()?)? as i32) > i32::from((*imm)? as i16),
                    "s_cmpk_ge_i32" => (op_val(src.first()?)? as i32) >= i32::from((*imm)? as i16),
                    "s_cmpk_lt_i32" => (op_val(src.first()?)? as i32) < i32::from((*imm)? as i16),
                    "s_cmpk_le_i32" => (op_val(src.first()?)? as i32) <= i32::from((*imm)? as i16),
                    "s_cmpk_eq_u32" => op_val(src.first()?)? == u32::from((*imm)?),
                    "s_cmpk_lg_u32" => op_val(src.first()?)? != u32::from((*imm)?),
                    "s_cmpk_gt_u32" => op_val(src.first()?)? > u32::from((*imm)?),
                    "s_cmpk_ge_u32" => op_val(src.first()?)? >= u32::from((*imm)?),
                    "s_cmpk_lt_u32" => op_val(src.first()?)? < u32::from((*imm)?),
                    "s_cmpk_le_u32" => op_val(src.first()?)? <= u32::from((*imm)?),
                    "s_bitcmp0_b32" => {
                        (op_val(src.first()?)? >> (op_val(src.get(1)?)? & 31)) & 1 == 0
                    }
                    "s_bitcmp1_b32" => {
                        (op_val(src.first()?)? >> (op_val(src.get(1)?)? & 31)) & 1 != 0
                    }
                    "s_and_b32" => (op_val(src.first()?)? & op_val(src.get(1)?)?) != 0,
                    "s_or_b32" => (op_val(src.first()?)? | op_val(src.get(1)?)?) != 0,
                    "s_xor_b32" => (op_val(src.first()?)? ^ op_val(src.get(1)?)?) != 0,
                    _ => return None,
                };
                Some(cmp)
            } else {
                let Fields::Valu(fv) = &inst.fields else {
                    return None;
                };
                if !plain_valu(fv) {
                    return None;
                }
                let (a, c) = (op_val(fv.src.first()?)?, op_val(fv.src.get(1)?)?);
                let cmp = match name {
                    "v_cmp_eq_u32" | "v_cmp_eq_i32" | "v_cmpx_eq_u32" | "v_cmpx_eq_i32" => a == c,
                    "v_cmp_ne_u32" | "v_cmp_ne_i32" | "v_cmpx_ne_u32" | "v_cmpx_ne_i32" => a != c,
                    "v_cmp_gt_u32" | "v_cmpx_gt_u32" => a > c,
                    "v_cmp_ge_u32" | "v_cmpx_ge_u32" => a >= c,
                    "v_cmp_lt_u32" | "v_cmpx_lt_u32" => a < c,
                    "v_cmp_le_u32" | "v_cmpx_le_u32" => a <= c,
                    "v_cmp_gt_i32" | "v_cmpx_gt_i32" => (a as i32) > (c as i32),
                    "v_cmp_ge_i32" | "v_cmpx_ge_i32" => (a as i32) >= (c as i32),
                    "v_cmp_lt_i32" | "v_cmpx_lt_i32" => (a as i32) < (c as i32),
                    "v_cmp_le_i32" | "v_cmpx_le_i32" => (a as i32) <= (c as i32),
                    _ => return None,
                };

                if st.guards[db][di].is_some() && cmp {
                    return None;
                }
                Some(cmp)
            }
        };

        fn eval_bool_in(
            st: &Structured,
            node: Bool,
            eval_atom: &dyn Fn(Atom) -> Option<bool>,
            memo: &mut FxMap<Bool, Option<bool>>,
            budget: &mut usize,
        ) -> Option<bool> {
            if node == Bool::FALSE {
                return Some(false);
            }
            if node == Bool::TRUE {
                return Some(true);
            }
            if let Some(&r) = memo.get(&node) {
                return r;
            }
            if *budget == 0 {
                return None;
            }
            *budget -= 1;
            let r = match st.bools.node(node) {
                None => None,
                Some((atom, lo, hi)) => match eval_atom(atom) {
                    Some(true) => eval_bool_in(st, hi, eval_atom, memo, budget),
                    Some(false) => eval_bool_in(st, lo, eval_atom, memo, budget),
                    None => {
                        let a = eval_bool_in(st, lo, eval_atom, memo, budget);
                        let b = eval_bool_in(st, hi, eval_atom, memo, budget);
                        if a == b { a } else { None }
                    }
                },
            };
            memo.insert(node, r);
            r
        }

        let step_alias = |conds: &[(Bool, bool)],
                          b: usize,
                          n: usize,
                          alias: &[(Value, Value)]|
         -> Vec<(Value, Value)> {
            if conds.is_empty() {
                return Vec::new();
            }
            let mut next: Vec<(Value, Value)> = Vec::new();
            let push_map = |next: &mut Vec<(Value, Value)>, orig: Value, target: Value| {
                if next.len() < MAX_ALIAS && !next.iter().any(|&(o, _)| o == orig) {
                    next.push((orig, target));
                }
            };
            for &(orig, cur) in alias {
                let mut mapped = cur;
                if let Some(&(pb, pi)) = self.phi_at.get(&mapped)
                    && pb == b
                {
                    mapped = p.blocks[b].phis[pi].args[n];
                }
                push_map(&mut next, orig, mapped);
            }
            if next.len() < MAX_ALIAS {
                for &(cb, _) in conds {
                    for atom in st.bools.support(cb) {
                        let v = match atom {
                            Atom::Uniform(v) | Atom::Lane(v) => v,
                            _ => continue,
                        };
                        let Some(&(db, di)) = def_inst.get(&v) else {
                            continue;
                        };
                        let inst = &p.blocks[db].insts[di];
                        for &(_, rv) in &inst.reads {
                            let mut cur = rv;
                            for _ in 0..4 {
                                if let Some(&src) = copies.get(&cur) {
                                    cur = src;
                                } else {
                                    break;
                                }
                            }
                            if let Some(&(pb, pi)) = self.phi_at.get(&cur)
                                && pb == b
                            {
                                push_map(&mut next, cur, p.blocks[b].phis[pi].args[n]);
                            }
                        }
                    }
                }
            }
            next
        };

        let mut work: Vec<(Value, Vec<(Bool, bool)>, Vec<(Value, Value)>)> = Vec::new();
        for &v in &self.read_phis {
            match self.read_phi_sites.get(&v) {
                Some(sites) if !sites.is_empty() => {
                    for conds in sites {
                        work.push((v, conds.clone(), Vec::new()));
                    }
                }
                _ => work.push((v, Vec::new(), Vec::new())),
            }
        }
        let mut live = FxSet::default();
        let mut seen = FxMap::<Value, Vec<(Vec<(Bool, bool)>, Vec<(Value, Value)>)>>::default();
        let mut meets = crate::ShaderIr::Structure::Meets::default();
        let mut memo: FxMap<Bool, Option<bool>> = FxMap::default();
        while let Some((v, known, alias)) = work.pop() {
            let Some(&(b, i)) = self.phi_at.get(&v) else {
                continue;
            };
            let done = seen.entry(v).or_default();

            if done.iter().any(|(dk, da)| {
                dk.iter().all(|c| known.contains(c))
                    && (dk.is_empty() || da.iter().all(|a| alias.contains(a)))
            }) {
                continue;
            }
            let (known, alias) = if done.len() >= MAX_STATES_PER_PHI {
                (Vec::new(), Vec::new())
            } else {
                (known, alias)
            };
            done.push((known.clone(), alias.clone()));
            for (n, &q) in p.blocks[b].preds.iter().enumerate() {
                if self.is_rq_back_edge(b, q) {
                    continue;
                }
                if self.tail[q].is_none() {
                    continue;
                }
                let (join, from) = (p.blocks[b].offset, p.blocks[q].offset);
                let reg = p.blocks[b].phis[i].reg;
                if self
                    .rules
                    .unread
                    .iter()
                    .any(|u| u.join == join && u.from == from && u.regs.contains(&reg))
                {
                    continue;
                }

                if !known.is_empty() {
                    let atom_fn = |a: Atom| eval_atom(a, b, n, &alias);
                    memo.clear();
                    let contradicted = known.iter().any(|&(cb, holds)| {
                        let mut budget = 256usize;
                        eval_bool_in(st, cb, &atom_fn, &mut memo, &mut budget) == Some(!holds)
                    });
                    if contradicted {
                        continue;
                    }
                }
                let mut k = Vec::new();
                let mut next_alias = Vec::new();
                let way = self
                    .ways
                    .get(q)
                    .copied()
                    .flatten()
                    .is_some_and(|w| w.to == b);

                if let LaneExit::Branch {
                    when,
                    taken,
                    not_taken,
                } = st.exits[q]
                    && taken != not_taken
                    && self.rpo[taken] > self.rpo[q]
                    && self.rpo[not_taken] > self.rpo[q]
                    && !st.wide.contains(&q)
                    && !way
                {
                    k.clone_from(&known);
                    k.push((when, taken == b));
                    k.drain(..k.len().saturating_sub(MAX_KNOWN));
                    if !st.bools.meet_seen(&k, &mut meets) {
                        continue;
                    }
                    next_alias = step_alias(&k, b, n, &alias);
                } else if self.rpo[q] < self.rpo[b] {
                    k.clone_from(&known);
                    next_alias = step_alias(&k, b, n, &alias);
                }
                live.insert((v, n));
                let arg = p.blocks[b].phis[i].args[n];
                if self.phi_at.contains_key(&arg) {
                    work.push((arg, k, next_alias));
                }
            }
        }
        live
    }

    
}
