use super::*;

impl Module {
pub(in crate::ShaderIr::Emit::Bitcode::Opt) fn stores_to_buffers(&self, buf_writes: &[bool]) -> bool {
        self.blocks
            .iter()
            .flat_map(|blk| &blk.body)
            .any(|&i| matches!(self.insts[i as usize].op, Op::Call(f, _) if buf_writes[f as usize]))
    }

    pub(in crate::ShaderIr::Emit::Bitcode::Opt) fn fixed_read(&self, info: &FuncInfo, i: u32, every: bool) -> bool {
        let Op::Call(f, args) = &self.insts[i as usize].op else {
            return false;
        };
        if !info.buf_loads[*f as usize] {
            return false;
        }
        if every {
            return true;
        }
        let call = |v: V, want: Option<u32>| -> Option<&[V]> {
            let want = want?;
            let V::Inst(a) = v else { return None };
            let Op::Call(f, args) = &self.insts[a as usize].op else {
                return None;
            };
            (*f == want).then_some(&args[..])
        };

        let binding = || -> Option<bool> {
            let annotated = call(*args.get(1)?, info.annotate_fn)?;
            let made = call(*annotated.get(1)?, info.binding_fn)?;
            let V::Const(bind) = *made.get(1)? else {
                return None;
            };
            let Const::Aggregate(fields) = &self.consts[bind as usize].1 else {
                return None;
            };
            let field = |n: usize| match self.consts[*fields.get(n)? as usize].1 {
                Const::Int(x) => Some(x as u64 & 0xffff_ffff),
                _ => None,
            };
            let tables = [SLOT_TABLES, SLOT_SHIFTS, SLOT_STRIDES].map(u64::from);
            Some(
                tables.contains(&field(0)?)
                    && field(2)? == u64::from(ROOT_CBV_SPACE)
                    && field(3)? == 0,
            )
        };
        binding().unwrap_or(false)
    }

    pub(in crate::ShaderIr::Emit::Bitcode::Opt) fn merge(&mut self, passes: u32, info: &FuncInfo, tree: &Tree) -> bool {
        if self.blocks.is_empty() {
            return false;
        }
        let fixed = (passes & FIXED != 0).then(|| !self.stores_to_buffers(&info.buf_writes));
        let mut repl: Vec<Option<V>> = vec![None; self.insts.len()];
        let mut changed = false;

        if passes & FOLD != 0 {
            let mut again = true;
            while again {
                again = false;
                for &b in &tree.order {
                    for &p in &self.blocks[b].phis {
                        if repl[p as usize].is_some() {
                            continue;
                        }
                        let Op::Phi(incoming) = &self.insts[p as usize].op else {
                            continue;
                        };
                        let mut one = None;
                        let mut same = true;
                        for &(v, _) in incoming {
                            let v = resolve(&repl, v);
                            if v == V::Inst(p) {
                                continue;
                            }
                            match one {
                                None => one = Some(v),
                                Some(o) if o == v => {}
                                Some(_) => same = false,
                            }
                        }
                        if let (true, Some(v)) = (same, one) {
                            repl[p as usize] = Some(v);
                            again = true;
                            changed = true;
                        }
                    }
                }
            }
        }

        let mut known = InstTable::new();

        let mut read = ReadTable::new();
        let mut facts = Facts::default();
        let mut added_trail: Vec<(u32, u32)> = Vec::new();
        let mut trails = Trails::default();
        let mut joins: FxMap<Vec<(usize, V)>, V> = FxMap::default();
        let mut phi_key: Vec<(usize, V)> = Vec::new();
        let (yes, no) = (self.bool(true), self.bool(false));
        enum Step {
            Enter(usize),
            Leave(usize, usize, usize),
        }
        let mut steps = vec![Step::Enter(0)];
        while let Some(step) = steps.pop() {
            let b = match step {
                Step::Enter(b) => b,
                Step::Leave(added_mark, bits_mark, cmp_mark) => {
                    for (i, h) in added_trail.drain(added_mark..).rev() {
                        known.remove_exact(i, h);
                    }
                    for v in trails.bits.drain(bits_mark..) {
                        facts.bits.remove(&v);
                    }
                    for k in trails.compares.drain(cmp_mark..) {
                        facts.compares.remove(&k);
                    }
                    continue;
                }
            };
            let added_mark = added_trail.len();
            let bits_mark = trails.bits.len();
            let cmp_mark = trails.compares.len();

            if passes & FACTS != 0
                && let [p] = tree.preds[b][..]
                && let Some(Term::CondBr(c, t, f)) = self.blocks[p].term
                && t != f
            {
                self.learn(resolve(&repl, c), b == t, &mut facts, &mut trails, 8);
            }
            let known_bit = |facts: &Facts, v: V| match facts.bits.get(&v) {
                Some(true) => yes,
                Some(false) => no,
                None => v,
            };
            read.clear();

            if passes & REUSE != 0 && self.blocks[b].phis.len() > 1 {
                joins.clear();
                for &p in &self.blocks[b].phis {
                    if repl[p as usize].is_some() {
                        continue;
                    }
                    let ty = self.insts[p as usize].ty;
                    let Op::Phi(incoming) = &self.insts[p as usize].op else {
                        continue;
                    };
                    phi_key.clear();
                    phi_key.extend(incoming.iter().map(|&(v, from)| (from, resolve(&repl, v))));
                    phi_key.sort();

                    phi_key.push((ty.0 as usize, V::Global(u32::MAX)));
                    match joins.get(&phi_key) {
                        Some(&first) => {
                            repl[p as usize] = Some(first);
                            changed = true;
                        }
                        None => {
                            joins.insert(phi_key.clone(), V::Inst(p));
                        }
                    }
                }
            }
            let mut body = std::mem::take(&mut self.blocks[b].body);
            let mut write = 0;
            for read_idx in 0..body.len() {
                let i = body[read_idx];
                map_operands(&mut self.insts[i as usize].op, |v| {
                    let v = resolve(&repl, v);
                    let bit = known_bit(&facts, v);
                    changed |= bit != v;
                    bit
                });
                if let Op::Cmp(p, x, y) = self.insts[i as usize].op
                    && let Some(&holds) = facts.compares.get(&(p, x, y))
                {
                    repl[i as usize] = Some(if holds { yes } else { no });
                    changed = true;
                    continue;
                }
                if passes & FOLD != 0
                    && let Some(v) = self.simplify(i, &mut changed)
                {
                    repl[i as usize] = Some(v);
                    changed = true;
                    continue;
                }
                let class = self.class(&info.effects, i);
                let unchanging = match class {
                    Effect::Pure => passes & REUSE != 0,
                    Effect::Reads => fixed.is_some_and(|every| self.fixed_read(info, i, every)),
                    _ => false,
                };
                let track_read =
                    passes & LOADS != 0 && matches!(class, Effect::Reads | Effect::Lanes);
                let hash = if unchanging || track_read {
                    inst_hash(self, i)
                } else {
                    None
                };
                if unchanging && let Some(h) = hash {
                    if let Some(first) = known.insert_or_get(self, i, h) {
                        repl[i as usize] = Some(V::Inst(first));
                        changed = true;
                        continue;
                    }
                    added_trail.push((i, h));
                }

                if track_read && let Some(h) = hash {
                    if let Some(first) = read.insert_or_get(self, i, h) {
                        repl[i as usize] = Some(V::Inst(first));
                        changed = true;
                        continue;
                    }
                }
                if class == Effect::Writes {
                    read.clear();
                }
                body[write] = i;
                write += 1;
            }
            body.truncate(write);
            self.blocks[b].body = body;
            if let Some(Term::CondBr(c, t, f)) = self.blocks[b].term {
                let c = known_bit(&facts, resolve(&repl, c));
                self.blocks[b].term = Some(Term::CondBr(c, t, f));
            }
            steps.push(Step::Leave(added_mark, bits_mark, cmp_mark));
            for &c in tree.children[b].iter().rev() {
                steps.push(Step::Enter(c));
            }
        }
        if !changed {
            return false;
        }

        for blk in &mut self.blocks {
            blk.phis.retain(|&p| repl[p as usize].is_none());
            if let Some(Term::CondBr(c, t, f)) = blk.term {
                blk.term = Some(Term::CondBr(resolve(&repl, c), t, f));
            }
        }
        let (blocks, insts) = (&self.blocks, &mut self.insts);
        for blk in blocks {
            for &i in blk.phis.iter().chain(&blk.body) {
                map_operands(&mut insts[i as usize].op, |v| resolve(&repl, v));
            }
        }
        true
    }

    pub(in crate::ShaderIr::Emit::Bitcode::Opt) fn prune(&mut self) -> bool {
        let mut changed = false;
        for b in 0..self.blocks.len() {
            let Some(Term::CondBr(c, t, f)) = self.blocks[b].term else {
                continue;
            };

            if t == f {
                continue;
            }
            let Some((_, k)) = self.int_k(c) else {
                continue;
            };
            let (taken, not) = if k != 0 { (t, f) } else { (f, t) };
            self.blocks[b].term = Some(Term::Br(taken));
            changed = true;
            for n in 0..self.blocks[not].phis.len() {
                let p = self.blocks[not].phis[n];
                if let Op::Phi(incoming) = &mut self.insts[p as usize].op {
                    incoming.retain(|&(_, from)| from != b);
                }
            }
        }
        if !changed {
            return false;
        }
        let reached = self.reached();
        let (blocks, insts) = (&self.blocks, &mut self.insts);
        for (_, blk) in blocks.iter().enumerate().filter(|(b, _)| reached[*b]) {
            for &p in &blk.phis {
                if let Op::Phi(incoming) = &mut insts[p as usize].op {
                    incoming.retain(|&(_, from)| reached[from]);
                }
            }
        }
        true
    }

    pub(in crate::ShaderIr::Emit::Bitcode::Opt) fn is_speculatable_pure_call(name: &str) -> bool {
        let base = name.split('.').next().unwrap_or(name);
        matches!(
            base,
            "unary"
                | "unaryBits"
                | "binary"
                | "tertiary"
                | "quaternary"
                | "isSpecialFloat"
                | "legacyF16ToF32"
                | "legacyF32ToF16"
                | "makeDouble"
                | "splitDouble"
                | "dot2"
                | "dot3"
                | "dot4"
        )
    }

    pub(in crate::ShaderIr::Emit::Bitcode::Opt) fn is_in_bounds_const_global_ptr(&self, ptr: V, load_ty: Ty) -> bool {
        let V::Inst(g) = ptr else { return false };
        let Op::Gep(_, V::Global(gid), idx) = &self.insts[g as usize].op else {
            return false;
        };
        let global = &self.globals[*gid as usize];
        if global.init.is_none() {
            return false;
        }
        let TypeDef::Array(len, elem_ty) = self.types[global.ty.0 as usize] else {
            return false;
        };
        if elem_ty != load_ty || idx.len() != 2 {
            return false;
        }
        let Some((_, 0)) = self.int_k(idx[0]) else {
            return false;
        };
        let Some((bits, k)) = self.int_k(idx[1]) else {
            return false;
        };
        let s = signed(bits, k);
        s >= 0 && (s as u64) < u64::from(len)
    }

    pub(in crate::ShaderIr::Emit::Bitcode::Opt) fn can_hoist(&self, effects: &[Effect], i: u32, guaranteed: bool) -> bool {
        let inst = &self.insts[i as usize];
        if self.is_void(inst.ty) {
            return false;
        }
        match &inst.op {
            Op::Bin(Bin::UDiv | Bin::URem, _, rhs) => self.int_k(*rhs).is_some_and(|(_, k)| k != 0),
            Op::Bin(Bin::SDiv, _, rhs) => self
                .int_k(*rhs)
                .is_some_and(|(bits, k)| k != 0 && signed(bits, k) != -1),
            Op::Bin(..)
            | Op::Cast(..)
            | Op::Cmp(..)
            | Op::Select(..)
            | Op::Extract(..)
            | Op::Gep(..) => true,
            Op::Load(p) => {
                self.class(effects, i) == Effect::Pure
                    && (guaranteed || self.is_in_bounds_const_global_ptr(*p, inst.ty))
            }
            Op::Call(f, args) => {
                if effects[*f as usize] != Effect::Pure {
                    return false;
                }
                let name = self.funcs[*f as usize].name.as_str();
                let name = name.strip_prefix("dx.op.").unwrap_or(name);
                if name.starts_with("cbufferLoadLegacy") {
                    let level = licm_cbuf();
                    if level == 0 {
                        return false;
                    }

                    return guaranteed || args.get(2).is_some_and(|&ix| self.int_k(ix).is_some());
                }
                if guaranteed {
                    return true;
                }
                if Self::is_speculatable_pure_call(name) {
                    return true;
                }
                licm_cbuf() >= 2
                    && matches!(
                        name,
                        "createHandleFromHeap" | "createHandleFromBinding" | "annotateHandle"
                    )
            }
            Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) | Op::Phi(_) => false,
        }
    }

    pub(in crate::ShaderIr::Emit::Bitcode::Opt) fn operands_invariant(
        &self,
        i: u32,
        in_loop: &[bool],
        def_block: &[usize],
        idom: &[usize],
        dom_target: usize,
    ) -> bool {
        let mut ok = true;
        for_each_operand(&self.insts[i as usize].op, |v| {
            if let V::Inst(op) = v {
                let b = def_block[op as usize];
                if b == usize::MAX || in_loop[b] || !dominates(idom, b, dom_target) {
                    ok = false;
                }
            }
        });
        ok
    }

    pub(in crate::ShaderIr::Emit::Bitcode::Opt) fn split_preheader(
        &mut self,
        entry_pred: usize,
        header: usize,
        tree: &mut Tree,
        loops: &mut [NaturalLoop],
        cur_idx: usize,
    ) -> usize {
        let ph = self.new_block();
        self.blocks[ph].term = Some(Term::Br(header));
        match self.blocks[entry_pred].term {
            Some(Term::CondBr(c, t, f)) => {
                let t = if t == header { ph } else { t };
                let f = if f == header { ph } else { f };
                self.blocks[entry_pred].term = Some(Term::CondBr(c, t, f));
            }
            _ => unreachable!("split_preheader called on non-CondBr predecessor"),
        }
        for n in 0..self.blocks[header].phis.len() {
            let p = self.blocks[header].phis[n];
            if let Op::Phi(incoming) = &mut self.insts[p as usize].op {
                for (_, from) in incoming {
                    if *from == entry_pred {
                        *from = ph;
                    }
                }
            }
        }
        tree.idom.push(entry_pred);
        tree.idom[header] = ph;
        tree.preds.push(vec![entry_pred]);
        for p in &mut tree.preds[header] {
            if *p == entry_pred {
                *p = ph;
            }
        }
        tree.children.push(vec![header]);
        for c in &mut tree.children[entry_pred] {
            if *c == header {
                *c = ph;
            }
        }
        if let Some(pos) = tree.order.iter().position(|&b| b == header) {
            tree.order.insert(pos, ph);
        }
        for (k, lp) in loops.iter_mut().enumerate() {
            let in_outer = k != cur_idx && lp.in_loop[entry_pred] && lp.in_loop[header];
            lp.in_loop.push(in_outer);
            if in_outer {
                lp.size += 1;
            }
        }
        ph
    }

    
}
