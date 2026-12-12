use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Bool(pub(in crate::ShaderIr::Structure) u32);

impl Bool {
    pub const FALSE: Bool = Bool(0);
    pub const TRUE: Bool = Bool(1);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Atom {
    Lane(Value),

    Uniform(Value),

    Phi(Value),

    Quad(Value),

    QuadLive(Value),

    Opaque(Value, Value),

    Constant(u64),
}

impl Atom {
    pub fn values(self) -> impl Iterator<Item = Value> {
        let (a, b) = match self {
            Atom::Lane(v) | Atom::Uniform(v) | Atom::Phi(v) | Atom::Quad(v) | Atom::QuadLive(v) => {
                (Some(v), None)
            }
            Atom::Opaque(lo, hi) => (Some(lo), (hi != lo).then_some(hi)),
            Atom::Constant(_) => (None, None),
        };
        a.into_iter().chain(b)
    }
}

#[derive(Debug, Clone)]
pub struct Bools {
    pub(in crate::ShaderIr::Structure) nodes: Vec<(u32, Bool, Bool)>,
    pub(in crate::ShaderIr::Structure) unique: Map<(u32, Bool, Bool), Bool>,
    pub(in crate::ShaderIr::Structure) memo: Map<(Bool, Bool, Bool), Bool>,
    pub(in crate::ShaderIr::Structure) atoms: Vec<Atom>,

    pub(in crate::ShaderIr::Structure) born: Vec<usize>,
    pub(in crate::ShaderIr::Structure) ids: Map<Atom, u32>,
    pub(in crate::ShaderIr::Structure) overflow: bool,
}

pub(in crate::ShaderIr::Structure) const TERMINAL: u32 = u32::MAX;

pub(in crate::ShaderIr::Structure) const MAX_NODES: usize = 1 << 21;

pub(in crate::ShaderIr::Structure) const MAX_MEET: usize = 1 << 16;

pub(in crate::ShaderIr::Structure) const MAX_MEETS: usize = 1 << 18;

#[derive(Debug, Default)]
pub struct Meets {
    pub(in crate::ShaderIr::Structure) none: Set<Box<[u32]>>,
}

impl Bools {
    pub(in crate::ShaderIr::Structure) fn new() -> Self {
        Bools {
            nodes: vec![
                (TERMINAL, Bool::FALSE, Bool::FALSE),
                (TERMINAL, Bool::TRUE, Bool::TRUE),
            ],
            unique: Map::default(),
            memo: Map::default(),
            atoms: Vec::new(),
            born: Vec::new(),
            ids: Map::default(),
            overflow: false,
        }
    }

    pub(in crate::ShaderIr::Structure) fn reversed(&self) -> Self {
        let mut b = Bools::new();
        b.atoms = self.atoms.iter().rev().copied().collect();
        b.born = self.born.iter().rev().copied().collect();
        b.ids = b
            .atoms
            .iter()
            .enumerate()
            .map(|(v, &a)| (a, v as u32))
            .collect();
        b
    }

    pub(in crate::ShaderIr::Structure) fn same_nodes(&self) -> Self {
        Bools {
            nodes: self.nodes.clone(),
            unique: self.unique.clone(),
            memo: Map::default(),
            atoms: self.atoms.clone(),
            born: self.born.clone(),
            ids: self.ids.clone(),
            overflow: self.overflow,
        }
    }

    pub(in crate::ShaderIr::Structure) fn import(&mut self, other: &Bools, x: Bool, memo: &mut Map<Bool, Bool>) -> Bool {
        if x == Bool::TRUE || x == Bool::FALSE {
            return x;
        }
        if let Some(&r) = memo.get(&x) {
            return r;
        }
        let (v, lo, hi) = other.nodes[x.0 as usize];
        let lo = self.import(other, lo, memo);
        let hi = self.import(other, hi, memo);
        let var = self.ids[&other.atoms[v as usize]];
        let var = self.mk(var, Bool::FALSE, Bool::TRUE);
        let r = self.ite(var, hi, lo);
        memo.insert(x, r);
        r
    }

    pub fn node(&self, b: Bool) -> Option<(Atom, Bool, Bool)> {
        let (v, lo, hi) = self.nodes[b.0 as usize];
        (v != TERMINAL).then(|| (self.atoms[v as usize], lo, hi))
    }

    pub fn support(&self, b: Bool) -> Vec<Atom> {
        let mut vars = self.vars(b);
        vars.sort_unstable();
        vars.into_iter().map(|v| self.atoms[v as usize]).collect()
    }

    pub(in crate::ShaderIr::Structure) fn clear(&mut self) {
        self.nodes.truncate(2);
        self.unique.clear();
        self.memo.clear();
        self.atoms.clear();
        self.born.clear();
        self.ids.clear();
        self.overflow = false;
    }

    pub(in crate::ShaderIr::Structure) fn vars(&self, b: Bool) -> Vec<u32> {
        let (v, lo, hi) = self.nodes[b.0 as usize];
        if v == TERMINAL {
            return Vec::new();
        }
        if self.nodes[lo.0 as usize].0 == TERMINAL && self.nodes[hi.0 as usize].0 == TERMINAL {
            return vec![v];
        }
        let mut seen = Set::default();
        let mut seen_vars = Set::default();
        let mut vars = Vec::new();
        let mut stack = vec![b];
        while let Some(b) = stack.pop() {
            let (v, lo, hi) = self.nodes[b.0 as usize];
            if v == TERMINAL || !seen.insert(b) {
                continue;
            }
            if seen_vars.insert(v) {
                vars.push(v);
            }
            stack.extend([lo, hi]);
        }
        vars
    }

    pub(in crate::ShaderIr::Structure) fn atom(&mut self, atom: Atom, born: usize) -> Bool {
        let v = *self.ids.entry(atom).or_insert_with(|| {
            self.atoms.push(atom);
            self.born.push(born);
            (self.atoms.len() - 1) as u32
        });
        self.mk(v, Bool::FALSE, Bool::TRUE)
    }

    pub(in crate::ShaderIr::Structure) fn mk(&mut self, v: u32, lo: Bool, hi: Bool) -> Bool {
        if lo == hi {
            return lo;
        }
        if let Some(&b) = self.unique.get(&(v, lo, hi)) {
            return b;
        }
        if self.nodes.len() >= MAX_NODES {
            self.overflow = true;
            return Bool::FALSE;
        }
        let b = Bool(self.nodes.len() as u32);
        self.nodes.push((v, lo, hi));
        self.unique.insert((v, lo, hi), b);
        b
    }

    pub(in crate::ShaderIr::Structure) fn split(&self, b: Bool, v: u32) -> (Bool, Bool) {
        match self.nodes[b.0 as usize] {
            (bv, lo, hi) if bv == v => (lo, hi),
            _ => (b, b),
        }
    }

    pub(in crate::ShaderIr::Structure) fn ite(&mut self, f: Bool, g: Bool, h: Bool) -> Bool {
        if f == Bool::TRUE || g == h {
            return g;
        }
        if f == Bool::FALSE {
            return h;
        }
        if (g, h) == (Bool::TRUE, Bool::FALSE) {
            return f;
        }
        if let Some(&r) = self.memo.get(&(f, g, h)) {
            return r;
        }
        let top = |b: Bool| self.nodes[b.0 as usize].0;
        let v = top(f).min(top(g)).min(top(h));
        let ((f0, f1), (g0, g1), (h0, h1)) = (self.split(f, v), self.split(g, v), self.split(h, v));
        let lo = self.ite(f0, g0, h0);
        let hi = self.ite(f1, g1, h1);
        let r = self.mk(v, lo, hi);
        self.memo.insert((f, g, h), r);
        r
    }

    pub(crate) fn and(&mut self, a: Bool, b: Bool) -> Bool {
        self.ite(a, b, Bool::FALSE)
    }

    pub(crate) fn or(&mut self, a: Bool, b: Bool) -> Bool {
        self.ite(a, Bool::TRUE, b)
    }

    pub(crate) fn not(&mut self, a: Bool) -> Bool {
        self.ite(a, Bool::FALSE, Bool::TRUE)
    }

    pub(crate) fn xor(&mut self, a: Bool, b: Bool) -> Bool {
        let nb = self.not(b);
        self.ite(a, nb, b)
    }

    pub fn meet(&self, all: &[(Bool, bool)]) -> bool {
        self.meet_seen(all, &mut Meets::default())
    }

    pub fn meet_seen(&self, all: &[(Bool, bool)], seen: &mut Meets) -> bool {
        self.meet_within(all, MAX_MEET, seen)
    }

    pub(in crate::ShaderIr::Structure) fn meet_within(&self, all: &[(Bool, bool)], mut budget: usize, seen: &mut Meets) -> bool {
        let mut work = all
            .iter()
            .map(|&(b, holds)| b.0 << 1 | u32::from(holds))
            .collect();
        self.meet_in(0, &mut work, &mut budget, seen)
    }

    pub(in crate::ShaderIr::Structure) fn meet_in(
        &self,
        at: usize,
        work: &mut Vec<u32>,
        budget: &mut usize,
        seen: &mut Meets,
    ) -> bool {
        let mut kept = at;
        for i in at..work.len() {
            let (b, holds) = (work[i] >> 1, work[i] & 1 != 0);
            if b > Bool::TRUE.0 {
                work[kept] = work[i];
                kept += 1;
            } else if (b == Bool::TRUE.0) != holds {
                work.truncate(at);
                return false;
            }
        }
        work.truncate(kept);
        if kept == at || *budget == 0 {
            work.truncate(at);
            return true;
        }

        work[at..].sort_unstable();
        let mut end = at + 1;
        for i in at + 1..kept {
            if work[i] != work[end - 1] {
                work[end] = work[i];
                end += 1;
            }
        }
        work.truncate(end);
        if seen.none.contains(&work[at..]) {
            work.truncate(at);
            return false;
        }
        *budget -= 1;
        let top = |code: u32| self.nodes[(code >> 1) as usize].0;
        let v = work[at..].iter().map(|&c| top(c)).min().expect("not empty");
        let mut found = false;
        for value in [false, true] {
            for i in at..end {
                let (lo, hi) = self.split(Bool(work[i] >> 1), v);
                work.push((if value { hi } else { lo }).0 << 1 | work[i] & 1);
            }
            if self.meet_in(end, work, budget, seen) {
                found = true;
                break;
            }
        }
        if !found && seen.none.len() < MAX_MEETS {
            seen.none.insert(work[at..end].into());
        }
        work.truncate(at);
        found
    }

    pub(crate) fn implies(&mut self, a: Bool, b: Bool) -> bool {
        let nb = self.not(b);
        self.and(a, nb) == Bool::FALSE
    }

    pub(in crate::ShaderIr::Structure) fn forget(&mut self, b: Bool, from: usize, memo: &mut Map<Bool, Bool>) -> Bool {
        let (v, lo, hi) = self.nodes[b.0 as usize];
        if v == TERMINAL {
            return b;
        }
        if let Some(&r) = memo.get(&b) {
            return r;
        }
        let lo = self.forget(lo, from, memo);
        let hi = self.forget(hi, from, memo);
        let r = if self.born[v as usize] >= from {
            self.or(lo, hi)
        } else {
            self.mk(v, lo, hi)
        };
        memo.insert(b, r);
        r
    }

    pub(in crate::ShaderIr::Structure) fn restrict(&mut self, b: Bool, v: u32, value: bool, memo: &mut Map<Bool, Bool>) -> Bool {
        let (bv, lo, hi) = self.nodes[b.0 as usize];
        if bv == TERMINAL || bv > v {
            return b;
        }
        if bv == v {
            return if value { hi } else { lo };
        }
        if let Some(&r) = memo.get(&b) {
            return r;
        }
        let l = self.restrict(lo, v, value, memo);
        let h = self.restrict(hi, v, value, memo);
        let r = self.mk(bv, l, h);
        memo.insert(b, r);
        r
    }

    pub(crate) fn overflowed(&self) -> bool {
        self.overflow
    }

    #[allow(dead_code)]
    pub(crate) fn var(&mut self, atom: Atom) -> Option<Bool> {
        let v = *self.ids.get(&atom)?;
        Some(self.mk(v, Bool::FALSE, Bool::TRUE))
    }

    #[allow(dead_code)]
    pub(crate) fn compose(&mut self, b: Bool, var: Bool, f: Bool) -> Bool {
        let v = self.nodes[var.0 as usize].0;
        if v == TERMINAL {
            return b;
        }
        let hi = self.restrict(b, v, true, &mut Map::default());
        let lo = self.restrict(b, v, false, &mut Map::default());
        self.ite(f, hi, lo)
    }

    #[allow(dead_code)]
    pub(crate) fn forget_where(&mut self, b: Bool, gone: &dyn Fn(usize) -> bool) -> Bool {
        fn go(
            s: &mut Bools,
            b: Bool,
            gone: &dyn Fn(usize) -> bool,
            memo: &mut Map<Bool, Bool>,
        ) -> Bool {
            let (v, lo, hi) = s.nodes[b.0 as usize];
            if v == TERMINAL {
                return b;
            }
            if let Some(&r) = memo.get(&b) {
                return r;
            }
            let lo = go(s, lo, gone, memo);
            let hi = go(s, hi, gone, memo);
            let r = if gone(s.born[v as usize]) {
                s.or(lo, hi)
            } else {
                s.mk(v, lo, hi)
            };
            memo.insert(b, r);
            r
        }
        go(self, b, gone, &mut Map::default())
    }

    pub(in crate::ShaderIr::Structure) fn given(&mut self, mut b: Bool, known: Bool, memo: &mut Map<Bool, Bool>) -> Bool {
        if b == Bool::FALSE || b == Bool::TRUE {
            return b;
        }
        for v in self.vars(b) {
            let x = self.mk(v, Bool::FALSE, Bool::TRUE);
            let nx = self.not(x);
            if self.implies(known, x) {
                memo.clear();
                b = self.restrict(b, v, true, memo);
            } else if self.implies(known, nx) {
                memo.clear();
                b = self.restrict(b, v, false, memo);
            }
        }
        b
    }
}

pub(crate) struct Reordered {
    pub(in crate::ShaderIr::Structure) b: Bools,

    pub(in crate::ShaderIr::Structure) from: Map<Bool, Bool>,

    pub(in crate::ShaderIr::Structure) back: Option<(Bools, Map<Bool, Bool>)>,
}

impl Reordered {
    pub(crate) fn new(of: &Bools) -> Self {
        Reordered {
            b: of.reversed(),
            from: Map::default(),
            back: None,
        }
    }

    pub(crate) fn import(&mut self, of: &Bools, x: Bool) -> Option<Bool> {
        let r = self.b.import(of, x, &mut self.from);
        if self.b.overflowed() {
            return None;
        }
        if false {
            let (back, memo) = self
                .back
                .get_or_insert_with(|| (of.same_nodes(), Map::default()));
            let again = back.import(&self.b, r, memo);

            assert!(
                back.overflowed() || again == x,
                "a lane boolean reordered for lowering is another function"
            );
        }
        Some(r)
    }

    pub(crate) fn node(&self, b: Bool) -> Option<(Atom, Bool, Bool)> {
        self.b.node(b)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaneExit {
    Jump(usize),

    Branch {
        when: Bool,
        taken: usize,
        not_taken: usize,
    },
    End,
    Indirect,
}

#[derive(Debug, Clone)]
pub struct Structured {
    pub bools: Bools,

    pub exits: Vec<LaneExit>,

    pub guards: Vec<Vec<Option<Bool>>>,

    pub reach: Vec<Bool>,

    pub masks: Map<Value, Bool>,

    pub(in crate::ShaderIr::Structure) paired_masks: Map<Key, Bool>,

    pub highs: Map<Value, Value>,

    pub active: Set<Value>,

    pub phi_masks: Map<Value, Vec<Bool>>,

    pub wide: Set<usize>,

    pub wave_any: Vec<Option<bool>>,

    pub scc_some: Map<Value, Bool>,

    pub left: Map<usize, Bool>,

    pub revived: Set<(usize, usize)>,

    pub leaks: Set<usize>,
}

impl Structured {
    pub(crate) fn mask_bits(&self, low: Value, high: Option<Value>) -> Option<Bool> {
        match high {
            Some(high) => self.paired_masks.get(&(low, high)),
            None => self.masks.get(&low),
        }
        .copied()
    }
}

pub fn live_quad_sources(program: &Program) -> HashSet<Value> {
    let mut sources = HashSet::new();
    for inst in program.blocks.iter().flat_map(|b| &b.insts) {
        if inst.name().starts_with("s_wqm_b") {
            sources.extend(
                inst.reads
                    .iter()
                    .filter(|r| matches!(r.0, Reg::S(_)))
                    .map(|r| r.1),
            );
        }
    }
    sources
}

pub fn without_live_quads<T>(f: impl FnOnce() -> T) -> T {
    let was = LIVE_QUADS.replace(false);
    let r = f();
    LIVE_QUADS.set(was);
    r
}

pub fn structure(program: &Program) -> Result<Structured, ShaderError> {
    structure_wide(program, &HashSet::new())
}
