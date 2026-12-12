use super::*;

pub const DEAD: u32 = 1;

pub const FOLD: u32 = 2;

pub const REUSE: u32 = 4;

pub const FACTS: u32 = 8;

pub const LOADS: u32 = 16;

pub const FIXED: u32 = 64;

pub const LICM: u32 = 128;

pub const FIRST: u32 = 32;

pub const MODULE: u32 = DEAD | FOLD | REUSE | FACTS | LOADS | FIXED | LICM;

pub const ALL: u32 = MODULE | FIRST;

pub(in crate::ShaderIr::Emit::Bitcode::Opt) fn parse_licm_cbuf(primary: Option<&std::ffi::OsStr>, fallback: Option<&std::ffi::OsStr>) -> u32 {
    let Some(raw) = primary.or(fallback).and_then(|s| s.to_str()) else {
        return 1;
    };
    let trimmed = raw.trim();
    match trimmed.to_ascii_lowercase().as_str() {
        "0" | "off" | "false" => 0,
        "1" | "on" | "true" => 1,
        _ => trimmed.parse::<u32>().unwrap_or(1),
    }
}

pub(in crate::ShaderIr::Emit::Bitcode::Opt) fn licm_cbuf() -> u32 {
    #[cfg(test)]
    if let Some(level) = TEST_LICM_CBUF.get() {
        return level;
    }
    static LEVEL: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *LEVEL.get_or_init(|| {
        parse_licm_cbuf(
            None::<std::ffi::OsString>.as_deref(),
            None::<std::ffi::OsString>.as_deref(),
        )
    })
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Usage {
    pub wave_ops: bool,

    pub int64: bool,

    pub typed_uav_loads: bool,

    pub heap_views: bool,

    pub heap_samplers: bool,

    pub atomic64: bool,

    pub raytracing_tier_1_1: bool,
}

pub(in crate::ShaderIr::Emit::Bitcode::Opt) struct FuncInfo {
    pub(in crate::ShaderIr::Emit::Bitcode::Opt) effects: Vec<Effect>,
    pub(in crate::ShaderIr::Emit::Bitcode::Opt) buf_writes: Vec<bool>,
    pub(in crate::ShaderIr::Emit::Bitcode::Opt) buf_loads: Vec<bool>,
    pub(in crate::ShaderIr::Emit::Bitcode::Opt) annotate_fn: Option<u32>,
    pub(in crate::ShaderIr::Emit::Bitcode::Opt) binding_fn: Option<u32>,
}

impl FuncInfo {
    pub(in crate::ShaderIr::Emit::Bitcode::Opt) fn of(m: &Module) -> Self {
        let mut effects = Vec::with_capacity(m.funcs.len());
        let mut buf_writes = Vec::with_capacity(m.funcs.len());
        let mut buf_loads = Vec::with_capacity(m.funcs.len());
        let mut annotate_fn = None;
        let mut binding_fn = None;
        for (idx, f) in m.funcs.iter().enumerate() {
            effects.push(effect(f));
            let name = f.name.as_str();
            let short = name.strip_prefix("dx.op.").unwrap_or(name);
            buf_writes.push(
                short.starts_with("bufferStore")
                    || short.starts_with("rawBufferStore")
                    || short.starts_with("atomic"),
            );
            buf_loads.push(short.starts_with("rawBufferLoad") || short.starts_with("bufferLoad"));
            if name == "dx.op.annotateHandle" {
                annotate_fn = Some(idx as u32);
            } else if name == "dx.op.createHandleFromBinding" {
                binding_fn = Some(idx as u32);
            }
        }
        Self {
            effects,
            buf_writes,
            buf_loads,
            annotate_fn,
            binding_fn,
        }
    }
}

#[inline]
pub(in crate::ShaderIr::Emit::Bitcode::Opt) fn norm_bin(m: &Module, ty: Ty, op: Bin, a: V, b: V) -> (V, V) {
    let commutes = matches!(op, Bin::Add | Bin::Mul | Bin::And | Bin::Or | Bin::Xor)
        && m.int_bits(ty).is_some();
    if commutes && b < a { (b, a) } else { (a, b) }
}

pub(in crate::ShaderIr::Emit::Bitcode::Opt) fn inst_hash(m: &Module, i: u32) -> Option<u32> {
    let inst = &m.insts[i as usize];
    let mut h = Fx::default();
    match &inst.op {
        Op::Bin(op, a, b) => {
            let (a, b) = norm_bin(m, inst.ty, *op, *a, *b);
            0u8.hash(&mut h);
            (*op as u8).hash(&mut h);
            a.hash(&mut h);
            b.hash(&mut h);
        }
        Op::Cast(op, v) => {
            1u8.hash(&mut h);
            (*op as u8).hash(&mut h);
            inst.ty.hash(&mut h);
            v.hash(&mut h);
        }
        Op::Cmp(p, a, b) => {
            2u8.hash(&mut h);
            p.hash(&mut h);
            a.hash(&mut h);
            b.hash(&mut h);
        }
        Op::Select(c, t, f) => {
            3u8.hash(&mut h);
            c.hash(&mut h);
            t.hash(&mut h);
            f.hash(&mut h);
        }
        Op::Extract(a, n) => {
            4u8.hash(&mut h);
            a.hash(&mut h);
            n.hash(&mut h);
        }
        Op::Call(f, args) => {
            5u8.hash(&mut h);
            f.hash(&mut h);
            args.hash(&mut h);
        }
        Op::Gep(ty, p, idx) => {
            6u8.hash(&mut h);
            ty.hash(&mut h);
            p.hash(&mut h);
            idx.hash(&mut h);
        }
        Op::Load(p) => {
            7u8.hash(&mut h);
            p.hash(&mut h);
        }
        _ => return None,
    }
    let full = h.finish();
    Some((full ^ (full >> 32)) as u32)
}

pub(in crate::ShaderIr::Emit::Bitcode::Opt) fn inst_eq(m: &Module, a: u32, b: u32) -> bool {
    let ia = &m.insts[a as usize];
    let ib = &m.insts[b as usize];
    match (&ia.op, &ib.op) {
        (Op::Bin(oa, xa, ya), Op::Bin(ob, xb, yb)) => {
            *oa == *ob && norm_bin(m, ia.ty, *oa, *xa, *ya) == norm_bin(m, ib.ty, *ob, *xb, *yb)
        }
        (Op::Cast(oa, va), Op::Cast(ob, vb)) => *oa == *ob && ia.ty == ib.ty && *va == *vb,
        (Op::Cmp(pa, xa, ya), Op::Cmp(pb, xb, yb)) => *pa == *pb && *xa == *xb && *ya == *yb,
        (Op::Select(ca, ta, fa), Op::Select(cb, tb, fb)) => *ca == *cb && *ta == *tb && *fa == *fb,
        (Op::Extract(va, na), Op::Extract(vb, nb)) => *va == *vb && *na == *nb,
        (Op::Call(fa, aa), Op::Call(fb, ab)) => *fa == *fb && aa == ab,
        (Op::Gep(ta, pa, ia_idx), Op::Gep(tb, pb, ib_idx)) => {
            *ta == *tb && *pa == *pb && ia_idx == ib_idx
        }
        (Op::Load(pa), Op::Load(pb)) => *pa == *pb,
        _ => false,
    }
}

pub(in crate::ShaderIr::Emit::Bitcode::Opt) struct InstTable {
    pub(in crate::ShaderIr::Emit::Bitcode::Opt) slots: Vec<(u32, u32)>,
    pub(in crate::ShaderIr::Emit::Bitcode::Opt) len: usize,
}

impl InstTable {
    pub(in crate::ShaderIr::Emit::Bitcode::Opt) const EMPTY: u32 = u32::MAX;

    pub(in crate::ShaderIr::Emit::Bitcode::Opt) fn new() -> Self {
        Self {
            slots: Vec::new(),
            len: 0,
        }
    }

    pub(in crate::ShaderIr::Emit::Bitcode::Opt) fn grow(&mut self) {
        let new_cap = (self.slots.len() * 2).max(64);
        let mask = new_cap - 1;
        let mut next = vec![(Self::EMPTY, 0u32); new_cap];
        for &(inst, hash) in &self.slots {
            if inst != Self::EMPTY {
                let mut idx = (hash as usize) & mask;
                while next[idx].0 != Self::EMPTY {
                    idx = (idx + 1) & mask;
                }
                next[idx] = (inst, hash);
            }
        }
        self.slots = next;
    }

    pub(in crate::ShaderIr::Emit::Bitcode::Opt) fn insert_or_get(&mut self, m: &Module, i: u32, hash: u32) -> Option<u32> {
        if self.len * 2 >= self.slots.len() {
            self.grow();
        }
        let mask = self.slots.len() - 1;
        let mut idx = (hash as usize) & mask;
        loop {
            let (cur, cur_h) = self.slots[idx];
            if cur == Self::EMPTY {
                self.slots[idx] = (i, hash);
                self.len += 1;
                return None;
            }
            if cur_h == hash && inst_eq(m, cur, i) {
                return Some(cur);
            }
            idx = (idx + 1) & mask;
        }
    }

    pub(in crate::ShaderIr::Emit::Bitcode::Opt) fn remove_exact(&mut self, i: u32, hash: u32) {
        let mask = self.slots.len() - 1;
        let mut idx = (hash as usize) & mask;
        while self.slots[idx].0 != i {
            idx = (idx + 1) & mask;
        }
        self.len -= 1;
        let mut hole = idx;
        loop {
            idx = (idx + 1) & mask;
            let (cur, cur_h) = self.slots[idx];
            if cur == Self::EMPTY {
                self.slots[hole] = (Self::EMPTY, 0);
                break;
            }
            let ideal = (cur_h as usize) & mask;
            if (hole.wrapping_sub(ideal) & mask) < (idx.wrapping_sub(ideal) & mask) {
                self.slots[hole] = (cur, cur_h);
                hole = idx;
            }
        }
    }
}

pub(in crate::ShaderIr::Emit::Bitcode::Opt) struct ReadTable {
    pub(in crate::ShaderIr::Emit::Bitcode::Opt) slots: Vec<(u32, u32, u32)>,
    pub(in crate::ShaderIr::Emit::Bitcode::Opt) epoch: u32,
    pub(in crate::ShaderIr::Emit::Bitcode::Opt) len: usize,
}

impl ReadTable {
    pub(in crate::ShaderIr::Emit::Bitcode::Opt) fn new() -> Self {
        Self {
            slots: Vec::new(),
            epoch: 1,
            len: 0,
        }
    }

    pub(in crate::ShaderIr::Emit::Bitcode::Opt) fn clear(&mut self) {
        if self.len == 0 {
            return;
        }
        self.len = 0;
        self.epoch = self.epoch.wrapping_add(1);
        if self.epoch == 0 {
            self.epoch = 1;
            self.slots.fill((0, 0, 0));
        }
    }

    pub(in crate::ShaderIr::Emit::Bitcode::Opt) fn grow(&mut self) {
        let new_cap = (self.slots.len() * 2).max(32);
        let mask = new_cap - 1;
        let cur_epoch = self.epoch;
        let mut next = vec![(0u32, 0u32, 0u32); new_cap];
        for &(g, inst, hash) in &self.slots {
            if g == cur_epoch {
                let mut idx = (hash as usize) & mask;
                while next[idx].0 == cur_epoch {
                    idx = (idx + 1) & mask;
                }
                next[idx] = (cur_epoch, inst, hash);
            }
        }
        self.slots = next;
    }

    pub(in crate::ShaderIr::Emit::Bitcode::Opt) fn insert_or_get(&mut self, m: &Module, i: u32, hash: u32) -> Option<u32> {
        if self.len * 2 >= self.slots.len() {
            self.grow();
        }
        let mask = self.slots.len() - 1;
        let cur_epoch = self.epoch;
        let mut idx = (hash as usize) & mask;
        loop {
            let (g, cur, cur_h) = self.slots[idx];
            if g != cur_epoch {
                self.slots[idx] = (cur_epoch, i, hash);
                self.len += 1;
                return None;
            }
            if cur_h == hash && inst_eq(m, cur, i) {
                return Some(cur);
            }
            idx = (idx + 1) & mask;
        }
    }
}

pub(in crate::ShaderIr::Emit::Bitcode::Opt) struct Tree {
    pub(in crate::ShaderIr::Emit::Bitcode::Opt) order: Vec<usize>,
    pub(in crate::ShaderIr::Emit::Bitcode::Opt) children: Vec<Vec<usize>>,

    pub(in crate::ShaderIr::Emit::Bitcode::Opt) preds: Vec<Vec<usize>>,

    pub(in crate::ShaderIr::Emit::Bitcode::Opt) idom: Vec<usize>,
}

pub(in crate::ShaderIr::Emit::Bitcode::Opt) fn dominates(idom: &[usize], a: usize, b: usize) -> bool {
    if a >= idom.len() || b >= idom.len() || idom[a] == usize::MAX || idom[b] == usize::MAX {
        return false;
    }
    let mut cur = b;
    loop {
        if cur == a {
            return true;
        }
        if cur == 0 {
            return false;
        }
        cur = idom[cur];
    }
}

pub(in crate::ShaderIr::Emit::Bitcode::Opt) struct NaturalLoop {
    pub(in crate::ShaderIr::Emit::Bitcode::Opt) header: usize,
    pub(in crate::ShaderIr::Emit::Bitcode::Opt) in_loop: Vec<bool>,
    pub(in crate::ShaderIr::Emit::Bitcode::Opt) size: usize,
}

pub(in crate::ShaderIr::Emit::Bitcode::Opt) fn stops_guaranteed(f: &Func) -> bool {
    let name = f.name.strip_prefix("dx.op.").unwrap_or(&f.name);
    !(name.starts_with("storeOutput")
        || name.starts_with("storePatchConstant")
        || name.starts_with("emitIndices")
        || name.starts_with("setMeshOutputCounts")
        || name.starts_with("bufferStore")
        || name.starts_with("rawBufferStore")
        || name.starts_with("textureStore")
        || name.starts_with("atomic")
        || name == "barrier"
        || name.starts_with("rayQuery_"))
}

pub(in crate::ShaderIr::Emit::Bitcode::Opt) fn opposite(p: u8) -> u8 {
    match p {
        0..=15 => 15 - p,
        Pred::EQ => Pred::NE,
        Pred::NE => Pred::EQ,
        Pred::IUGT => Pred::IULE,
        Pred::IULE => Pred::IUGT,
        Pred::IUGE => Pred::IULT,
        Pred::IULT => Pred::IUGE,
        Pred::SGT => Pred::SLE,
        Pred::SLE => Pred::SGT,
        Pred::SGE => Pred::SLT,
        _ => Pred::SGE,
    }
}

#[derive(Default)]
pub(in crate::ShaderIr::Emit::Bitcode::Opt) struct Facts {
    pub(in crate::ShaderIr::Emit::Bitcode::Opt) bits: FxMap<V, bool>,
    pub(in crate::ShaderIr::Emit::Bitcode::Opt) compares: FxMap<(u8, V, V), bool>,
}

#[derive(Default)]
pub(in crate::ShaderIr::Emit::Bitcode::Opt) struct Trails {
    pub(in crate::ShaderIr::Emit::Bitcode::Opt) bits: Vec<V>,
    pub(in crate::ShaderIr::Emit::Bitcode::Opt) compares: Vec<(u8, V, V)>,
}

pub(in crate::ShaderIr::Emit::Bitcode::Opt) fn mask(bits: u32) -> u64 {
    if bits >= 64 { !0 } else { (1 << bits) - 1 }
}

pub(in crate::ShaderIr::Emit::Bitcode::Opt) fn signed(bits: u32, x: u64) -> i64 {
    if bits < 64 && x >> (bits - 1) & 1 != 0 {
        (x | !mask(bits)) as i64
    } else {
        x as i64
    }
}

pub(in crate::ShaderIr::Emit::Bitcode::Opt) fn resolve(repl: &[Option<V>], mut v: V) -> V {
    while let V::Inst(i) = v {
        match repl[i as usize] {
            Some(r) => v = r,
            None => break,
        }
    }
    v
}

pub(in crate::ShaderIr::Emit::Bitcode::Opt) fn map_operands(op: &mut Op, mut f: impl FnMut(V) -> V) {
    match op {
        Op::Bin(_, a, b) | Op::Cmp(_, a, b) | Op::Store(a, b) | Op::AtomicRmw(_, a, b) => {
            *a = f(*a);
            *b = f(*b);
        }
        Op::Cast(_, v) | Op::Extract(v, _) | Op::Load(v) => *v = f(*v),
        Op::Select(a, b, c) | Op::CmpXchg(a, b, c) => {
            *a = f(*a);
            *b = f(*b);
            *c = f(*c);
        }
        Op::Call(_, args) => args.iter_mut().for_each(|a| *a = f(*a)),
        Op::Phi(inc) => inc.iter_mut().for_each(|x| x.0 = f(x.0)),
        Op::Gep(_, p, idx) => {
            *p = f(*p);
            idx.iter_mut().for_each(|i| *i = f(*i));
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::ShaderIr::Emit::Bitcode) enum Effect {
    Pure,

    Reads,

    Lanes,

    Writes,
}

pub(in crate::ShaderIr::Emit::Bitcode) fn effect(f: &Func) -> Effect {
    let name = f.name.strip_prefix("dx.op.").unwrap_or(&f.name);
    match f.attr {
        Some(Attr::ReadNone) => Effect::Pure,

        Some(Attr::ReadOnly)
            if name.starts_with("cbufferLoadLegacy") || name.starts_with("getDimensions") =>
        {
            Effect::Pure
        }
        Some(Attr::ReadOnly) if name.starts_with("wave") => Effect::Lanes,
        Some(Attr::ReadOnly) => Effect::Reads,

        _ if name.starts_with("wave") || name.starts_with("quad") => Effect::Lanes,
        _ => Effect::Writes,
    }
}
