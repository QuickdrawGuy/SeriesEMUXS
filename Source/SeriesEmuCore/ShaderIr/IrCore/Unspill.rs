use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Reg {
    S(u8),
    Scc,
    V(u8),
}


pub const VCC: u8 = 106;

pub const M0: u8 = 124;

pub const EXEC: u8 = 126;


pub const PARKED: u8 = 128;


#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Value(pub u32);


#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub wave64: bool,

    pub vgprs: u16,

    pub blocks: Vec<Block>,

    pub inputs: Vec<(Reg, Value)>,
}


#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub offset: usize,
    pub preds: Vec<usize>,
    pub phis: Vec<Phi>,
    pub insts: Vec<Inst>,
    pub exit: Exit,
}


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    Jump(usize),

    Branch { taken: usize, not_taken: usize },

    End,

    Indirect,
}


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Succs {
    pub(in crate::ShaderIr::IrCore) to: [usize; 2],
    pub(in crate::ShaderIr::IrCore) len: usize,
}


impl std::ops::Deref for Succs {
    type Target = [usize];
    #[inline]
    fn deref(&self) -> &[usize] {
        &self.to[..self.len]
    }
}


pub struct SuccsIter {
    pub(in crate::ShaderIr::IrCore) to: [usize; 2],
    pub(in crate::ShaderIr::IrCore) pos: usize,
    pub(in crate::ShaderIr::IrCore) len: usize,
}


impl Iterator for SuccsIter {
    type Item = usize;
    #[inline]
    fn next(&mut self) -> Option<usize> {
        if self.pos < self.len {
            let v = self.to[self.pos];
            self.pos += 1;
            Some(v)
        } else {
            None
        }
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        let rem = self.len - self.pos;
        (rem, Some(rem))
    }
}


impl ExactSizeIterator for SuccsIter {}


impl IntoIterator for Succs {
    type Item = usize;
    type IntoIter = SuccsIter;
    #[inline]
    fn into_iter(self) -> SuccsIter {
        SuccsIter {
            to: self.to,
            pos: 0,
            len: self.len,
        }
    }
}


impl Exit {
    #[inline]
    pub fn successors(&self) -> Succs {
        match *self {
            Exit::Jump(b) => Succs { to: [b, 0], len: 1 },
            Exit::Branch { taken, not_taken } => Succs {
                to: [taken, not_taken],
                len: 2,
            },
            Exit::End | Exit::Indirect => Succs { to: [0, 0], len: 0 },
        }
    }
}


#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Phi {
    pub reg: Reg,
    pub value: Value,

    pub args: Vec<Value>,
}


#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inst {
    pub machine: Instruction,
    pub fields: Fields,
    pub(in crate::ShaderIr::IrCore) name: &'static str,

    pub reads: Vec<(Reg, Value)>,

    pub writes: Vec<(Reg, Value)>,
}


impl Inst {
    #[inline]
    pub fn name(&self) -> &'static str {
        self.name
    }

    pub fn read(&self, reg: Reg) -> Option<Value> {
        self.reads.iter().find(|r| r.0 == reg).map(|r| r.1)
    }

    pub fn write(&self, reg: Reg) -> Option<Value> {
        self.writes.iter().find(|w| w.0 == reg).map(|w| w.1)
    }
}


pub fn build(code: &[u8], wave64: bool, vgprs: u16) -> Result<Program, ShaderError> {
    let mut list = Gfx10::decode(code)?;
    let lanes = 1 + u8::from(wave64);
    let isa = |offset, reason| ShaderError::Isa { offset, reason };

    let mut flows = Vec::with_capacity(list.len());
    let mut leaders = vec![0];
    for (i, inst) in list.iter().enumerate() {
        let flow = Gfx10::control(inst, code.len(), |at| {
            list[..list.partition_point(|i| i.offset < at)].last()
        })?;
        if let Flow::Jump(t) | Flow::Branch(t) = flow {
            leaders.push(t);
        }
        if flow != Flow::Next
            && let Some(next) = list.get(i + 1)
        {
            leaders.push(next.offset);
        }
        flows.push(flow);
    }
    leaders.sort_unstable();
    leaders.dedup();
    let parked = unspill(&mut list, &leaders, &flows, wave64, lanes, vgprs);
    let block_at = |offset: usize| {
        leaders
            .binary_search(&offset)
            .map_err(|_| isa(offset, "jump into a block"))
    };

    let mut blocks: Vec<Block> = leaders
        .iter()
        .map(|&offset| Block {
            offset,
            preds: Vec::new(),
            phis: Vec::new(),
            insts: Vec::new(),
            exit: Exit::End,
        })
        .collect();
    let next_offsets: Vec<Option<usize>> = (0..list.len())
        .map(|i| list.get(i + 1).map(|n| n.offset))
        .collect();
    for (n, ((machine, flow), next)) in list.into_iter().zip(flows).zip(next_offsets).enumerate() {
        let b = leaders.partition_point(|&l| l <= machine.offset) - 1;
        let name = machine.name().ok_or(ShaderError::Unsupported {
            offset: machine.offset,
            what: "unknown opcode",
        })?;
        let mut fields = machine.fields(wave64);

        if let Ok(k) = parked.binary_search_by_key(&n, |m| m.0)
            && let Fields::Sop {
                dst: Some(Operand::Scalar { code: to, .. }),
                src,
                ..
            } = &mut fields
            && let Some(Operand::Scalar { code: from, .. }) = src.first_mut()
        {
            (*to, *from) = (parked[k].1, parked[k].2);
        }
        let fallthrough = || block_at(next.ok_or(isa(machine.offset, "falls off the code"))?);
        let ends = flow != Flow::Next || next.is_none_or(|n| leaders.binary_search(&n).is_ok());
        if ends {
            blocks[b].exit = match flow {
                Flow::Next => Exit::Jump(fallthrough()?),
                Flow::Jump(t) => Exit::Jump(block_at(t)?),
                Flow::Branch(t) => Exit::Branch {
                    taken: block_at(t)?,
                    not_taken: fallthrough()?,
                },
                Flow::Stop if name == "s_setpc_b64" => Exit::Indirect,
                Flow::Stop => Exit::End,
            };
        }
        if let Some((mut reads, writes)) = effects(&machine, &fields, name, lanes, vgprs)? {
            for w in writes.iter().filter(|w| matches!(w, Reg::V(_))) {
                if !reads.contains(w) {
                    reads.push(*w);
                }
            }
            let unset = |regs: Vec<Reg>| regs.into_iter().map(|r| (r, NONE)).collect();
            blocks[b].insts.push(Inst {
                machine,
                fields,
                name,
                reads: unset(reads),
                writes: unset(writes),
            });
        }
    }
    link(&mut blocks);
    if !blocks[0].preds.is_empty() {
        return Err(ShaderError::Unsupported {
            offset: 0,
            what: "a branch to the program entry",
        });
    }
    split_irreducible(&mut blocks)?;

    Ok(rename(blocks, wave64, vgprs))
}


pub(in crate::ShaderIr::IrCore) fn unspill(
    list: &mut [Gfx10::Instruction],
    leaders: &[usize],
    flows: &[Flow],
    wave64: bool,
    lanes: u8,
    vgprs: u16,
) -> Vec<(usize, u8, u8)> {
    if !list
        .iter()
        .any(|i| matches!(i.name(), Some("v_writelane_b32" | "v_readlane_b32")))
    {
        return Vec::new();
    }

    fn parked(inst: &Gfx10::Instruction, fields: &Fields) -> Option<(bool, u8, u8, u32)> {
        let Fields::Valu(v) = fields else { return None };
        if v.abs != 0
            || v.neg != 0
            || v.opsel != 0
            || v.clamp
            || v.omod != 0
            || v.sdwa.is_some()
            || v.dpp.is_some()
        {
            return None;
        }
        let lane = |op: &Operand| match *op {
            Operand::Const(c @ 128..=191) => Some(u32::from(c) - 128),
            _ => None,
        };
        match (inst.name()?, v.dst?, v.src.as_slice()) {
            ("v_writelane_b32", Operand::Vector { reg, .. }, [Operand::Scalar { code, .. }, k])
                if *code < 105 =>
            {
                Some((true, reg, *code, lane(k)?))
            }
            ("v_readlane_b32", Operand::Scalar { code, .. }, [Operand::Vector { reg, .. }, k])
                if code < 105 =>
            {
                Some((false, *reg, code, lane(k)?))
            }
            _ => None,
        }
    }

    let mut stores = [false; 256];
    let mut other = [false; 256];
    let mut used = [false; 128];
    let mut parks: Vec<Option<Park>> = Vec::with_capacity(list.len());
    let mut written: Vec<Vec<u8>> = Vec::with_capacity(list.len());
    let mut read: Vec<Vec<u8>> = Vec::with_capacity(list.len());
    for inst in list.iter() {
        let Some(name) = inst.name() else {
            return Vec::new();
        };
        let fields = inst.fields(wave64);
        let park = parked(inst, &fields);
        let Ok(effects) = effects(inst, &fields, name, lanes, vgprs) else {
            return Vec::new();
        };
        let mut codes = Vec::new();
        let mut from = Vec::new();
        if let Some((reads, writes)) = effects {
            for &reg in &writes {
                if let Reg::S(c) = reg {
                    codes.push(c);
                }
            }
            for &reg in &reads {
                if let Reg::S(c) = reg {
                    from.push(c);
                }
            }

            let relative = name == "v_movrels_b32";
            let n_reads = reads.len();
            for (k, reg) in reads.into_iter().chain(writes).enumerate() {
                if relative && k < n_reads && matches!(reg, Reg::V(_)) {
                    continue;
                }
                match reg {
                    Reg::S(c) => used[usize::from(c)] = true,
                    Reg::V(r) if park.is_some_and(|p| p.1 == r) => stores[usize::from(r)] = true,
                    Reg::V(r) => other[usize::from(r)] = true,
                    Reg::Scc => {}
                }
            }
        }
        parks.push(park);
        written.push(codes);
        read.push(from);
    }
    for (i, park) in parks.iter_mut().enumerate() {
        if park.is_some_and(|p| other[usize::from(p.1)]) {
            *park = None;
        }
        let _ = i;
    }
    if parks.iter().all(Option::is_none) {
        return Vec::new();
    }
    let leader = |i: usize| leaders.binary_search(&list[i].offset).is_ok();

    let mut slots: Vec<(u8, u32)> = parks.iter().flatten().map(|p| (p.1, p.3)).collect();
    slots.sort_unstable();
    slots.dedup();

    let partner = |i: usize| -> Option<usize> {
        let (save, reg, code, lane) = parks[i]?;
        if save {
            let mut j = i + 1;
            while j < list.len() && !leader(j) {
                if parks[j] == Some((true, reg, code + 1, lane + 1)) {
                    return Some(j);
                }
                if parks[j].is_some_and(|p| p.1 == reg && (p.3 == lane || p.3 == lane + 1))
                    || written[j].contains(&code)
                    || written[j].contains(&(code + 1))
                {
                    return None;
                }
                j += 1;
            }
            None
        } else {
            let mut j = i + 1;
            while j < list.len() && !leader(j) {
                if parks[j] == Some((false, reg, code + 1, lane + 1)) {
                    return Some(j);
                }
                if parks[j].is_some_and(|p| p.0 && p.1 == reg && (p.3 == lane || p.3 == lane + 1))
                    || written[j].contains(&code)
                    || written[j].contains(&(code + 1))
                    || read[j].contains(&(code + 1))
                {
                    return None;
                }
                j += 1;
            }
            None
        }
    };
    let mut slot_insts: FxMap<(u8, u32), Vec<usize>> = FxMap::default();
    for (i, park) in parks.iter().enumerate() {
        if let Some(p) = park {
            slot_insts.entry((p.1, p.3)).or_default().push(i);
        }
    }
    let mut pairs: Vec<(u8, u32)> = Vec::new();
    for &(reg, lane) in &slots {
        if !wave64 || pairs.iter().any(|&(r, l)| r == reg && l + 1 == lane) {
            continue;
        }
        let Some(upper_list) = slot_insts.get(&(reg, lane + 1)) else {
            continue;
        };
        let lower = &slot_insts[&(reg, lane)];
        let upper = upper_list.len();
        let partners: Vec<Option<usize>> = lower.iter().map(|&i| partner(i)).collect();
        let mut distinct: Vec<usize> = partners.iter().flatten().copied().collect();
        distinct.sort_unstable();
        distinct.dedup();
        if partners.iter().all(Option::is_some)
            && distinct.len() == lower.len()
            && upper == lower.len()
        {
            pairs.push((reg, lane));
        }
    }

    let past = usize::from(PARKED);
    let mut free = [false; 256];
    for c in (0..105).chain(108..=123) {
        free[c] = !used[c];
    }
    free[past..255].fill(true);
    let take_pair = |free: &mut [bool; 256]| {
        let c = (108..123)
            .chain((0..104).rev())
            .chain(past..254)
            .find(|&c| free[c] && free[c + 1])?;
        (free[c], free[c + 1]) = (false, false);
        Some(c as u8)
    };
    let mut codes: Vec<((u8, u32), u8)> = Vec::new();
    for &(reg, lane) in &pairs {
        let Some(c) = take_pair(&mut free) else {
            return Vec::new();
        };
        codes.push(((reg, lane), c));
        codes.push(((reg, lane + 1), c + 1));
    }
    let graph = BlockGraph::new(list, leaders, flows);
    let candidates: Vec<(u8, u32)> = slots
        .iter()
        .copied()
        .filter(|&(reg, lane)| {
            let near = [lane.wrapping_sub(1), lane, lane + 1].map(|l| pairs.contains(&(reg, l)));
            wave64 && !near.contains(&true) && slots.contains(&(reg, lane + 1))
        })
        .collect();
    let mut webs = site_webs(&candidates, &parks, &partner, &graph);
    for web in &mut webs {
        let Some(c) = take_pair(&mut free) else {
            return Vec::new();
        };
        web.code = c;
    }
    let in_web: Vec<usize> = webs.iter().flat_map(WebPair::sites).collect();
    for &slot in &slots {
        if codes.iter().any(|c| c.0 == slot) {
            continue;
        }
        let Some(c) = (108..=123)
            .chain((0..105).rev())
            .chain(past..255)
            .find(|&c| free[c])
        else {
            return Vec::new();
        };
        free[c] = false;
        codes.push((slot, c as u8));
    }
    let code_of = |reg: u8, lane: u32| codes.iter().find(|c| c.0 == (reg, lane)).map(|c| c.1);
    let put = |list: &mut [Gfx10::Instruction], i: usize, encoding, opcode: u16, word: u32| {
        list[i] = Gfx10::Instruction {
            offset: list[i].offset,
            encoding,
            opcode,
            words: Gfx10::Words::one(word),
        };
    };

    let field = |code: u8| if code < PARKED { u32::from(code) } else { 0 };
    let mov = |wide: bool, dst: u8, src: u8| {
        0xBE80_0000 | field(dst) << 16 | (3 + u32::from(wide)) << 8 | field(src)
    };
    const NOP: u32 = 0xBF80_0000;
    let mut edits: Vec<(usize, Option<(bool, u8, u8)>)> =
        webs.iter().flat_map(|w| w.edits(&parks)).collect();
    for i in 0..list.len() {
        let Some((save, reg, code, lane)) = parks[i] else {
            continue;
        };
        if in_web.contains(&i) {
            continue;
        }
        let Some(slot) = code_of(reg, lane) else {
            return Vec::new();
        };
        if pairs.contains(&(reg, lane)) {
            let Some(j) = partner(i) else {
                return Vec::new();
            };

            let (at, gone) = if save { (j, i) } else { (i, j) };
            let (dst, src) = if save { (slot, code) } else { (code, slot) };
            edits.push((at, Some((true, dst, src))));
            edits.push((gone, None));
        } else if lane > 0 && pairs.contains(&(reg, lane - 1)) {
        } else {
            let (dst, src) = if save { (slot, code) } else { (code, slot) };
            edits.push((i, Some((false, dst, src))));
        }
    }
    let mut moves = Vec::new();
    for (i, edit) in edits {
        match edit {
            Some((wide, dst, src)) => {
                put(
                    list,
                    i,
                    Gfx10::Encoding::Sop1,
                    3 + u16::from(wide),
                    mov(wide, dst, src),
                );
                moves.push((i, dst, src));
            }
            None => put(list, i, Gfx10::Encoding::Sopp, 0, NOP),
        }
    }
    moves.sort_unstable();
    moves
}


pub(in crate::ShaderIr::IrCore) type Park = (bool, u8, u8, u32);


#[derive(Debug)]
pub(in crate::ShaderIr::IrCore) struct WebPair {
    pub(in crate::ShaderIr::IrCore) saves: Vec<(usize, usize)>,
    pub(in crate::ShaderIr::IrCore) restores: Vec<(usize, usize)>,

    pub(in crate::ShaderIr::IrCore) code: u8,
}

