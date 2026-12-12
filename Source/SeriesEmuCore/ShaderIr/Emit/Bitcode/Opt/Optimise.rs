use super::*;

impl Module {
    pub(crate) fn optimise(&mut self, passes: u32) {
        let run_merge = passes & (FOLD | REUSE | FACTS | LOADS | FIXED) != 0;
        let run_licm = passes & LICM != 0;
        let run_dead = passes & DEAD != 0;
        if !run_merge && !run_licm && !run_dead {
            return;
        }
        let info = FuncInfo::of(self);
        if (run_merge || run_licm) && !self.blocks.is_empty() {
            let mut tree = Some(self.dominator_tree());
            for _ in 0..4 {
                let mut changed = false;
                if run_merge {
                    let t = tree.get_or_insert_with(|| self.dominator_tree());
                    changed |= self.merge(passes, &info, t);
                    if passes & FOLD != 0 && self.prune() {
                        changed = true;
                        tree = None;
                    }
                }
                if run_licm {
                    let t = tree.get_or_insert_with(|| self.dominator_tree());
                    let (hoisted, split) = self.licm(&info.effects, t);
                    if hoisted {
                        changed = true;
                    }
                    if split {
                        tree = None;
                    }
                }
                if !changed {
                    break;
                }
            }
        }
        if run_dead {
            self.drop_dead(&info.effects);
        }
    }

    pub(in crate::ShaderIr::Emit::Bitcode) fn reached(&self) -> Vec<bool> {
        let mut seen = vec![false; self.blocks.len()];
        if self.blocks.is_empty() {
            return seen;
        }
        let mut stack = vec![0usize];
        seen[0] = true;
        while let Some(b) = stack.pop() {
            for &s in successors(self.blocks[b].term).iter() {
                if !seen[s] {
                    seen[s] = true;
                    stack.push(s);
                }
            }
        }
        seen
    }

    pub(in crate::ShaderIr::Emit::Bitcode::Opt) fn dominator_tree(&self) -> Tree {
        let n = self.blocks.len();
        let succs = |b: usize| successors(self.blocks[b].term);

        let mut seen = vec![false; n];
        let mut post = Vec::new();
        let mut stack = vec![(0usize, 0usize)];
        seen[0] = true;
        while let Some(top) = stack.last_mut() {
            let (b, k) = *top;
            top.1 += 1;
            match succs(b).get(k) {
                Some(&s) if !seen[s] => {
                    seen[s] = true;
                    stack.push((s, 0));
                }
                Some(_) => {}
                None => {
                    post.push(b);
                    stack.pop();
                }
            }
        }
        post.reverse();
        let order = post;
        let mut number = vec![usize::MAX; n];
        for (k, &b) in order.iter().enumerate() {
            number[b] = k;
        }
        let mut preds = vec![Vec::new(); n];
        for &b in &order {
            for &s in succs(b).iter() {
                preds[s].push(b);
            }
        }

        let mut idom = vec![usize::MAX; n];
        idom[0] = 0;
        let mut changed = true;
        while changed {
            changed = false;
            for &b in &order[1..] {
                let mut new = usize::MAX;
                for &p in &preds[b] {
                    if idom[p] == usize::MAX {
                        continue;
                    }
                    if new == usize::MAX {
                        new = p;
                        continue;
                    }
                    let (mut x, mut y) = (p, new);
                    while x != y {
                        while number[x] > number[y] {
                            x = idom[x];
                        }
                        while number[y] > number[x] {
                            y = idom[y];
                        }
                    }
                    new = x;
                }
                if idom[b] != new {
                    idom[b] = new;
                    changed = true;
                }
            }
        }
        let mut children = vec![Vec::new(); n];
        for &b in &order[1..] {
            children[idom[b]].push(b);
        }
        Tree {
            order,
            children,
            preds,
            idom,
        }
    }

    pub(in crate::ShaderIr::Emit::Bitcode::Opt) fn learn(&self, v: V, holds: bool, facts: &mut Facts, trails: &mut Trails, depth: u32) {
        let V::Inst(i) = v else { return };
        if facts.bits.contains_key(&v) {
            return;
        }
        facts.bits.insert(v, holds);
        trails.bits.push(v);
        if depth == 0 {
            return;
        }
        match self.insts[i as usize].op {
            Op::Bin(Bin::And, a, b) if holds => {
                self.learn(a, true, facts, trails, depth - 1);
                self.learn(b, true, facts, trails, depth - 1);
            }
            Op::Bin(Bin::Or, a, b) if !holds => {
                self.learn(a, false, facts, trails, depth - 1);
                self.learn(b, false, facts, trails, depth - 1);
            }
            Op::Bin(Bin::Xor, a, b) => {
                let (x, k) = match (self.int_k(a), self.int_k(b)) {
                    (None, Some((1, k))) => (a, k),
                    (Some((1, k)), None) => (b, k),
                    _ => return,
                };
                self.learn(x, holds != (k != 0), facts, trails, depth - 1);
            }

            Op::Cmp(p, a, b) => {
                let key = (opposite(p), a, b);
                if let std::collections::hash_map::Entry::Vacant(e) = facts.compares.entry(key) {
                    e.insert(!holds);
                    trails.compares.push(key);
                }
            }
            _ => {}
        }
    }

    pub(in crate::ShaderIr::Emit::Bitcode::Opt) fn int_bits(&self, ty: Ty) -> Option<u32> {
        match self.types[ty.0 as usize] {
            TypeDef::Int(bits) => Some(bits),
            _ => None,
        }
    }

    pub(in crate::ShaderIr::Emit::Bitcode::Opt) fn int_k(&self, v: V) -> Option<(u32, u64)> {
        let V::Const(i) = v else { return None };
        let (ty, Const::Int(x)) = &self.consts[i as usize] else {
            return None;
        };
        let bits = self.int_bits(*ty)?;
        Some((bits, *x as u64 & mask(bits)))
    }

    pub(crate) fn float_k(&self, v: V) -> Option<f32> {
        self.float_k_in(v, 4)
    }

    pub(in crate::ShaderIr::Emit::Bitcode::Opt) fn float_k_in(&self, v: V, depth: u32) -> Option<f32> {
        match v {
            V::Const(i) => match &self.consts.get(i as usize)?.1 {
                Const::Float(bits) => Some(f32::from_bits(*bits)),
                _ => None,
            },
            V::Inst(i) => {
                let depth = depth.checked_sub(1)?;
                let inst = self.insts.get(i as usize)?;
                if self.types.get(inst.ty.0 as usize) != Some(&TypeDef::Float) {
                    return None;
                }
                match &inst.op {
                    Op::Cast(Cast::Bitcast, x) => {
                        if let Some((bits, k)) = self.int_k(*x) {
                            (bits == 32).then_some(f32::from_bits(k as u32))
                        } else if let V::Inst(j) = *x
                            && let Some(inner) = self.insts.get(j as usize)
                            && let Op::Cast(Cast::Bitcast, y) = inner.op
                            && self.type_of(y) == inst.ty
                        {
                            self.float_k_in(y, depth)
                        } else {
                            None
                        }
                    }
                    Op::Bin(Bin::Sub, z, x) => {
                        let zk = self.float_k_in(*z, depth)?;
                        if zk.to_bits() == 0x8000_0000 {
                            let xk = self.float_k_in(*x, depth)?;
                            Some(f32::from_bits(xk.to_bits() ^ 0x8000_0000))
                        } else {
                            None
                        }
                    }
                    Op::Call(_, args)
                        if args.len() == 2 && self.int_k(args[0]).is_some_and(|(_, c)| c == 6) =>
                    {
                        let xk = self.float_k_in(args[1], depth)?;
                        Some(f32::from_bits(xk.to_bits() & 0x7FFF_FFFF))
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    pub(crate) fn bounded(&self, v: V, depth: u32) -> Option<f32> {
        if let Some(k) = self.float_k(v) {
            return k.is_finite().then(|| k.abs().max(1e-30).log2().ceil());
        }
        let V::Inst(i) = v else { return None };
        let inst = self.insts.get(i as usize)?;
        if self.types.get(inst.ty.0 as usize) != Some(&TypeDef::Float) {
            return None;
        }
        let depth = depth.checked_sub(1)?;
        let of = |x: V| self.bounded(x, depth);

        let held = |b: f32| (b < 126.0).then_some(b);
        match &inst.op {
            Op::Cast(Cast::UiToFp | Cast::SiToFp, x) => {
                let bits = self.int_bits(self.type_of(*x))?;
                (bits <= 64).then_some(bits as f32)
            }
            Op::Cast(Cast::Bitcast, x) => match *x {
                V::Inst(j) => match self.insts.get(j as usize)?.op {
                    Op::Cast(Cast::Bitcast, y) if self.type_of(y) == inst.ty => of(y),
                    _ => None,
                },
                _ => None,
            },
            Op::Bin(Bin::Mul, a, b) => held(of(*a)? + of(*b)?),
            Op::Bin(Bin::Add | Bin::Sub, a, b) => held(of(*a)?.max(of(*b)?) + 1.0),
            Op::Select(_, a, b) => Some(of(*a)?.max(of(*b)?)),
            Op::Call(_, args) => {
                let (_, code) = self.int_k(*args.first()?)?;
                match (code, &args[1..]) {
                    (7, [_]) => Some(0.0),

                    (6, [x]) => of(*x),

                    (22 | 12 | 13, [x]) => of(*x).map(|_| 0.0),

                    (26..=29, [x]) => held(of(*x)?.max(0.0) + 1.0),

                    (35 | 36, [a, b]) => match (of(*a), of(*b)) {
                        (Some(x), Some(y)) => Some(x.max(y)),
                        _ => {
                            let other = if code == 35 { 36 } else { 35 };
                            let (inner, k) = if self.float_k(*b).is_some() {
                                (*a, *b)
                            } else {
                                (*b, *a)
                            };
                            let kb = self.float_k(k).and_then(|_| of(k))?;
                            let V::Inst(j) = inner else { return None };
                            let inner_inst = self.insts.get(j as usize)?;
                            if self.types.get(inner_inst.ty.0 as usize) != Some(&TypeDef::Float) {
                                return None;
                            }
                            let Op::Call(_, inner_args) = &inner_inst.op else {
                                return None;
                            };
                            if inner_args.len() != 3 {
                                return None;
                            }
                            let (_, inner_code) = self.int_k(*inner_args.first()?)?;
                            if inner_code != other {
                                return None;
                            }
                            let low = inner_args[1..]
                                .iter()
                                .find(|x| self.float_k(**x).is_some_and(f32::is_finite))?;
                            Some(kb.max(of(*low)?))
                        }
                    },

                    (46, [a, b, c]) => held((of(*a)? + of(*b)?).max(of(*c)?) + 1.0),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    pub(in crate::ShaderIr::Emit::Bitcode::Opt) fn k(&mut self, ty: Ty, bits: u32, x: u64) -> V {
        self.int_const(ty, signed(bits, x & mask(bits)))
    }

    pub(in crate::ShaderIr::Emit::Bitcode::Opt) fn simplify(&mut self, i: u32, changed: &mut bool) -> Option<V> {
        let ty = self.insts[i as usize].ty;
        match self.insts[i as usize].op {
            Op::Bin(op, a, b) => {
                let bits = self.int_bits(ty)?;
                let (ka, kb) = (self.int_k(a).map(|k| k.1), self.int_k(b).map(|k| k.1));
                let all = mask(bits);
                if let (Some(x), Some(y)) = (ka, kb) {
                    let amount = u32::try_from(y).ok().filter(|&y| y < bits);
                    let r = match op {
                        Bin::Add => x.wrapping_add(y),
                        Bin::Sub => x.wrapping_sub(y),
                        Bin::Mul => x.wrapping_mul(y),
                        Bin::And => x & y,
                        Bin::Or => x | y,
                        Bin::Xor => x ^ y,
                        Bin::Shl => x << amount?,
                        Bin::LShr => x >> amount?,
                        Bin::AShr => (signed(bits, x) >> amount?) as u64,
                        Bin::UDiv if y != 0 => x / y,
                        Bin::URem if y != 0 => x % y,
                        _ => return None,
                    };
                    return Some(self.k(ty, bits, r));
                }
                match (op, ka, kb) {
                    (
                        Bin::Add | Bin::Sub | Bin::Or | Bin::Xor | Bin::Shl | Bin::LShr | Bin::AShr,
                        _,
                        Some(0),
                    ) => Some(a),
                    (Bin::Add | Bin::Or | Bin::Xor, Some(0), _) => Some(b),
                    (Bin::Mul | Bin::UDiv, _, Some(1)) => Some(a),
                    (Bin::Mul, Some(1), _) => Some(b),
                    (Bin::Mul | Bin::And, _, Some(0)) => Some(b),
                    (Bin::Mul | Bin::And, Some(0), _) => Some(a),
                    (Bin::And, _, Some(m)) if m == all => Some(a),
                    (Bin::And, Some(m), _) if m == all => Some(b),
                    (Bin::Or, _, Some(m)) if m == all => Some(b),
                    (Bin::Or, Some(m), _) if m == all => Some(a),
                    (Bin::And | Bin::Or, _, _) if a == b => Some(a),
                    _ => None,
                }
            }
            Op::Cmp(p, a, b) if p <= Pred::TRUE => {
                let (V::Const(x), V::Const(y)) = (a, b) else {
                    return None;
                };
                let (Const::Float(x), Const::Float(y)) =
                    (&self.consts[x as usize].1, &self.consts[y as usize].1)
                else {
                    return None;
                };
                let (x, y) = (f32::from_bits(*x), f32::from_bits(*y));
                let unordered = x.is_nan() || y.is_nan();

                let holds = if unordered {
                    p & 8 != 0
                } else {
                    (p & 1 != 0 && x == y) || (p & 2 != 0 && x > y) || (p & 4 != 0 && x < y)
                };
                Some(self.bool(holds))
            }
            Op::Cmp(p, a, b) => {
                if !(Pred::EQ..=Pred::SLE).contains(&p) {
                    return None;
                }
                let holds = |x: u64, y: u64, bits: u32| {
                    let (sx, sy) = (signed(bits, x), signed(bits, y));
                    match p {
                        Pred::EQ => x == y,
                        Pred::NE => x != y,
                        Pred::IUGT => x > y,
                        Pred::IUGE => x >= y,
                        Pred::IULT => x < y,
                        Pred::IULE => x <= y,
                        Pred::SGT => sx > sy,
                        Pred::SGE => sx >= sy,
                        Pred::SLT => sx < sy,
                        _ => sx <= sy,
                    }
                };
                if let (Some((bits, x)), Some((_, y))) = (self.int_k(a), self.int_k(b)) {
                    return Some(self.bool(holds(x, y, bits)));
                }
                if a == b {
                    return Some(self.bool(holds(0, 0, 32)));
                }

                if p == Pred::NE
                    && self.int_k(b).is_some_and(|k| k.1 == 0)
                    && let V::Inst(z) = a
                    && let Op::Cast(Cast::ZExt, x) = self.insts[z as usize].op
                    && self.type_of(x) == ty
                {
                    return Some(x);
                }
                None
            }
            Op::Select(c, mut t, mut f) => {
                if let Some((_, c)) = self.int_k(c) {
                    return Some(if c != 0 { t } else { f });
                }

                let mut inner = false;
                while let V::Inst(x) = t
                    && let Op::Select(c2, t2, _) = self.insts[x as usize].op
                    && c2 == c
                {
                    (t, inner) = (t2, true);
                }
                while let V::Inst(x) = f
                    && let Op::Select(c2, _, f2) = self.insts[x as usize].op
                    && c2 == c
                {
                    (f, inner) = (f2, true);
                }
                if t == f {
                    return Some(t);
                }
                if self.int_bits(ty) == Some(1)
                    && self.int_k(t).is_some_and(|k| k.1 == 1)
                    && self.int_k(f).is_some_and(|k| k.1 == 0)
                {
                    return Some(c);
                }
                if inner {
                    self.insts[i as usize].op = Op::Select(c, t, f);
                    *changed = true;
                }
                None
            }
            Op::Cast(op, x) => {
                let from = self.type_of(x);
                let through = match x {
                    V::Inst(y) => match self.insts[y as usize].op {
                        Op::Cast(op2, z) => Some((op2, z)),
                        _ => None,
                    },
                    _ => None,
                };
                match op {
                    Cast::Bitcast => {
                        if from == ty {
                            return Some(x);
                        }

                        if let Some((Cast::Bitcast, z)) = through
                            && self.type_of(z) == ty
                        {
                            return Some(z);
                        }
                        let V::Const(c) = x else { return None };
                        let to_float = matches!(self.types[ty.0 as usize], TypeDef::Float);
                        match self.consts[c as usize].1 {
                            Const::Int(bits) if to_float && self.int_bits(from) == Some(32) => {
                                Some(self.f32(bits as u32))
                            }
                            Const::Float(bits) if self.int_bits(ty) == Some(32) => {
                                Some(self.int_const(ty, i64::from(bits as i32)))
                            }
                            _ => None,
                        }
                    }
                    Cast::ZExt | Cast::SExt | Cast::Trunc => {
                        let to = self.int_bits(ty)?;
                        if let Some((bits, k)) = self.int_k(x) {
                            let k = if op == Cast::SExt {
                                signed(bits, k) as u64
                            } else {
                                k
                            };
                            return Some(self.k(ty, to, k));
                        }

                        if op == Cast::Trunc
                            && let Some((Cast::ZExt | Cast::SExt, z)) = through
                            && self.type_of(z) == ty
                        {
                            return Some(z);
                        }
                        None
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    pub(in crate::ShaderIr::Emit::Bitcode::Opt) fn class(&self, effects: &[Effect], i: u32) -> Effect {
        match &self.insts[i as usize].op {
            Op::Bin(..)
            | Op::Cast(..)
            | Op::Cmp(..)
            | Op::Select(..)
            | Op::Extract(..)
            | Op::Gep(..) => Effect::Pure,
            Op::Load(p) => {
                let base = match *p {
                    V::Inst(g) => match &self.insts[g as usize].op {
                        Op::Gep(_, base, _) => *base,
                        _ => *p,
                    },
                    _ => *p,
                };
                match base {
                    V::Global(g) if self.globals[g as usize].init.is_some() => Effect::Pure,
                    _ => Effect::Reads,
                }
            }
            Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => Effect::Writes,
            Op::Phi(_) => Effect::Lanes,
            Op::Call(f, _) => effects[*f as usize],
        }
    }

    
}
