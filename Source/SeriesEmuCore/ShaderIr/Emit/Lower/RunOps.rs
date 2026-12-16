use super::*;

impl<'a> Lower<'a> {
pub(in crate::ShaderIr::Emit::Lower) fn run(mut self) -> Result<Lowered, Stop> {
        let p = self.x.p;
        self.halves_only = self.places_read_as_halves();
        let order = crate::ShaderIr::IrCore::reverse_postorder(&p.blocks);
        for (n, &b) in order.iter().enumerate() {
            self.rpo[b] = n;
        }
        for (n, &b) in order.iter().enumerate() {
            self.block[b] = Some(if n == 0 {
                self.s.entry
            } else {
                self.s.m.new_block()
            });
        }

        let mut counted = None;
        for &b in &order {
            if self.rq.by_header.contains_key(&b) || self.rq.skipped_blocks.contains(&b) {
                continue;
            }
            let back = |q: usize| self.block[q].is_some() && self.rpo[b] <= self.rpo[q];
            let header = p.blocks[b].preds.iter().any(|&q| back(q))
                && counted
                    .get_or_insert_with(|| super::super::Counted::Counted::new(p))
                    .passes(b, back)
                    .is_none();
            if header {
                let blk = self.block[b].expect("reachable");
                let phi = self.s.m.phi(blk, self.s.t.i32);
                self.counters.insert(b, (phi, Vec::new()));
            }
        }
        if !self.left.is_empty() {
            for (k, site) in self.left.iter().enumerate() {
                for b in (0..p.blocks.len()).filter(|&b| site.region[b]) {
                    let later = |o: usize| self.rpo[self.left[o].block] < self.rpo[site.block];
                    if self.rpo[site.block] != usize::MAX && self.inner[b].is_none_or(later) {
                        self.inner[b] = Some(k);
                    }
                }
            }
            self.ways = crate::ShaderIr::IrCore::ways(p);
        }
        self.cur = self.s.entry;
        self.inputs()?;
        self.hoist_lds_inits();
        if self.s.pixel && QUAD_MASK.get() {
            let position = self
                .s
                .inputs
                .iter()
                .position(|e| e.kind == 3)
                .expect("declared in `Lower::new`");
            let mask = self.host_word(RootType::Other(super::super::Shader::USER_QUAD_MASK), 0, 0);
            let entry = self.s.entry;
            self.s.kill_by_quad_mask(entry, position, mask);
        }
        if let Some(mesh) = self.s.mesh {
            self.mesh_prologue(mesh).map_err(|w| unsupported(0, w))?;
            self.block[order[0]] = Some(self.cur);
        }
        for &b in &order {
            if self.rq.skipped_blocks.contains(&b) {
                continue;
            }
            self.cur = self.block[b].expect("reachable");
            self.cur_ir = b;
            self.in_inst_block = Some(b);
            if self.rq.by_header.contains_key(&b) {
                self.emit_ray_query(b)?;
                continue;
            }
            if let Some(mids) = self.rq.merged_by_block.get(&b).cloned() {
                for midx in mids {
                    let v = self.s.m.phi(self.cur, self.s.t.i32);
                    self.rq_merge_phis.insert(midx, v);
                }
            }
            for (i, phi) in p.blocks[b].phis.iter().enumerate() {
                let val = match phi.reg {
                    Reg::S(c) if c == EXEC || c == EXEC + 1 => Val::Missing("a lane mask"),
                    _ if self.bad.contains_key(&phi.value) => Val::Missing(self.bad[&phi.value]),
                    Reg::Scc => {
                        let v = self.s.m.phi(self.cur, self.s.t.i1);
                        self.data_phis.push((v, b, i));
                        Val::Bit(v)
                    }
                    _ => {
                        let v = self.s.m.phi(self.cur, self.s.t.i32);
                        self.data_phis.push((v, b, i));
                        Val::I32(v)
                    }
                };
                if self.made_of.makes.contains(&phi.value) {
                    let m = self.s.m.phi(self.cur, self.s.t.i32);
                    self.made_phis.push((m, b, i));
                    self.made.insert(phi.value, m);
                }
                self.vals.insert(phi.value, val);

                if self.scalars.needed.contains(&phi.value) && !self.bad.contains_key(&phi.value) {
                    let v = self.s.m.phi(self.cur, self.s.t.i32);
                    self.free_phis.push((v, b, i));
                    self.free.insert(phi.value, v);
                }
            }
            if self
                .lds_meet
                .as_ref()
                .is_some_and(|(_, meet)| meet[b].start)
            {
                let left = self.lds_left.start.get(b).copied().unwrap_or(false);
                self.lds_counts[usize::from(left)] += 1;
                if !left {
                    self.lds_meeting();
                }
            }
            let mut i = 0;
            self.mode16 = self.round16[b];
            while i < p.blocks[b].insts.len() {
                self.inst(b, i)?;
                self.cur_guard_bool = None;
                self.mode16 = round16_after(&p.blocks[b].insts[i], self.mode16);
                if let Some(end) = self.sections[b].get(&i).map(|s| s.end) {
                    self.close_span();
                    for j in i + 1..end {
                        self.section_inst(b, j, i);
                        self.mode16 = round16_after(&p.blocks[b].insts[j], self.mode16);
                    }
                    i = end;
                    continue;
                }
                i += 1;
            }
            self.close_span();
            self.mask_ok = self.mask_data == MaskData::Console;
            if self.lds_meet.as_ref().is_some_and(|(_, meet)| meet[b].exit) {
                let left = self.lds_left.exit.get(b).copied().unwrap_or(false);
                self.lds_counts[usize::from(left)] += 1;
                if !left {
                    self.lds_meeting();
                }
            }
            self.tail[b] = Some(self.cur);
            self.exit(b)?;
            self.in_inst_block = None;
        }
        self.in_inst_block = None;
        self.cur_guard_bool = None;
        self.fill_phis()?;
        self.fill_exported_lanes();
        self.settle_left()?;

        if !(self.pending_masks.is_empty()
            && self.made_phis.is_empty()
            && self.data_phis.is_empty()
            && self.free_phis.is_empty()
            && self.rq_merge_phis.is_empty())
        {
            return Err(unsupported(0, "a join made after the joins were filled"));
        }
        if LANE_PAIRS.get() {
            self.s
                .pair_lanes(MEETING_MODE)
                .map_err(|w| unsupported(0, w))?;
        }
        let user_data = self.user_reads.values().copied().collect();
        self.s.samplers = self.samplers.len() as u32;
        let root_cbvs = self.s.root_cbvs.iter().map(|r| r.0).collect();
        let root_srvs = self.s.root_srvs.iter().map(|r| r.0).collect();
        let root_uavs = self.s.root_uavs.iter().map(|r| r.0).collect();
        let cmp_samplers = self.s.cmp_samplers;
        let wave_size = self.s.wave_size;
        #[cfg(test)]
        let rovs = self.s.flags & Flags::ROVS != 0;
        #[cfg(test)]
        let lds_dwords = self.s.lds_dwords;
        #[cfg(test)]
        let exit_discard_values = self.s.m.test_discard_values();
        let dxil = {
            let _zone = crate::Profiling::zone!("shader: write DXIL");
            self.s.finish()
        };
        Ok(Lowered {
            #[cfg(test)]
            exit_discard_values,
            wave_size,
            meets: self.meets,
            #[cfg(test)]
            rovs,
            #[cfg(test)]
            lds_dwords,
            #[cfg(test)]
            legacy_mul_guard_checks: self.legacy_mul_guard_checks,
            cmp_samplers,
            root_cbvs,
            root_srvs,
            root_uavs,
            half_views: std::mem::take(&mut self.half_views).into_iter().collect(),
            half_accesses: self.half_accesses,
            lds_meetings: self.lds_counts,
            constant_reads: self
                .constant_reads
                .iter()
                .map(|(&(slot, dword), &(end, computed))| (slot, dword, end, computed))
                .collect(),
            slot_views: std::mem::take(&mut self.slot_entries).into_iter().collect(),
            dxil,
            user_data,
            samplers: self.samplers,
            ray_queries: super::super::RayQueries::default(),
        })
    }

    // Export validity follows the invocation's actual DXIL path, including
    // split edges and blocks introduced by lowering. A shared end must not
    // discard the exporting arm merely because another arm writes nothing.
    pub(in crate::ShaderIr::Emit::Lower) fn pixel_exported_at(&mut self, block: usize) -> V {
        if self.exported_blocks.contains(&block) {
            return self.s.m.bool(true);
        }
        if block == self.s.entry {
            return self.s.m.bool(false);
        }
        if let Some(&v) = self.exported_lanes.get(&block) {
            return v;
        }
        let v = self.s.m.phi(block, self.s.t.i1);
        self.exported_lanes.insert(block, v);
        v
    }

    fn fill_exported_lanes(&mut self) {
        if self.exported_lanes.is_empty() { return; }
        let preds = self.s.m.predecessors();
        let mut todo: Vec<usize> = self.exported_lanes.keys().copied().collect();
        let mut filled = FxSet::default();
        while let Some(block) = todo.pop() {
            if !filled.insert(block) { continue; }
            let phi = self.exported_lanes[&block];
            let mut incoming = Vec::new();
            for &pred in &preds[block] {
                let value = self.pixel_exported_at(pred);
                if self.exported_lanes.contains_key(&pred) && !filled.contains(&pred) {
                    todo.push(pred);
                }
                incoming.push((value, pred));
            }
            self.s.m.set_phi(phi, incoming);
        }
    }

    pub(in crate::ShaderIr::Emit::Lower) fn inputs(&mut self) -> Result<(), Stop> {
        let io_inputs: HashMap<Value, Input> = self.x.io.inputs.iter().copied().collect();
        for &(reg, v) in &self.x.p.inputs {
            let val = match reg {
                Reg::S(_) if self.params.contains_key(&v) => continue,

                Reg::V(_) if matches!(io_inputs.get(&v), Some(Input::Barycentric { .. })) => {
                    continue;
                }
                Reg::S(n) => match io_inputs.get(&v) {
                    Some(&input) => self.input(input),

                    None if n <= 105 && self.x.io.initialized_sgprs.is_some_and(|k| n >= k) => {
                        Val::I32(self.s.m.i32(0))
                    }

                    None if n >= crate::ShaderIr::IrCore::PARKED => Val::I32(self.s.m.i32(0)),

                    None if self.pops_sgpr(n) => Val::I32(self.s.m.i32(1)),
                    None => Val::Missing("a hardware SGPR input"),
                },
                Reg::Scc => Val::Missing("SCC on entry"),
                Reg::V(_) => match io_inputs.get(&v) {
                    Some(&input) => self.input(input),

                    None => Val::I32(self.s.m.i32(0)),
                },
            };
            self.vals.insert(v, val);
        }
        Ok(())
    }

    pub(in crate::ShaderIr::Emit::Lower) fn input(&mut self, input: Input) -> Val {
        let (kind, col) = match input {
            Input::VertexId => (1, 0),
            Input::InstanceId => (2, 0),
            Input::Position(c) => (3, c),
            Input::Attribute { row, channel } => {
                return match self.find_input(row, channel) {
                    Some((id, col)) => self.load_input(id, col),
                    None => Val::Missing("a vertex input the signature lacks"),
                };
            }
            Input::Barycentric { kind, index } => return self.barycentric(kind, index),
            Input::PrimitiveId => return Val::Missing("the primitive id"),

            Input::FrontFace => (13, 0),
            Input::ThreadIdInGroup(c) => return self.thread_id(c),
            Input::GroupId(c) => {
                let id = self.compute_id("groupId.i32", 94, c);
                if !self.one_dimensional() {
                    return id;
                }
                let Val::I32(id) = id else { unreachable!() };
                let base = self.host_word(RootType::Other(super::super::Shader::USER_GROUP_BASE), 0, 0);
                return Val::I32(self.s.m.bin(self.s.entry, Bin::Add, id, base));
            }
            Input::GroupInfo => return Val::Missing("the thread-group info SGPR"),
            Input::MeshGroup => {
                let Val::I32(g) = self.compute_id("groupId.i32", 94, 0) else {
                    unreachable!()
                };
                let n = self.s.m.i32(self.x.mesh_stride);
                return Val::I32(self.s.m.bin(self.s.entry, Bin::Mul, g, n));
            }
            Input::MergedWaveInfo => {
                let f = self.mesh_thread();
                let shift = self.s.m.i32(self.wave().trailing_zeros());
                let w = self.s.m.bin(self.s.entry, Bin::LShr, f, shift);
                let k24 = self.s.m.i32(24);
                return Val::I32(self.s.m.bin(self.s.entry, Bin::Shl, w, k24));
            }
            _ => return Val::Missing("a pixel system input"),
        };
        let free = self
            .s
            .inputs
            .iter()
            .filter_map(|e| e.row)
            .map(|r| r + 1)
            .max()
            .unwrap_or(0);
        let id = match self.s.inputs.iter().position(|e| e.kind == kind) {
            Some(id) => {
                if kind != 3 {
                    self.s.inputs[id].row.get_or_insert(free);
                }
                id
            }
            None if kind >= 3 => return Val::Missing("a pixel system input the signature lacks"),
            None => {
                let row = self
                    .s
                    .inputs
                    .iter()
                    .filter_map(|e| e.row)
                    .map(|r| r + 1)
                    .max()
                    .unwrap_or(0);
                self.s.inputs.push(SigElement {
                    name: ["", "SV_VertexID", "SV_InstanceID"][kind as usize].into(),
                    index: 0,
                    kind,
                    comp: 5,
                    interp: 0,
                    row: Some(row),
                    col: 0,
                    cols: 1,
                    usage: 0,
                    half: false,
                });
                self.s.inputs.len() - 1
            }
        };
        self.load_input(id, col)
    }

    pub(in crate::ShaderIr::Emit::Lower) fn one_dimensional(&self) -> bool {
        const MOST: u32 = 20;
        let reads = |c| self.x.io.inputs.iter().any(|i| i.1 == Input::GroupId(c));
        let words = self
            .x
            .native
            .layout
            .iter()
            .map(|e| u32::from(e.user_data) + e.sgprs)
            .max()
            .unwrap_or(0);
        matches!(self.x.native.io, StageIo::Cs(_))
            && reads(0)
            && !reads(1)
            && !reads(2)
            && words <= MOST
            && !crate::ShaderIr::Spill::is_spilled(self.x.native)
    }

    pub(in crate::ShaderIr::Emit::Lower) fn compute_id(&mut self, name: &str, opcode: u32, c: u8) -> Val {
        let (entry, c) = (self.s.entry, self.s.m.i32(u32::from(c)));
        Val::I32(
            self.s
                .op(entry, name, Attr::ReadNone, self.s.t.i32, opcode, &[c]),
        )
    }

    pub(in crate::ShaderIr::Emit::Lower) fn find_input(&self, row: u8, channel: u8) -> Option<(usize, u8)> {
        self.s.inputs.iter().enumerate().find_map(|(id, e)| {
            let r = e.row?;

            (r == u32::from(row) && channel >= e.col && channel < e.col + e.cols)
                .then(|| (id, channel - e.col))
        })
    }

    pub(in crate::ShaderIr::Emit::Lower) fn load_input(&mut self, id: usize, col: u8) -> Val {
        if self.s.inputs[id].half {
            return Val::Missing("a 16-bit input");
        }
        self.load_any_input(id, col)
    }

    pub(in crate::ShaderIr::Emit::Lower) fn load_any_input(&mut self, id: usize, col: u8) -> Val {
        let e = &mut self.s.inputs[id];
        e.usage |= 1 << col;
        let (int, bit) = (e.comp != 9, e.comp == 1);
        let ty = if bit {
            self.s.t.i1
        } else if int {
            self.s.t.i32
        } else {
            self.s.t.f32
        };
        let suffix = if bit {
            ".i1"
        } else if int {
            ".i32"
        } else {
            ".f32"
        };
        let entry = self.s.entry;
        let args = [
            self.s.m.i32(id as u32),
            self.s.m.i32(0),
            self.s.m.i8(col),
            self.s.m.undef(self.s.t.i32),
        ];
        let v = self.s.op(
            entry,
            &format!("loadInput{suffix}"),
            Attr::ReadNone,
            ty,
            4,
            &args,
        );
        if bit {
            let z = self.s.m.cast(entry, Cast::ZExt, v, self.s.t.i32);
            Val::I32(z)
        } else if int {
            Val::I32(v)
        } else {
            Val::I32(self.s.m.cast(entry, Cast::Bitcast, v, self.s.t.i32))
        }
    }

    pub(in crate::ShaderIr::Emit::Lower) fn pops_sgpr(&self, n: u8) -> bool {
        if !self.pops {
            return false;
        }
        let StageIo::Ps { rsrc2, .. } = self.x.native.io else {
            return false;
        };
        let layout_user = self
            .x
            .native
            .layout
            .iter()
            .map(|r| u32::from(r.user_data) + r.sgprs)
            .max()
            .unwrap_or(0);
        let rsrc_user = (rsrc2 >> 1) & 0x1F;
        let user = if rsrc_user > 0 {
            rsrc_user.max(layout_user)
        } else {
            layout_user.clamp(8, 104)
        };
        u32::from(n) == user || u32::from(n) == user + 1
    }

    pub(in crate::ShaderIr::Emit::Lower) fn get(&mut self, v: Value) -> Result<Val, Why> {
        if !self.keeping && self.phi_at.contains_key(&v) {
            self.read_phis.insert(v);
            let conds = match self.in_inst_block {
                Some(u) if !self.unguarded && self.inner.get(u).copied().flatten().is_none() => {
                    let mut c = Vec::new();
                    let r = self.x.st.reach[u];
                    if r != Bool::TRUE {
                        c.push((r, true));
                    }
                    if let Some(g) = self.cur_guard_bool
                        && g != Bool::TRUE
                        && g != r
                    {
                        c.push((g, true));
                    }
                    c
                }
                _ => Vec::new(),
            };
            let sites = self.read_phi_sites.entry(v).or_default();
            if conds.is_empty() {
                if sites.first().is_none_or(|s| !s.is_empty()) {
                    sites.clear();
                    sites.push(Vec::new());
                }
            } else if sites.first().is_none_or(|s| !s.is_empty()) && !sites.contains(&conds) {
                if sites.len() >= 8 {
                    sites.clear();
                    sites.push(Vec::new());
                } else {
                    sites.push(conds);
                }
            }
        }

        if self.free_on
            && let Some(&f) = self.free.get(&v)
        {
            return Ok(Val::I32(f));
        }
        let is_mask = self.x.st.masks.contains_key(&v) || self.x.st.highs.contains_key(&v);
        match self.vals.get(&v) {
            Some(&Val::Missing(_)) | None if self.mask_ok && is_mask => {
                return self.mask_dword(v).map(Val::I32);
            }
            Some(&Val::Missing(w)) => return Err(w),
            Some(&val) => return Ok(val),
            None => {}
        }
        if let Some(&(param, dword)) = self.params.get(&v) {
            let val = self.user(param, dword);
            self.vals.insert(v, val);
            return Ok(val);
        }
        if let Some(loaded) = self.lazy_barycentric(v) {
            loaded?;
            return Ok(self.vals[&v]);
        }
        Err("a value defined after its use")
    }

    pub(in crate::ShaderIr::Emit::Lower) fn lazy_barycentric(&mut self, v: Value) -> Option<Result<(), Why>> {
        let (kind, index) = self.x.io.inputs.iter().find_map(|&(w, i)| match i {
            Input::Barycentric { kind, index } if w == v => Some((kind, index)),
            _ => None,
        })?;
        let val = self.barycentric(kind, index);
        self.vals.insert(v, val);
        Some(match val {
            Val::Missing(w) => Err(w),
            _ => Ok(()),
        })
    }

    
}
