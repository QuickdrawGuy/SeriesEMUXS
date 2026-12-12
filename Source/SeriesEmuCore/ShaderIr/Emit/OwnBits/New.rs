use super::*;

pub(in crate::ShaderIr::Emit::OwnBits) type Why = &'static str;

pub(in crate::ShaderIr::Emit::OwnBits) const USED: Why = "a wave OR used as data";

pub(in crate::ShaderIr::Emit::OwnBits) const NO_LOOP: Why = "a wave OR that steers no loop over its bits";

pub(in crate::ShaderIr::Emit::OwnBits) const SHAPE: Why = "a loop over a wave OR's bits of another shape";

pub(in crate::ShaderIr::Emit::OwnBits) const TEST: Why = "a loop over a wave OR's bits whose lanes do not test their own bit";

pub(in crate::ShaderIr::Emit::OwnBits) const LEAVES: Why = "a value of a round over a wave OR's bits that outlives the round";

pub(in crate::ShaderIr::Emit::OwnBits) const EFFECT: Why = "an effect in a loop over a wave OR's bits outside the lanes' own bits";

pub(in crate::ShaderIr::Emit::OwnBits) const CROSS: Why = "a cross-lane step in a loop over a wave OR's bits outside the lanes' own bits";

pub(in crate::ShaderIr::Emit::OwnBits) const EXIT: Why = "a loop over a wave OR's bits left another way";

pub(in crate::ShaderIr::Emit::OwnBits) const STALE: Why = "a lane's own-bit test used outside its round";

pub(in crate::ShaderIr::Emit::OwnBits) const MASK: Why = "a wave OR over a mask a running lane may be outside";

#[derive(Debug, Default)]
pub(in crate::ShaderIr::Emit) struct OwnBits {
    pub totals: HashSet<Value>,

    pub alike: HashSet<Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::ShaderIr::Emit::OwnBits) enum User {
    Inst(usize, usize),
    Phi(usize, usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::ShaderIr::Emit::OwnBits) enum Arg {
    Val(Value),
    K(u32),
    Other,
}

pub(in crate::ShaderIr::Emit::OwnBits) struct Ctx<'a> {
    pub(in crate::ShaderIr::Emit::OwnBits) p: &'a Program,
    pub(in crate::ShaderIr::Emit::OwnBits) st: &'a Structured,
    pub(in crate::ShaderIr::Emit::OwnBits) users: HashMap<Value, Vec<User>>,

    pub(in crate::ShaderIr::Emit::OwnBits) def: HashMap<Value, (usize, usize)>,

    pub(in crate::ShaderIr::Emit::OwnBits) live: HashSet<Value>,
    pub(in crate::ShaderIr::Emit::OwnBits) idom: Vec<usize>,
    pub(in crate::ShaderIr::Emit::OwnBits) sections: Vec<HashMap<usize, Wave::Section>>,
}

pub(in crate::ShaderIr::Emit::OwnBits) fn used(p: &Program, st: &Structured, b: usize, i: usize) -> Vec<Value> {
    let inst = &p.blocks[b].insts[i];
    let ops = crate::ShaderIr::IrCore::operand_reads(p, inst);
    let guarded = st.guards[b][i].is_some();
    inst.reads
        .iter()
        .filter(|&&(r, _)| match r {
            Reg::S(c) if c == EXEC || c == EXEC + 1 => false,
            Reg::V(_) => ops.contains(&r) || guarded,
            _ => true,
        })
        .map(|r| r.1)
        .collect()
}

pub(in crate::ShaderIr::Emit::OwnBits) fn value(inst: &Inst, op: &Operand) -> Option<Value> {
    match *op {
        Operand::Scalar { code, .. } if code != NULL => inst.read(Reg::S(code)),
        Operand::Vector { reg, .. } => inst.read(Reg::V(reg)),
        _ => None,
    }
}

pub(in crate::ShaderIr::Emit::OwnBits) fn args(inst: &Inst) -> Vec<Arg> {
    let src: &[Operand] = match &inst.fields {
        Fields::Sop { src, .. } => src,
        Fields::Valu(v)
            if v.dpp.is_none()
                && v.sdwa.is_none()
                && v.abs == 0
                && v.neg == 0
                && !v.clamp
                && v.omod == 0 =>
        {
            &v.src
        }
        _ => &[],
    };
    src.iter()
        .map(|o| match (value(inst, o), o) {
            (Some(v), _) => Arg::Val(v),
            (None, &Operand::Const(c)) => {
                crate::ShaderIr::Resource::inline(c).map_or(Arg::Other, Arg::K)
            }
            (None, &Operand::Literal(x)) => Arg::K(x),
            _ => Arg::Other,
        })
        .collect()
}

pub(in crate::ShaderIr::Emit::OwnBits) fn other(inst: &Inst, a: Value) -> Option<Arg> {
    match args(inst)[..] {
        [Arg::Val(x), o] if x == a => Some(o),
        [o, Arg::Val(x)] if x == a => Some(o),
        _ => None,
    }
}

pub(in crate::ShaderIr::Emit::OwnBits) fn result(inst: &Inst) -> Option<Value> {
    let mut w = inst.writes.iter().filter(|w| w.0 != Reg::Scc);
    match (w.next(), w.next()) {
        (Some(&(_, v)), None) => Some(v),
        _ => None,
    }
}

pub(in crate::ShaderIr::Emit::OwnBits) fn effect(inst: &Inst) -> bool {
    let name = inst.name();
    matches!(inst.fields, Fields::Exp { .. })
        || matches!(inst.fields, Fields::Flat { .. }) && !name.starts_with("global_load_")
        || name.contains("store")
        || name.contains("atomic")
        || matches!(inst.fields, Fields::Ds { .. })
            && !(name.starts_with("ds_read")
                || name.starts_with("ds_swizzle")
                || name.contains("permute"))
        || matches!(name, "s_barrier" | "s_sendmsg" | "s_sendmsghalt")
}

impl Ctx<'_> {
    pub(in crate::ShaderIr::Emit::OwnBits) fn new<'a>(p: &'a Program, st: &'a Structured) -> Ctx<'a> {
        let mut users: HashMap<Value, Vec<User>> = HashMap::new();
        let mut def = HashMap::new();
        let mut live: HashSet<Value> = HashSet::new();
        for (b, block) in p.blocks.iter().enumerate() {
            for (k, phi) in block.phis.iter().enumerate() {
                for &a in &phi.args {
                    users.entry(a).or_default().push(User::Phi(b, k));
                }
            }
            for (i, inst) in block.insts.iter().enumerate() {
                for v in used(p, st, b, i) {
                    users.entry(v).or_default().push(User::Inst(b, i));
                    live.insert(v);
                }
                for &(_, w) in &inst.writes {
                    def.insert(w, (b, i));
                }
            }
        }

        let mut changed = true;
        while changed {
            changed = false;
            for block in &p.blocks {
                for phi in &block.phis {
                    if live.contains(&phi.value) {
                        for &a in &phi.args {
                            changed |= live.insert(a);
                        }
                    }
                }
            }
        }
        let order = crate::ShaderIr::IrCore::reverse_postorder(&p.blocks);
        let mut index = vec![usize::MAX; p.blocks.len()];
        for (n, &b) in order.iter().enumerate() {
            index[b] = n;
        }
        let idom = crate::ShaderIr::IrCore::idoms(&p.blocks, &order, &index);
        let sections = (0..p.blocks.len()).map(|b| Wave::sections(p, b)).collect();
        Ctx {
            p,
            st,
            users,
            def,
            live,
            idom,
            sections,
        }
    }

    pub(in crate::ShaderIr::Emit::OwnBits) fn inst(&self, u: (usize, usize)) -> &Inst {
        &self.p.blocks[u.0].insts[u.1]
    }

    pub(in crate::ShaderIr::Emit::OwnBits) fn at(&self, u: (usize, usize)) -> usize {
        self.inst(u).machine.offset
    }

    pub(in crate::ShaderIr::Emit::OwnBits) fn dominates(&self, a: usize, mut b: usize) -> bool {
        loop {
            if a == b {
                return true;
            }
            let d = self.idom.get(b).copied().unwrap_or(usize::MAX);
            if d == b || d == usize::MAX {
                return false;
            }
            b = d;
        }
    }

    pub(in crate::ShaderIr::Emit::OwnBits) fn readers(&self, v: Value) -> Vec<(usize, usize)> {
        let mut out: Vec<(usize, usize)> = self
            .users
            .get(&v)
            .into_iter()
            .flatten()
            .filter_map(|u| match *u {
                User::Inst(b, i) => Some((b, i)),
                User::Phi(..) => None,
            })
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    pub(in crate::ShaderIr::Emit::OwnBits) fn joins(&self, v: Value) -> Vec<(usize, usize)> {
        let mut out: Vec<(usize, usize)> = self
            .users
            .get(&v)
            .into_iter()
            .flatten()
            .filter_map(|u| match *u {
                User::Phi(b, k) if self.live.contains(&self.p.blocks[b].phis[k].value) => {
                    Some((b, k))
                }
                _ => None,
            })
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    pub(in crate::ShaderIr::Emit::OwnBits) fn natural_loop(&self, h: usize) -> Vec<bool> {
        let mut inside = vec![false; self.p.blocks.len()];
        let mut work: Vec<usize> = self.p.blocks[h]
            .preds
            .iter()
            .copied()
            .filter(|&q| self.dominates(h, q))
            .collect();
        if work.is_empty() {
            return inside;
        }
        inside[h] = true;
        while let Some(b) = work.pop() {
            if inside[b] {
                continue;
            }
            inside[b] = true;
            work.extend(self.p.blocks[b].preds.iter().copied());
        }
        inside
    }

    pub(in crate::ShaderIr::Emit::OwnBits) fn implied(&self, b: Bool, a: Atom, memo: &mut HashMap<Bool, bool>) -> bool {
        if b == Bool::FALSE {
            return true;
        }
        if let Some(&r) = memo.get(&b) {
            return r;
        }
        let r = match self.st.bools.node(b) {
            None => false,
            Some((x, lo, _)) if x == a => lo == Bool::FALSE,
            Some((_, lo, hi)) => self.implied(lo, a, memo) && self.implied(hi, a, memo),
        };
        memo.insert(b, r);
        r
    }

    pub(in crate::ShaderIr::Emit::OwnBits) fn branch(&self, scc: Value) -> Option<((usize, usize), usize, usize)> {
        let [u] = self.readers(scc)[..] else {
            return None;
        };
        let Exit::Branch { taken, not_taken } = self.p.blocks[u.0].exit else {
            return None;
        };
        if u.1 + 1 != self.p.blocks[u.0].insts.len() {
            return None;
        }
        match self.inst(u).name() {
            "s_cbranch_scc1" => Some((u, taken, not_taken)),
            "s_cbranch_scc0" => Some((u, not_taken, taken)),
            _ => None,
        }
    }

    
}
