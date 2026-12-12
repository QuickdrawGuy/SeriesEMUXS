use super::*;

impl Pairing<'_> {
    #[inline]
    pub(in crate::ShaderIr::Emit::Bitcode::Pairs) fn set_map(&mut self, i: u32, pair: [V; 2]) {
        let idx = i as usize;
        if idx >= self.map.len() {
            self.map.resize(idx + 1, None);
        }
        self.map[idx] = Some(pair);
    }

    #[inline]
    pub(in crate::ShaderIr::Emit::Bitcode::Pairs) fn has_effect(&self, i: u32) -> bool {
        match &self.m.insts[i as usize].op {
            Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => true,
            Op::Call(f, _) => self
                .func_writes
                .get(*f as usize)
                .copied()
                .unwrap_or_else(|| {
                    super::super::Opt::effect(&self.m.funcs[*f as usize]) == super::super::Opt::Effect::Writes
                }),
            _ => false,
        }
    }

    #[inline]
    pub(in crate::ShaderIr::Emit::Bitcode::Pairs) fn at(&self, v: V, lane: usize) -> V {
        match v {
            V::Inst(i) => self
                .map
                .get(i as usize)
                .and_then(|x| *x)
                .map_or(v, |x| x[lane]),
            _ => v,
        }
    }

    pub(in crate::ShaderIr::Emit::Bitcode::Pairs) fn block(&mut self, b: usize, mut out: Vec<u32>) -> Result<(), Why> {
        if !self.joins[b] {
            let mut phis = Vec::new();
            for i in std::mem::take(&mut self.m.blocks[b].phis) {
                phis.push(i);
                self.later.push((i, 0));
                if self.var[i as usize] {
                    let inst = self.m.insts[i as usize].clone();
                    let V::Inst(second) = self.m.make(&mut phis, inst.ty, inst.op) else {
                        unreachable!()
                    };
                    self.later.push((second, 1));
                    self.set_map(i, [V::Inst(i), V::Inst(second)]);
                }
            }
            self.m.blocks[b].phis = phis;
        }
        for i in std::mem::take(&mut self.m.blocks[b].body) {
            self.inst(i, &mut out)?;
        }
        self.m.blocks[b].body = out;
        if let Some(Term::CondBr(c, t, f)) = self.m.blocks[b].term {
            match self.join.get(&b).copied() {
                Some(j) => self.region(b, j, c, t, f),
                None => self.m.blocks[b].term = Some(Term::CondBr(self.at(c, 0), t, f)),
            }
        }
        Ok(())
    }

    pub(in crate::ShaderIr::Emit::Bitcode::Pairs) fn region(&mut self, h: usize, j: usize, c: V, t: usize, f: usize) {
        let region: Vec<usize> = (0..self.head.len())
            .filter(|&x| self.head[x] == Some(h))
            .collect();
        let own =
            |m: &Module, i: u32| matches!(m.dx_code(i), Some(WAVE_LANE_INDEX | FLAT_THREAD_ID));
        let first_join = self.m.new_block();

        let copy: FxMap<usize, usize> = region.iter().map(|&x| (x, self.m.new_block())).collect();
        let mut local: FxMap<u32, V> = FxMap::default();
        for &x in &region {
            let cx = copy[&x];
            for i in self.m.blocks[x].phis.clone() {
                let inst = self.m.insts[i as usize].clone();
                let mut phis = std::mem::take(&mut self.m.blocks[cx].phis);
                local.insert(i, self.m.make(&mut phis, inst.ty, inst.op));
                self.m.blocks[cx].phis = phis;
            }
            for i in self.m.blocks[x].body.clone() {
                if own(self.m, i) {
                    continue;
                }
                let inst = self.m.insts[i as usize].clone();
                let mut body = std::mem::take(&mut self.m.blocks[cx].body);
                local.insert(i, self.m.make(&mut body, inst.ty, inst.op));
                self.m.blocks[cx].body = body;
            }
        }
        let second = |p: &Self, v: V| match v {
            V::Inst(i) => local.get(&i).copied().unwrap_or_else(|| p.at(v, 1)),
            _ => v,
        };
        let to_copy = |x: usize| copy.get(&x).copied().unwrap_or(x);
        for &x in &region {
            let cx = copy[&x];
            for i in self.m.blocks[cx]
                .phis
                .iter()
                .chain(&self.m.blocks[cx].body)
                .copied()
                .collect::<Vec<_>>()
            {
                let mut op = self.m.insts[i as usize].op.clone();
                map_operands(&mut op, |v| *v = second(self, *v));
                if let Op::Phi(inc) = &mut op {
                    for e in inc.iter_mut() {
                        e.1 = if e.1 == h { first_join } else { to_copy(e.1) };
                    }
                }
                self.m.insts[i as usize].op = op;
            }
            self.m.blocks[cx].term = match self.m.blocks[x].term {
                Some(Term::Br(a)) => Some(Term::Br(to_copy(a))),
                Some(Term::CondBr(k, a, e)) => {
                    Some(Term::CondBr(second(self, k), to_copy(a), to_copy(e)))
                }
                other => other,
            };
        }

        let to_first = |x: usize| if x == j { first_join } else { x };
        for &x in &region {
            let body: Vec<u32> = self.m.blocks[x]
                .body
                .iter()
                .copied()
                .filter(|&i| !own(self.m, i))
                .collect();
            for &i in self.m.blocks[x].phis.iter().chain(&body) {
                let mut op = self.m.insts[i as usize].op.clone();
                map_operands(&mut op, |v| *v = self.at(*v, 0));
                self.m.insts[i as usize].op = op;
            }
            self.m.blocks[x].body = body;
            self.m.blocks[x].term = match self.m.blocks[x].term {
                Some(Term::Br(a)) => Some(Term::Br(to_first(a))),
                Some(Term::CondBr(k, a, e)) => {
                    Some(Term::CondBr(self.at(k, 0), to_first(a), to_first(e)))
                }
                other => other,
            };
        }
        self.m.blocks[h].term = Some(Term::CondBr(self.at(c, 0), to_first(t), to_first(f)));
        self.m.blocks[first_join].term = Some(Term::CondBr(self.at(c, 1), to_copy(t), to_copy(f)));

        for i in self.m.blocks[j].phis.clone() {
            let inst = self.m.insts[i as usize].clone();
            let Op::Phi(inc) = inst.op else {
                unreachable!()
            };
            let a: Vec<(V, usize)> = inc.iter().map(|&(v, q)| (self.at(v, 0), q)).collect();
            let b: Vec<(V, usize)> = inc
                .iter()
                .map(|&(v, q)| {
                    (
                        second(self, v),
                        if q == h { first_join } else { to_copy(q) },
                    )
                })
                .collect();
            let mut phis = std::mem::take(&mut self.m.blocks[first_join].phis);
            let first = self.m.make(&mut phis, inst.ty, Op::Phi(a));
            self.m.blocks[first_join].phis = phis;
            self.m.insts[i as usize].op = Op::Phi(b);
            self.set_map(i, [first, V::Inst(i)]);
        }
    }

    pub(in crate::ShaderIr::Emit::Bitcode::Pairs) fn inst(&mut self, i: u32, out: &mut Vec<u32>) -> Result<(), Why> {
        let code = self.m.dx_code(i);
        if matches!(code, Some(WAVE_LANE_INDEX | FLAT_THREAD_ID)) {
            return Ok(());
        }
        if let Op::Extract(V::Inst(agg), k) = self.m.insts[i as usize].op
            && let Some(&halves) = self.ballots.get(&agg)
        {
            self.m.insts[i as usize].op = Op::Extract(halves[k as usize], 0);
            out.push(i);
            return Ok(());
        }
        if let (Some(code @ WAVE_IS_FIRST_LANE..=WAVE_PREFIX_OP), Op::Call(f, args)) =
            (code, &self.m.insts[i as usize].op)
        {
            let f = *f;
            let ty = self.m.insts[i as usize].ty;
            let args = args.clone();
            return self.wave_op(i, code, f, &args, ty, out);
        }
        let mut differ = false;
        for_each_operand(&self.m.insts[i as usize].op, |v| {
            differ |= self.at(v, 0) != self.at(v, 1);
        });
        let twice = self.has_effect(i) || differ;
        let ty = self.m.insts[i as usize].ty;
        if twice {
            let mut b = self.m.insts[i as usize].op.clone();
            let map = &self.map;
            let at = |v: V, lane: usize| match v {
                V::Inst(x) => map.get(x as usize).and_then(|p| *p).map_or(v, |p| p[lane]),
                _ => v,
            };
            map_operands(&mut self.m.insts[i as usize].op, |v| *v = at(*v, 0));
            map_operands(&mut b, |v| *v = at(*v, 1));
            out.push(i);
            let second = self.m.make(out, ty, b);
            self.set_map(i, [V::Inst(i), second]);
        } else {
            let map = &self.map;
            let at = |v: V| match v {
                V::Inst(x) => map.get(x as usize).and_then(|p| *p).map_or(v, |p| p[0]),
                _ => v,
            };
            map_operands(&mut self.m.insts[i as usize].op, |v| *v = at(*v));
            out.push(i);
        }
        Ok(())
    }

    pub(in crate::ShaderIr::Emit::Bitcode::Pairs) fn wave_op(
        &mut self,
        i: u32,
        code: i64,
        f: u32,
        args: &[V],
        ty: Ty,
        out: &mut Vec<u32>,
    ) -> Result<(), Why> {
        let x = args.get(1).copied().ok_or(NOT_KNOWN)?;
        let (xa, xb) = (self.at(x, 0), self.at(x, 1));

        let with = |x: V| {
            let mut all = args.to_vec();
            all[1] = x;
            Op::Call(f, all)
        };
        match code {
            WAVE_BALLOT => {
                self.m.insts[i as usize].op = with(xa);
                out.push(i);
                let second = if xa == xb {
                    V::Inst(i)
                } else {
                    self.m.make(out, ty, with(xb))
                };
                self.ballots.insert(i, [V::Inst(i), second]);
            }
            WAVE_ANY | WAVE_ALL => {
                let both = if xa == xb {
                    xa
                } else {
                    let i1t = self.m.int(1);
                    let join = if code == WAVE_ANY { Bin::Or } else { Bin::And };
                    self.m.make(out, i1t, Op::Bin(join, xa, xb))
                };
                self.m.insts[i as usize].op = with(both);
                out.push(i);
            }
            WAVE_READ_FIRST => {
                self.m.insts[i as usize].op = with(xa);
                out.push(i);
            }
            WAVE_READ_AT => {
                let lane = args.get(2).copied().ok_or(NOT_KNOWN)?;
                if xa == xb {
                    self.set_map(i, [xa, xa]);
                    return Ok(());
                }
                let (i1t, i32t) = (self.m.int(1), self.m.int(32));
                let (k31, k32) = (self.m.i32(31), self.m.i32(32));
                let mut read = |p: &mut Self, lane: V| {
                    let within = p.m.make(out, i32t, Op::Bin(Bin::And, lane, k31));
                    let a = p.m.make(out, ty, Op::Call(f, vec![args[0], xa, within]));
                    let b = p.m.make(out, ty, Op::Call(f, vec![args[0], xb, within]));
                    let low = p.m.make(out, i1t, Op::Cmp(Pred::IULT, lane, k32));
                    p.m.make(out, ty, Op::Select(low, a, b))
                };
                let (la, lb) = (self.at(lane, 0), self.at(lane, 1));
                let a = read(self, la);
                let b = if la == lb { a } else { read(self, lb) };
                self.set_map(i, [a, b]);
            }
            WAVE_ACTIVE_OP | WAVE_ACTIVE_BIT => {
                self.m.insts[i as usize].op = with(xa);
                out.push(i);
                let a = V::Inst(i);
                let b = if xa == xb {
                    a
                } else {
                    self.m.make(out, ty, with(xb))
                };
                let op = args
                    .get(2)
                    .and_then(|&k| self.m.int_value(k))
                    .ok_or(REDUCTION)?;
                let both = match (code, op) {
                    (WAVE_ACTIVE_OP, 0) => self.m.make(out, ty, Op::Bin(Bin::Add, a, b)),
                    (WAVE_ACTIVE_OP, 2 | 3) => {
                        let float = self.m.types[ty.0 as usize] == TypeDef::Float;
                        let unsigned = args.get(3).and_then(|&k| self.m.int_value(k)) == Some(1);

                        let binary = match (float, unsigned, op == 3) {
                            (true, _, true) => 35,
                            (true, _, false) => 36,
                            (false, false, true) => 37,
                            (false, false, false) => 38,
                            (false, true, true) => 39,
                            (false, true, false) => 40,
                        };
                        let g = self.m.dx_func(
                            if float { "binary.f32" } else { "binary.i32" },
                            Attr::ReadNone,
                            ty,
                            &[ty, ty],
                        );
                        let k = self.m.i32(binary);
                        self.m.make(out, ty, Op::Call(g, vec![k, a, b]))
                    }
                    (WAVE_ACTIVE_BIT, 0) => self.m.make(out, ty, Op::Bin(Bin::And, a, b)),
                    (WAVE_ACTIVE_BIT, 1) => self.m.make(out, ty, Op::Bin(Bin::Or, a, b)),
                    (WAVE_ACTIVE_BIT, 2) => self.m.make(out, ty, Op::Bin(Bin::Xor, a, b)),
                    _ => return Err(REDUCTION),
                };
                self.set_map(i, [both, both]);
            }
            WAVE_PREFIX_OP => {
                self.m.insts[i as usize].op = with(xa);
                out.push(i);
                let sfx = match self.m.types[ty.0 as usize] {
                    TypeDef::Int(32) => "i32",
                    TypeDef::Float => "f32",
                    TypeDef::Double => "f64",
                    _ => return Err(REDUCTION),
                };
                let i8t = self.m.int(8);
                let g = self.m.dx_func(
                    &format!("waveActiveOp.{sfx}"),
                    Attr::NoUnwind,
                    ty,
                    &[ty, i8t, i8t],
                );
                let (k, sum) = (self.m.i32(WAVE_ACTIVE_OP as u32), self.m.i8(0));
                let sign = args.get(3).copied().ok_or(NOT_KNOWN)?;
                let total = self.m.make(out, ty, Op::Call(g, vec![k, xa, sum, sign]));
                let below = self.m.make(out, ty, with(xb));
                let second = self.m.make(out, ty, Op::Bin(Bin::Add, total, below));
                self.set_map(i, [V::Inst(i), second]);
            }
            _ => return Err(NOT_KNOWN),
        }
        Ok(())
    }
}
