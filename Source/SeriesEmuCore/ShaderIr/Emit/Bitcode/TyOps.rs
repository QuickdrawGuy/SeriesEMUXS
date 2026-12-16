use super::*;

impl Module {
    pub(in crate::ShaderIr::Emit::Bitcode) fn ty(&mut self, def: TypeDef) -> Ty {
        if let Some(&t) = self.type_ids.get(&def) {
            return Ty(t);
        }
        let t = self.types.len() as u32;
        self.types.push(def.clone());
        self.type_ids.insert(def, t);
        Ty(t)
    }

    pub fn void(&mut self) -> Ty {
        if let Some(t) = self.ty_void {
            return t;
        }
        let t = self.ty(TypeDef::Void);
        self.ty_void = Some(t);
        t
    }
    pub fn int(&mut self, bits: u32) -> Ty {
        let slot = match bits {
            1 => Some(&mut self.ty_i1),
            8 => Some(&mut self.ty_i8),
            16 => Some(&mut self.ty_i16),
            32 => Some(&mut self.ty_i32),
            64 => Some(&mut self.ty_i64),
            _ => None,
        };
        if let Some(slot) = slot {
            if let Some(t) = *slot {
                return t;
            }
            let t = self.ty(TypeDef::Int(bits));
            match bits {
                1 => self.ty_i1 = Some(t),
                8 => self.ty_i8 = Some(t),
                16 => self.ty_i16 = Some(t),
                32 => self.ty_i32 = Some(t),
                64 => self.ty_i64 = Some(t),
                _ => unreachable!(),
            }
            return t;
        }
        self.ty(TypeDef::Int(bits))
    }
    pub fn float(&mut self) -> Ty {
        if let Some(t) = self.ty_f32 {
            return t;
        }
        let t = self.ty(TypeDef::Float);
        self.ty_f32 = Some(t);
        t
    }
    pub fn double(&mut self) -> Ty {
        if let Some(t) = self.ty_f64 {
            return t;
        }
        let t = self.ty(TypeDef::Double);
        self.ty_f64 = Some(t);
        t
    }
    pub fn ptr(&mut self, to: Ty) -> Ty {
        self.ty(TypeDef::Ptr(to, 0))
    }
    pub fn ptr_in(&mut self, to: Ty, space: u32) -> Ty {
        self.ty(TypeDef::Ptr(to, space))
    }
    pub fn array(&mut self, n: u32, of: Ty) -> Ty {
        self.ty(TypeDef::Array(n, of))
    }
    pub fn named_struct(&mut self, name: &str, fields: Vec<Ty>) -> Ty {
        self.ty(TypeDef::Struct(Some(name.into()), fields))
    }
    pub fn func_ty(&mut self, ret: Ty, params: Vec<Ty>) -> Ty {
        self.ty(TypeDef::Func(ret, params))
    }

    pub(in crate::ShaderIr::Emit::Bitcode) fn is_void(&self, t: Ty) -> bool {
        self.types[t.0 as usize] == TypeDef::Void
    }

    pub(in crate::ShaderIr::Emit::Bitcode) fn constant(&mut self, ty: Ty, c: Const) -> V {
        let key = (ty, c);
        if let Some(&i) = self.const_ids.get(&key) {
            return V::Const(i);
        }
        let i = self.consts.len() as u32;
        self.consts.push(key.clone());
        self.const_ids.insert(key, i);
        V::Const(i)
    }

    pub fn int_const(&mut self, ty: Ty, v: i64) -> V {
        self.constant(ty, Const::Int(v))
    }
    pub fn i32(&mut self, v: u32) -> V {
        let t = self.int(32);
        self.int_const(t, i64::from(v as i32))
    }
    pub fn i8(&mut self, v: u8) -> V {
        let t = self.int(8);
        self.int_const(t, i64::from(v as i8))
    }
    pub fn bool(&mut self, v: bool) -> V {
        let t = self.int(1);
        self.int_const(t, -i64::from(v))
    }
    pub fn f32(&mut self, bits: u32) -> V {
        let t = self.float();
        self.constant(t, Const::Float(bits))
    }
    pub fn undef(&mut self, ty: Ty) -> V {
        self.constant(ty, Const::Undef)
    }

    pub fn aggregate(&mut self, ty: Ty, fields: &[V]) -> V {
        let ids = fields
            .iter()
            .map(|f| match f {
                V::Const(i) => *i,
                _ => panic!("aggregate of a non-constant"),
            })
            .collect();
        self.constant(ty, Const::Aggregate(ids))
    }

    pub fn int_value(&self, v: V) -> Option<i64> {
        match v {
            V::Const(i) => match self.consts[i as usize].1 {
                Const::Int(x) => Some(x),
                _ => None,
            },
            _ => None,
        }
    }

    pub fn is_negation(&self, v: V) -> bool {
        self.is_negation_in(v, 4)
    }

    pub(in crate::ShaderIr::Emit::Bitcode) fn is_negation_in(&self, v: V, depth: u8) -> bool {
        if depth == 0 {
            return false;
        }
        let V::Inst(i) = v else {
            return false;
        };
        let is_const = |x: V, k: i64| self.int_value(x) == Some(k);
        let is_not = |x: V| match x {
            V::Inst(j) => match self.insts[j as usize].op {
                Op::Bin(Bin::Xor, a, b) => is_const(a, -1) || is_const(b, -1),
                _ => false,
            },
            _ => false,
        };
        match self.insts[i as usize].op {
            Op::Bin(Bin::Sub, a, _) => is_const(a, 0),
            Op::Bin(Bin::Add, a, b) => {
                (is_const(a, 1) && is_not(b)) || (is_const(b, 1) && is_not(a))
            }
            Op::Bin(Bin::Mul, a, b) => is_const(a, -1) || is_const(b, -1),
            Op::Select(_, t, f) => {
                self.is_negation_in(t, depth - 1) || self.is_negation_in(f, depth - 1)
            }
            _ => false,
        }
    }

    pub fn replace_const(&mut self, old: V, new: V) {
        if let (V::Const(o), V::Const(n)) = (old, new) {
            self.consts[o as usize] = self.consts[n as usize].clone();
        }
    }

    pub fn lookup_dx_op(&self, suffix: &str, ret: Ty, i32_ty: Ty, args: &[V]) -> Option<V> {
        let mut buf = [0u8; 64];
        let total = 6 + suffix.len();
        if total > buf.len() {
            return None;
        }
        buf[..6].copy_from_slice(b"dx.op.");
        buf[6..total].copy_from_slice(suffix.as_bytes());
        let full = std::str::from_utf8(&buf[..total]).ok()?;
        let &i = self.func_ids.get(full)?;
        let TypeDef::Func(f_ret, f_params) = &self.types[self.funcs[i as usize].ty.0 as usize]
        else {
            return None;
        };
        if *f_ret == ret
            && f_params.len() == 1 + args.len()
            && f_params[0] == i32_ty
            && f_params[1..]
                .iter()
                .zip(args)
                .all(|(&pt, &a)| pt == self.type_of(a))
        {
            Some(V::Func(i))
        } else {
            None
        }
    }

    pub fn function(&mut self, name: &str, ty: Ty, attr: Option<Attr>, body: bool) -> V {
        if let Some(&i) = self.func_ids.get(name) {
            return V::Func(i);
        }
        let ptr_ty = Ty(*self
            .type_ids
            .get(&TypeDef::Ptr(ty, 0))
            .expect("function pointer type"));
        let i = self.funcs.len() as u32;
        self.funcs.push(Func {
            name: name.into(),
            ty,
            ptr_ty,
            attr,
            body,
        });
        self.func_ids.insert(name.into(), i);
        V::Func(i)
    }

    pub fn global(&mut self, name: &str, ty: Ty, space: u32) -> V {
        let ptr = self.ptr_in(ty, space);
        self.globals.push(Global {
            name: name.into(),
            ty,
            ptr,
            space,
            init: None,
        });
        V::Global(self.globals.len() as u32 - 1)
    }

    pub fn constant_global(&mut self, name: &str, init: V) -> V {
        let V::Const(i) = init else {
            panic!("a global initialised with a non-constant")
        };
        let ty = self.consts[i as usize].0;
        let g = self.global(name, ty, 0);
        if let V::Global(n) = g {
            self.globals[n as usize].init = Some(i);
        }
        g
    }

    pub fn new_block(&mut self) -> usize {
        self.blocks.push(Block::default());
        self.blocks.len() - 1
    }

    pub fn type_of(&self, v: V) -> Ty {
        match v {
            V::Global(i) => self.globals[i as usize].ptr,
            V::Const(i) => self.consts[i as usize].0,
            V::Inst(i) => self.insts[i as usize].ty,
            V::Func(i) => self.funcs[i as usize].ptr_ty,
        }
    }

    pub(in crate::ShaderIr::Emit::Bitcode) fn push(&mut self, block: usize, ty: Ty, op: Op) -> V {
        let i = self.insts.len() as u32;
        self.insts.push(Inst { ty, op });

        self.blocks[block].body.push(i);
        V::Inst(i)
    }

    pub fn bin(&mut self, block: usize, op: Bin, a: V, b: V) -> V {
        let ty = self.type_of(a);
        self.push(block, ty, Op::Bin(op, a, b))
    }
    pub fn cast(&mut self, block: usize, op: Cast, v: V, to: Ty) -> V {
        self.push(block, to, Op::Cast(op, v))
    }
    pub fn cmp(&mut self, block: usize, pred: u8, a: V, b: V) -> V {
        let t = self.int(1);
        self.push(block, t, Op::Cmp(pred, a, b))
    }
    pub fn select(&mut self, block: usize, c: V, t: V, f: V) -> V {
        let ty = self.type_of(t);
        self.push(block, ty, Op::Select(c, t, f))
    }
    pub fn extract(&mut self, block: usize, agg: V, index: u32) -> V {
        let ty = match &self.types[self.type_of(agg).0 as usize] {
            TypeDef::Struct(_, f) => f[index as usize],
            TypeDef::Array(_, t) => *t,
            t => panic!("extractvalue from {t:?}"),
        };
        self.push(block, ty, Op::Extract(agg, index))
    }
    pub fn call(&mut self, block: usize, f: V, args: Vec<V>) -> V {
        let V::Func(i) = f else {
            panic!("call of a non-function")
        };
        let TypeDef::Func(ret, _) = self.types[self.funcs[i as usize].ty.0 as usize] else {
            unreachable!()
        };
        self.push(block, ret, Op::Call(i, args))
    }

    pub fn phi(&mut self, block: usize, ty: Ty) -> V {
        let i = self.insts.len() as u32;
        self.insts.push(Inst {
            ty,
            op: Op::Phi(Vec::new()),
        });
        self.blocks[block].phis.push(i);
        V::Inst(i)
    }

    pub fn element(&mut self, block: usize, ptr: V, index: V) -> V {
        let TypeDef::Ptr(arr, space) = self.types[self.type_of(ptr).0 as usize] else {
            panic!("element of a non-pointer")
        };
        let TypeDef::Array(_, elem) = self.types[arr.0 as usize] else {
            panic!("element of a non-array")
        };
        let ty = self.ptr_in(elem, space);
        let zero = self.i32(0);
        self.push(block, ty, Op::Gep(arr, ptr, vec![zero, index]))
    }
    pub fn load(&mut self, block: usize, ptr: V) -> V {
        let TypeDef::Ptr(ty, _) = self.types[self.type_of(ptr).0 as usize] else {
            panic!("load from a non-pointer")
        };
        self.push(block, ty, Op::Load(ptr))
    }
    pub fn store(&mut self, block: usize, ptr: V, value: V) {
        let void = self.void();
        self.push(block, void, Op::Store(ptr, value));
    }
    pub fn atomic(&mut self, block: usize, op: Rmw, ptr: V, value: V) -> V {
        let ty = self.type_of(value);
        self.push(block, ty, Op::AtomicRmw(op, ptr, value))
    }

    pub fn cmpxchg(&mut self, block: usize, ptr: V, expected: V, new: V) -> V {
        let (i32t, i1) = (self.type_of(new), self.int(1));
        let pair = self.ty(TypeDef::Struct(None, vec![i32t, i1]));
        let r = self.push(block, pair, Op::CmpXchg(ptr, expected, new));
        self.extract(block, r, 0)
    }

    pub fn set_phi(&mut self, phi: V, incoming: Vec<(V, usize)>) {
        let V::Inst(i) = phi else { panic!() };
        self.insts[i as usize].op = Op::Phi(incoming);
    }
    pub fn terminate(&mut self, block: usize, t: Term) {
        self.blocks[block].term = Some(t);
    }

    pub fn term(&self, block: usize) -> Option<Term> {
        self.blocks[block].term
    }

    pub fn md_str(&mut self, s: &str) -> Md {
        self.mds.push(MdDef::Str(s.into()));
        Md(self.mds.len() as u32 - 1)
    }
    pub fn md_value(&mut self, v: V) -> Md {
        let ty = self.type_of(v);
        self.mds.push(MdDef::Value(ty, v));
        Md(self.mds.len() as u32 - 1)
    }
    pub fn md_node(&mut self, ops: Vec<Option<Md>>) -> Md {
        self.mds.push(MdDef::Node(ops));
        Md(self.mds.len() as u32 - 1)
    }
    pub fn named_md(&mut self, name: &str, nodes: Vec<Md>) {
        self.named.push((name.into(), nodes));
    }

    pub(in crate::ShaderIr::Emit::Bitcode) fn live(&self) -> Vec<bool> {
        let mut live = vec![false; self.insts.len()];
        let mut work: Vec<u32> = Vec::new();
        let mark = |live: &mut [bool], work: &mut Vec<u32>, v: V| {
            if let V::Inst(i) = v
                && !live[i as usize]
            {
                live[i as usize] = true;
                work.push(i);
            }
        };
        for b in &self.blocks {
            for &i in &b.body {
                mark(&mut live, &mut work, V::Inst(i));
            }
            if let Some(Term::CondBr(c, ..)) = b.term {
                mark(&mut live, &mut work, c);
            }
        }
        while let Some(i) = work.pop() {
            for_each_operand(&self.insts[i as usize].op, |v| {
                mark(&mut live, &mut work, v)
            });
        }
        live
    }

    pub fn single_latches(&mut self) {
        let cached = self.split_shared_latches();
        self.unify_latches(cached);
    }

    pub(in crate::ShaderIr::Emit::Bitcode) fn split_shared_latches(&mut self) -> Option<(Vec<usize>, Vec<Vec<usize>>, Vec<usize>)> {
        let (rpo, preds, idom) = self.analyze();
        let dominates = |a: usize, mut b: usize| loop {
            if a == b {
                return true;
            }
            if b == 0 || idom[b] == usize::MAX {
                return false;
            }
            b = idom[b];
        };
        let mut split = false;
        for &u in &rpo {
            let Some(Term::CondBr(c, t, f)) = self.blocks[u].term else {
                continue;
            };
            if t == f || !dominates(t, u) || !dominates(f, u) {
                continue;
            }
            split = true;

            let outer_is_t = dominates(t, f);
            let outer = if outer_is_t { t } else { f };
            let latch = self.new_block();
            self.terminate(latch, Term::Br(outer));
            for p in self.blocks[outer].phis.clone() {
                if let Op::Phi(inc) = &mut self.insts[p as usize].op {
                    for x in inc.iter_mut().filter(|x| x.1 == u) {
                        x.1 = latch;
                    }
                }
            }
            self.blocks[u].term = Some(if outer_is_t {
                Term::CondBr(c, latch, f)
            } else {
                Term::CondBr(c, t, latch)
            });
        }
        (!split).then_some((rpo, preds, idom))
    }

    pub(in crate::ShaderIr::Emit::Bitcode) fn unify_latches(&mut self, cached: Option<(Vec<usize>, Vec<Vec<usize>>, Vec<usize>)>) {
        let (rpo, preds, idom) = cached.unwrap_or_else(|| self.analyze());
        let dominates = |a: usize, mut b: usize| loop {
            if a == b {
                return true;
            }
            if b == 0 || idom[b] == usize::MAX {
                return false;
            }
            b = idom[b];
        };
        for &h in &rpo {
            let mut back: Vec<usize> = preds[h]
                .iter()
                .copied()
                .filter(|&u| dominates(h, u))
                .collect();
            back.sort_unstable();
            back.dedup();
            if back.len() < 2 {
                continue;
            }
            let latch = self.new_block();
            self.terminate(latch, Term::Br(h));
            for p in self.blocks[h].phis.clone() {
                let ty = self.insts[p as usize].ty;
                let Op::Phi(incoming) = self.insts[p as usize].op.clone() else {
                    continue;
                };
                let (round, mut kept): (Vec<_>, Vec<_>) =
                    incoming.into_iter().partition(|x| back.contains(&x.1));
                let Some(&(first, _)) = round.first() else {
                    continue;
                };
                let v = if round.iter().all(|x| x.0 == first) {
                    first
                } else {
                    let q = self.phi(latch, ty);
                    self.set_phi(q, round);
                    q
                };
                kept.push((v, latch));
                self.set_phi(V::Inst(p), kept);
            }
            let to = |b: usize| if b == h { latch } else { b };
            for &u in &back {
                self.blocks[u].term = match self.blocks[u].term {
                    Some(Term::Br(t)) => Some(Term::Br(to(t))),
                    Some(Term::CondBr(c, t, f)) => Some(Term::CondBr(c, to(t), to(f))),
                    other => other,
                };
            }
        }
    }

    
}

#[cfg(test)]
impl Module {
    /// Inspect the actual emitted discard predicates. 2 denotes unknown data;
    /// 0 and 1 are the possible boolean values of constants, phis and comparisons.
    pub(crate) fn test_discard_values(&self) -> Vec<Vec<i64>> {
        use std::collections::BTreeSet;
        fn values(m: &Module, v: V, mut seen: BTreeSet<u32>) -> BTreeSet<i64> {
            if let Some(n) = m.int_value(v) {
                return BTreeSet::from([n & 1]);
            }
            let V::Inst(i) = v else { return BTreeSet::from([2]); };
            if !seen.insert(i) {
                return BTreeSet::new();
            }
            match &m.insts[i as usize].op {
                Op::Phi(xs) => xs.iter()
                    .flat_map(|(v, _)| values(m, *v, seen.clone())).collect(),
                Op::Cmp(Pred::EQ, a, b) | Op::Bin(Bin::Xor, a, b) => {
                    let left = values(m, *a, seen.clone());
                    let right = values(m, *b, seen);
                    if left.contains(&2) || right.contains(&2) {
                        return BTreeSet::from([2]);
                    }
                    let compare = matches!(m.insts[i as usize].op, Op::Cmp(..));
                    left.iter().flat_map(|a| right.iter().map(move |b| {
                        if compare { i64::from(a == b) } else { a ^ b }
                    })).collect()
                }
                _ => BTreeSet::from([2]),
            }
        }
        self.insts.iter().filter_map(|i| match &i.op {
            Op::Call(f, args) if self.funcs[*f as usize].name == "dx.op.discard" =>
                Some(values(self, args[1], BTreeSet::new()).into_iter().collect()),
            _ => None,
        }).collect()
    }
}

impl Module {
    pub(crate) fn predecessors(&self) -> Vec<Vec<usize>> {
        let mut preds = vec![Vec::new(); self.blocks.len()];
        for (from, block) in self.blocks.iter().enumerate() {
            match block.term {
                Some(Term::Br(to)) => preds[to].push(from),
                Some(Term::CondBr(_, a, b)) => {
                    preds[a].push(from);
                    if a != b { preds[b].push(from); }
                }
                _ => {}
            }
        }
        preds
    }
}
