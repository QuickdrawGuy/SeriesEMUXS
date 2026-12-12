use super::*;

impl<'a> IrIndex<'a> {
    pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn build(p: &'a Program) -> Self {
        let mut max_val = 0usize;
        for &(_, v) in &p.inputs {
            max_val = max_val.max(v.0 as usize + 1);
        }
        for block in &p.blocks {
            for phi in &block.phis {
                max_val = max_val.max(phi.value.0 as usize + 1);
            }
            for inst in &block.insts {
                for &(_, w) in &inst.writes {
                    max_val = max_val.max(w.0 as usize + 1);
                }
            }
        }
        let mut def_inst = vec![None; max_val];
        let mut def_phi = crate::ShaderIr::Fx::FxMap::default();
        let mut def_block = vec![None; max_val];
        let mut inst_off = vec![0u32; max_val + 1];
        let mut phi_off = vec![0u32; max_val + 1];
        for (b, block) in p.blocks.iter().enumerate() {
            for (pi, phi) in block.phis.iter().enumerate() {
                def_phi.insert(phi.value, (b, pi));
                def_block[phi.value.0 as usize] = Some(b);
                for &arg in &phi.args {
                    if (arg.0 as usize) < max_val {
                        phi_off[arg.0 as usize + 1] += 1;
                    }
                }
            }
            for (ii, inst) in block.insts.iter().enumerate() {
                for &(_, w) in &inst.writes {
                    def_inst[w.0 as usize] = Some((b, ii));
                    def_block[w.0 as usize] = Some(b);
                }
                for &(_, r) in &inst.reads {
                    if (r.0 as usize) < max_val {
                        inst_off[r.0 as usize + 1] += 1;
                    }
                }
            }
        }
        for i in 1..=max_val {
            inst_off[i] += inst_off[i - 1];
            phi_off[i] += phi_off[i - 1];
        }
        let mut inst_data = vec![(0usize, 0usize); inst_off[max_val] as usize];
        let mut phi_data = vec![(0usize, 0usize); phi_off[max_val] as usize];
        let mut inst_cur = inst_off[..max_val].to_vec();
        let mut phi_cur = phi_off[..max_val].to_vec();
        for (b, block) in p.blocks.iter().enumerate() {
            for (pi, phi) in block.phis.iter().enumerate() {
                for &arg in &phi.args {
                    let idx = arg.0 as usize;
                    if idx < max_val {
                        let pos = phi_cur[idx] as usize;
                        phi_data[pos] = (b, pi);
                        phi_cur[idx] += 1;
                    }
                }
            }
            for (ii, inst) in block.insts.iter().enumerate() {
                for &(_, r) in &inst.reads {
                    let idx = r.0 as usize;
                    if idx < max_val {
                        let pos = inst_cur[idx] as usize;
                        inst_data[pos] = (b, ii);
                        inst_cur[idx] += 1;
                    }
                }
            }
        }
        let order = crate::ShaderIr::IrCore::reverse_postorder(&p.blocks);
        let mut rpo = vec![usize::MAX; p.blocks.len()];
        for (idx, &b) in order.iter().enumerate() {
            rpo[b] = idx;
        }
        let idom = crate::ShaderIr::IrCore::idoms(&p.blocks, &order, &rpo);
        Self {
            p,
            def_inst: DenseValMap(def_inst),
            def_phi,
            def_block: DenseValMap(def_block),
            inst_uses: CsrUses {
                off: inst_off,
                data: inst_data,
            },
            phi_uses: CsrUses {
                off: phi_off,
                data: phi_data,
            },
            rpo,
            idom,
            natural_loops: std::cell::RefCell::new(vec![None; p.blocks.len()]),
        }
    }

    pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn dominates(&self, a: usize, mut b: usize) -> bool {
        if self.rpo.get(a).copied().unwrap_or(usize::MAX) == usize::MAX
            || self.rpo.get(b).copied().unwrap_or(usize::MAX) == usize::MAX
        {
            return false;
        }
        while b != a {
            let next = self.idom[b];
            if next == b || next == usize::MAX {
                return false;
            }
            b = next;
        }
        true
    }

    pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn inst(&self, site: Site) -> &'a Inst {
        &self.p.blocks[site.0].insts[site.1]
    }

    pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn natural_loop(&self, h: usize) -> Option<HashSet<usize>> {
        let mut back_edges = Vec::new();
        for &pred in &self.p.blocks[h].preds {
            if self.dominates(h, pred) {
                back_edges.push(pred);
            }
        }
        if back_edges.is_empty() {
            return None;
        }
        let mut body = HashSet::new();
        body.insert(h);
        let mut work = Vec::new();
        for u in back_edges {
            if body.insert(u) {
                work.push(u);
            }
        }
        while let Some(b) = work.pop() {
            for &pred in &self.p.blocks[b].preds {
                if body.insert(pred) {
                    work.push(pred);
                }
            }
        }
        Some(body)
    }

    pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn innermost_loop_containing(&self, target_block: usize) -> Option<(usize, HashSet<usize>)> {
        let mut cache = self.natural_loops.borrow_mut();
        let mut best: Option<(usize, usize)> = None;
        for h in 0..self.p.blocks.len() {
            if !self.dominates(h, target_block) {
                continue;
            }
            let entry = cache[h].get_or_insert_with(|| self.natural_loop(h));
            if let Some(body) = entry
                && body.contains(&target_block)
            {
                let better = best.is_none_or(|(_, prev_len)| body.len() < prev_len);
                if better {
                    best = Some((h, body.len()));
                }
            }
        }
        best.map(|(h, _)| (h, cache[h].as_ref().unwrap().as_ref().unwrap().clone()))
    }

    pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn strip_mov(&self, mut v: Value) -> Value {
        for _ in 0..16 {
            let Some(&site) = self.def_inst.get(&v) else {
                break;
            };
            let inst = self.inst(site);
            let next = match (inst.name(), &inst.fields) {
                ("v_mov_b32", Fields::Valu(val)) if val.src.len() == 1 => {
                    read_op(inst, &val.src[0])
                }
                ("s_mov_b32", Fields::Sop { src, .. }) if src.len() == 1 => read_op(inst, &src[0]),
                _ => None,
            };
            match next {
                Some(n) if n != v => v = n,
                _ => break,
            }
        }
        v
    }

    pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn const_val(&self, v: Value) -> Option<u32> {
        let v = self.strip_mov(v);
        let site = *self.def_inst.get(&v)?;
        let inst = self.inst(site);
        match (inst.name(), &inst.fields) {
            ("v_mov_b32", Fields::Valu(val)) if val.src.len() == 1 => const_u32(&val.src[0]),
            ("s_mov_b32", Fields::Sop { src, .. }) if src.len() == 1 => const_u32(&src[0]),
            ("s_movk_i32", Fields::Sop { imm: Some(imm), .. }) => Some((*imm as i16 as i32) as u32),
            ("s_brev_b32", Fields::Sop { src, .. }) if src.len() == 1 => {
                const_u32(&src[0]).map(u32::reverse_bits)
            }
            _ => None,
        }
    }

    pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn trace_to_header_phi(
        &self,
        start: Value,
        header: usize,
        loop_blocks: &HashSet<usize>,
    ) -> Option<Value> {
        let mut visited = HashSet::new();
        let mut work = vec![start];
        while let Some(v) = work.pop() {
            if !visited.insert(v) || visited.len() > 64 {
                continue;
            }
            if let Some(&(b, pi)) = self.def_phi.get(&v) {
                if b == header {
                    return Some(v);
                }
                if loop_blocks.contains(&b) {
                    let blk = &self.p.blocks[b];
                    let phi = &blk.phis[pi];

                    for (&pred, &arg) in blk.preds.iter().zip(&phi.args) {
                        if self.rpo[pred] < self.rpo[b] {
                            work.push(arg);
                        }
                    }
                }
                continue;
            }
            let Some(&site) = self.def_inst.get(&v) else {
                continue;
            };
            if !loop_blocks.contains(&site.0) {
                continue;
            }
            let inst = self.inst(site);
            match (inst.name(), &inst.fields) {
                ("v_mov_b32", Fields::Valu(val)) if val.src.len() == 1 => {
                    if let Some(a) = read_op(inst, &val.src[0]) {
                        work.push(a);
                    }
                }
                ("s_mov_b32", Fields::Sop { src, .. }) if src.len() == 1 => {
                    if let Some(a) = read_op(inst, &src[0]) {
                        work.push(a);
                    }
                }
                ("v_cndmask_b32", Fields::Valu(val)) if val.src.len() >= 2 => {
                    if let Some(b) = read_op(inst, &val.src[1]) {
                        work.push(b);
                    }
                    if let Some(a) = read_op(inst, &val.src[0]) {
                        work.push(a);
                    }
                }
                _ => {}
            }
        }
        None
    }

    pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn trace_ray_input(
        &self,
        v: Value,
        header: usize,
        loop_blocks: &HashSet<usize>,
    ) -> Option<(Value, bool)> {
        if let Some(hp) = self.trace_to_header_phi(v, header, loop_blocks) {
            return Some((hp, true));
        }
        let s = self.strip_mov(v);
        if !self
            .def_block
            .get(&s)
            .is_some_and(|b| loop_blocks.contains(b))
        {
            return Some((s, false));
        }
        None
    }

    pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn header_phi_entry_val(&self, phi_val: Value, loop_blocks: &HashSet<usize>) -> Option<Value> {
        let &(b, pi) = self.def_phi.get(&phi_val)?;
        let block = &self.p.blocks[b];
        let phi = &block.phis[pi];
        let mut entry = None;
        for (&pred, &arg) in block.preds.iter().zip(&phi.args) {
            if !loop_blocks.contains(&pred) {
                match entry {
                    None => entry = Some(arg),
                    Some(prev) if prev == arg => {}
                    Some(_) => return Some(phi_val),
                }
            }
        }
        entry
    }
}


pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn const_u32(op: &Operand) -> Option<u32> {
    match *op {
        Operand::Literal(k) => Some(k),
        Operand::Const(c @ 128..=192) => Some(u32::from(c - 128)),
        Operand::Const(c @ 193..=208) => Some((-(i32::from(c - 192))) as u32),
        Operand::Const(240) => Some(0.5f32.to_bits()),
        Operand::Const(241) => Some((-0.5f32).to_bits()),
        Operand::Const(242) => Some(1.0f32.to_bits()),
        Operand::Const(243) => Some((-1.0f32).to_bits()),
        Operand::Const(244) => Some(2.0f32.to_bits()),
        Operand::Const(245) => Some((-2.0f32).to_bits()),
        Operand::Const(246) => Some(4.0f32.to_bits()),
        Operand::Const(247) => Some((-4.0f32).to_bits()),
        Operand::Scalar { code, .. } if code == crate::ShaderIr::Gfx10::NULL => Some(0),
        _ => None,
    }
}


pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn read_op_word(inst: &Inst, op: &Operand, word: u8) -> Option<Value> {
    match *op {
        Operand::Scalar { code, .. } if code != crate::ShaderIr::Gfx10::NULL => {
            inst.read(Reg::S(code + word))
        }
        Operand::Vector { reg, .. } => inst.read(Reg::V(reg.wrapping_add(word))),
        _ => None,
    }
}


pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn read_op(inst: &Inst, op: &Operand) -> Option<Value> {
    read_op_word(inst, op, 0)
}


pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn primary_write(inst: &Inst) -> Option<Value> {
    match &inst.fields {
        Fields::Valu(v) => match v.dst {
            Some(Operand::Vector { reg, .. }) => inst.write(Reg::V(reg)),
            Some(Operand::Scalar { code, .. }) if code != crate::ShaderIr::Gfx10::NULL => {
                inst.write(Reg::S(code))
            }
            _ => None,
        },
        Fields::Sop { dst, .. } => match dst {
            Some(Operand::Scalar { code, .. }) if *code != crate::ShaderIr::Gfx10::NULL => {
                inst.write(Reg::S(*code))
            }
            _ => None,
        },
        Fields::Flat {
            dst: Some(Operand::Vector { reg, .. }),
            ..
        } => inst.write(Reg::V(*reg)),
        _ => None,
    }
}

