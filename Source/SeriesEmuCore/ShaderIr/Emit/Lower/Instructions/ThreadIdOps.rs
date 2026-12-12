use super::super::*;

impl<'a> Lower<'a> {
pub(in crate::ShaderIr::Emit::Lower) fn thread_id(&mut self, c: u8) -> Val {
        if !self.console_lanes && !self.s.flat_group() {
            return self.compute_id("threadIdInGroup.i32", 95, c);
        }
        let [x, y, _] = self.s.threads.expect("compute");
        let e = self.s.entry;
        let i32t = self.s.t.i32;
        if !self.console_lanes {
            let f = self.s.op(
                e,
                "flattenedThreadIdInGroup.i32",
                Attr::ReadNone,
                i32t,
                96,
                &[],
            );
            let (xk, yk, xy) = (self.s.m.i32(x), self.s.m.i32(y), self.s.m.i32(x * y));
            return Val::I32(match c {
                0 => self.s.m.bin(e, Bin::URem, f, xk),
                1 => {
                    let t = self.s.m.bin(e, Bin::UDiv, f, xk);
                    self.s.m.bin(e, Bin::URem, t, yk)
                }
                _ => self.s.m.bin(e, Bin::UDiv, f, xy),
            });
        }
        if self.halves.is_some() {
            let f = self.console_thread();
            self.s.flags |= Flags::WAVE_OPS;
            let (xk, yk, xy) = (self.s.m.i32(x), self.s.m.i32(y), self.s.m.i32(x * y));
            return Val::I32(match c {
                0 => self.s.m.bin(e, Bin::URem, f, xk),
                1 => {
                    let t = self.s.m.bin(e, Bin::UDiv, f, xk);
                    self.s.m.bin(e, Bin::URem, t, yk)
                }
                _ => self.s.m.bin(e, Bin::UDiv, f, xy),
            });
        }
        let flat = self.s.op(
            e,
            "flattenedThreadIdInGroup.i32",
            Attr::ReadNone,
            i32t,
            96,
            &[],
        );
        let first = self.s.op(
            e,
            "waveReadLaneFirst.i32",
            Attr::NoUnwind,
            i32t,
            118,
            &[flat],
        );
        let wave = self.s.wave_size.expect("set with console lanes");
        let mask = self.s.m.i32(!(wave - 1));
        let base = self.s.m.bin(e, Bin::And, first, mask);
        let lane = self.lane_index();
        let f = self.s.m.bin(e, Bin::Add, base, lane);
        self.s.flags |= Flags::WAVE_OPS;
        let (xk, yk, xy) = (self.s.m.i32(x), self.s.m.i32(y), self.s.m.i32(x * y));
        Val::I32(match c {
            0 => self.s.m.bin(e, Bin::URem, f, xk),
            1 => {
                let t = self.s.m.bin(e, Bin::UDiv, f, xk);
                self.s.m.bin(e, Bin::URem, t, yk)
            }
            _ => self.s.m.bin(e, Bin::UDiv, f, xy),
        })
    }

    pub(in crate::ShaderIr::Emit::Lower) fn mesh_prologue(&mut self, mut mesh: super::super::super::Shader::Mesh) -> Result<(), Why> {
        let threads = self.s.threads.expect("mesh")[0];
        if mesh.topology != 2 {
            return Err("a mesh shader not drawing triangles");
        }
        if threads > 128 || mesh.max_vertices > 256 || mesh.max_primitives > 256 {
            return Err("a mesh shader beyond host limits");
        }

        use super::super::super::ContainerFormat::{MESH_OUTPUT_LIMIT, mesh_output_bytes};
        let (outputs, prims) = (&self.s.outputs, &self.s.prims);
        let fits = |m: super::super::super::Shader::Mesh| {
            mesh_output_bytes(outputs, prims, m.max_vertices, m.max_primitives) <= MESH_OUTPUT_LIMIT
        };
        if !fits(mesh) {
            mesh.max_vertices = mesh.max_vertices.min(threads);
            mesh.max_primitives = mesh.max_primitives.min(threads);

            self.s.mesh = Some(mesh);
        }
        let e = self.s.entry;
        let void = self.s.t.void;
        let (v, p) = (
            self.s.m.i32(mesh.max_vertices),
            self.s.m.i32(mesh.max_primitives),
        );
        self.s
            .op(e, "setMeshOutputCounts", Attr::NoUnwind, void, 168, &[v, p]);
        let flat = self.mesh_thread();
        let z = self.s.m.i32(0);

        let passes = mesh.max_primitives.div_ceil(threads.max(1));
        for pass in 0..passes {
            let index = if pass == 0 {
                flat
            } else {
                let past = self.s.m.i32(pass * threads);
                self.s.m.bin(self.cur, Bin::Add, flat, past)
            };
            let guard = ((pass + 1) * threads > mesh.max_primitives)
                .then(|| self.s.m.cmp(self.cur, Pred::IULT, index, p));
            let at = self.begin_guarded(guard);
            self.s.op(
                self.cur,
                "emitIndices",
                Attr::NoUnwind,
                void,
                169,
                &[index, z, z, z],
            );
            self.end_guarded(at, &[]);
        }
        Ok(())
    }

    pub(in crate::ShaderIr::Emit::Lower) fn mesh_thread(&mut self) -> V {
        if let Some(f) = self.flat {
            return f;
        }
        let e = self.s.entry;
        let f = self.s.op(
            e,
            "flattenedThreadIdInGroup.i32",
            Attr::ReadNone,
            self.s.t.i32,
            96,
            &[],
        );
        self.flat = Some(f);
        f
    }

    pub(in crate::ShaderIr::Emit::Lower) fn wave(&self) -> u32 {
        if self.x.native.wave64 { 64 } else { 32 }
    }

    pub(in crate::ShaderIr::Emit::Lower) fn lane_index(&mut self) -> V {
        if self.s.mesh.is_some() {
            let f = self.mesh_thread();
            let m = self.s.m.i32(self.wave() - 1);
            return self.s.m.bin(self.s.entry, Bin::And, f, m);
        }
        self.s.op(
            self.cur,
            "waveGetLaneIndex",
            Attr::ReadOnly,
            self.s.t.i32,
            111,
            &[],
        )
    }

    pub(in crate::ShaderIr::Emit::Lower) fn quad_pick(&mut self, x: V, src: V) -> V {
        self.s.flags |= Flags::WAVE_OPS;
        let c = self.cur;
        let three = self.s.m.i32(3);
        let q = self.s.m.bin(c, Bin::And, src, three);
        let mut r = x;
        for n in 0..4 {
            let kn = self.s.m.i32(n);
            let read = self.s.op(
                c,
                "quadReadLaneAt.i32",
                Attr::NoUnwind,
                self.s.t.i32,
                122,
                &[x, kn],
            );
            let is = self.s.m.cmp(c, Pred::EQ, q, kn);
            r = self.s.m.select(c, is, read, r);
        }
        r
    }

    pub(in crate::ShaderIr::Emit::Lower) fn quad_read(&mut self, x: V, pick: [u32; 4]) -> V {
        self.s.flags |= Flags::WAVE_OPS;
        let c = self.cur;
        let i32t = self.s.t.i32;
        if pick.iter().all(|&q| q == pick[0]) {
            let k = self.s.m.i32(pick[0]);
            return self
                .s
                .op(c, "quadReadLaneAt.i32", Attr::NoUnwind, i32t, 122, &[x, k]);
        }

        let by: [u32; 4] = std::array::from_fn(|p| pick[p] ^ p as u32);
        let mut across = [None; 4];
        across[0] = Some(x);
        for &d in &by {
            if across[d as usize].is_none() {
                let op = self.s.m.i8(d as u8 - 1);
                across[d as usize] =
                    Some(
                        self.s
                            .op(c, "quadOp.i32", Attr::NoUnwind, i32t, 123, &[x, op]),
                    );
            }
        }
        let read = |d: u32| across[d as usize].expect("made above");
        if by.iter().all(|&d| d == by[0]) {
            return read(by[0]);
        }
        let pos = self.quad_position();
        let mut r = read(by[0]);
        for p in 1..4u32 {
            if by[p as usize] != by[0] {
                let kp = self.s.m.i32(p);
                let is = self.s.m.cmp(c, Pred::EQ, pos, kp);
                r = self.s.m.select(c, is, read(by[p as usize]), r);
            }
        }
        r
    }

    pub(in crate::ShaderIr::Emit::Lower) fn quad_lanes(&mut self, v: Value, x: V) -> [V; 3] {
        self.s.flags |= Flags::WAVE_OPS;
        let every = self
            .quad_every
            .get_or_insert_with(|| all_lane_blocks(self.x.st))
            .clone();
        let runs = |b: usize| {
            every
                .as_ref()
                .is_some_and(|e| e.get(b).copied().unwrap_or(false))
        };
        let mut at = if runs(self.cur_ir) {
            self.cur
        } else {
            match self.def_block_of(v) {
                None => self.s.entry,
                Some(d) if runs(d) => self.tail[d].unwrap_or(self.cur),
                Some(_) => self.cur,
            }
        };
        let i32t = self.s.t.i32;

        let x = if at == self.cur {
            x
        } else {
            match self.vals.get(&v) {
                Some(&Val::I32(y)) => y,
                Some(&Val::Bit(b)) => self.s.m.cast(at, Cast::ZExt, b, i32t),
                _ => {
                    at = self.cur;
                    x
                }
            }
        };
        let lane = self
            .s
            .op(at, "waveGetLaneIndex", Attr::ReadOnly, i32t, 111, &[]);
        let not3 = self.s.m.i32(!3);
        let first = self.s.m.bin(at, Bin::And, lane, not3);
        let mut r = [x; 3];
        for (k, slot) in r.iter_mut().enumerate() {
            let src = if k == 0 {
                first
            } else {
                let kk = self.s.m.i32(k as u32);
                self.s.m.bin(at, Bin::Or, first, kk)
            };
            *slot = self.s.op(
                at,
                "waveReadLaneAt.i32",
                Attr::NoUnwind,
                i32t,
                117,
                &[x, src],
            );
        }
        r
    }

    pub(in crate::ShaderIr::Emit::Lower) fn quad_position(&mut self) -> V {
        if let Some(p) = self.quad_pos {
            return p;
        }
        let e = self.s.entry;
        let i32t = self.s.t.i32;
        let lane = self
            .s
            .op(e, "waveGetLaneIndex", Attr::ReadOnly, i32t, 111, &[]);
        let mut pos = self.s.m.i32(0);
        for n in 1..4 {
            let kn = self.s.m.i32(n);
            let theirs = self.s.op(
                e,
                "quadReadLaneAt.i32",
                Attr::NoUnwind,
                i32t,
                122,
                &[lane, kn],
            );
            let is = self.s.m.cmp(e, Pred::EQ, theirs, lane);
            pos = self.s.m.select(e, is, kn, pos);
        }
        self.quad_pos = Some(pos);
        pos
    }

    pub(in crate::ShaderIr::Emit::Lower) fn quad_live(&mut self, v: Value) -> Result<V, Why> {
        if let Some(&q) = self.quad_live.get(&v) {
            return Ok(q);
        }
        let t = self.s.m.bool(true);
        let at = self.def_block_of(v);
        if !self.s.pixel || at != Some(self.cur_ir) {
            return Ok(t);
        }
        let whole = self
            .quad_whole
            .get_or_insert_with(|| quad_blocks(self.x.st));
        let live = self.x.st.masks.get(&v).copied();
        let (true, Some(live)) = (whole.as_ref().is_some_and(|w| w[self.cur_ir]), live) else {
            if self.quad_live_on.insert(v) {
                LIVE_QUADS.with(|n| n.set([n.get()[0], n.get()[1] + 1]));
            }
            return Ok(t);
        };
        let c = self.cur;
        let own = self.boolean(live, c)?;
        self.s.flags |= Flags::WAVE_OPS;
        let helper = self
            .s
            .op(c, "isHelperLane.i1", Attr::ReadOnly, self.s.t.i1, 221, &[]);
        let not_helper = self.s.m.bin(c, Bin::Xor, helper, t);
        let own = self.s.m.bin(c, Bin::And, own, not_helper);
        let own = self.s.m.cast(c, Cast::ZExt, own, self.s.t.i32);
        let mut any = own;
        for n in 0..4 {
            let kn = self.s.m.i32(n);
            let read = self.s.op(
                c,
                "quadReadLaneAt.i32",
                Attr::NoUnwind,
                self.s.t.i32,
                122,
                &[own, kn],
            );
            any = self.s.m.bin(c, Bin::Or, any, read);
        }
        let z = self.s.m.i32(0);
        let q = self.s.m.cmp(c, Pred::NE, any, z);
        LIVE_QUADS.with(|n| n.set([n.get()[0] + 1, n.get()[1]]));
        self.quad_live.insert(v, q);
        Ok(q)
    }

    pub(in crate::ShaderIr::Emit::Lower) fn helper_reads_own(&mut self, own: V, first: V) -> V {
        if !self.s.pixel {
            return first;
        }
        let c = self.cur;
        let helper = self
            .s
            .op(c, "isHelperLane.i1", Attr::ReadOnly, self.s.t.i1, 221, &[]);
        self.s.m.select(c, helper, own, first)
    }

    pub(in crate::ShaderIr::Emit::Lower) fn first_lane(&mut self, x: V, guard: Option<V>) -> (V, V) {
        let c = self.cur;
        let i32t = self.s.t.i32;
        self.s.flags |= Flags::WAVE_OPS;
        let first = self
            .s
            .op(c, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[x]);
        let Some(g) = guard else {
            return (first, self.s.m.bool(true));
        };
        let four = self.s.m.named_struct("dx.types.fouri32", vec![i32t; 4]);
        let r = self
            .s
            .op(c, "waveActiveBallot", Attr::NoUnwind, four, 116, &[g]);
        let (lo, hi) = (self.s.m.extract(c, r, 0), self.s.m.extract(c, r, 1));
        let (z, k32) = (self.s.m.i32(0), self.s.m.i32(32));

        let flo = self
            .s
            .op(c, "unaryBits.i32", Attr::ReadNone, i32t, 32, &[lo]);
        let fhi = self
            .s
            .op(c, "unaryBits.i32", Attr::ReadNone, i32t, 32, &[hi]);
        let fhi = self.s.m.bin(c, Bin::Add, fhi, k32);
        let in_lo = self.s.m.cmp(c, Pred::NE, lo, z);
        let in_hi = self.s.m.cmp(c, Pred::NE, hi, z);
        let any = self.s.m.bin(c, Bin::Or, in_lo, in_hi);
        let lane = self.s.m.select(c, in_lo, flo, fhi);

        let me = if LANE_PAIRS.get() {
            z
        } else {
            self.s
                .op(c, "waveGetLaneIndex", Attr::ReadOnly, i32t, 111, &[])
        };
        let lane = self.s.m.select(c, any, lane, me);
        let at = self.read_lane(x, lane);
        (self.s.m.select(c, any, at, first), any)
    }

    pub(in crate::ShaderIr::Emit::Lower) fn read_lane(&mut self, x: V, lane: V) -> V {
        self.s.op(
            self.cur,
            "waveReadLaneAt.i32",
            Attr::NoUnwind,
            self.s.t.i32,
            117,
            &[x, lane],
        )
    }

    pub(in crate::ShaderIr::Emit::Lower) fn lane_reads(&mut self, inst: &Inst, x: V, lane: V) -> V {
        let b = self.cur_ir;
        if let Some(&r) = self.lane_batch.get(&(b, inst.machine.offset)) {
            return r;
        }
        let (first, per) = self.batch_slots.expect("checked by the caller");
        let insts = &self.x.p.blocks[b].insts;
        let at = insts
            .iter()
            .position(|q| std::ptr::eq(q, inst))
            .unwrap_or(insts.len());
        let mut batch: Vec<(usize, V)> = vec![(inst.machine.offset, x)];
        let src0 = self.src0.take();
        for (j, q) in insts.iter().enumerate().skip(at + 1) {
            if batch.len() as u32 == per {
                break;
            }
            let in_section = self.sections[b]
                .iter()
                .any(|(&s, sec)| j >= s && j <= sec.end);
            if q.name() != "v_readlane_b32" || in_section {
                continue;
            }

            if let (Ok(xq), Ok(lq)) = (self.src(q, 0), self.src(q, 1))
                && lq == lane
            {
                batch.push((q.machine.offset, xq));
            }
        }
        self.src0 = src0;

        let e = self.s.entry;
        let thread = self.console_thread();
        let six = self.s.m.i32(6);
        let wave = self.s.m.bin(e, Bin::LShr, thread, six);
        let n = self.s.m.i32(per);
        let skip = self.s.m.bin(e, Bin::Mul, wave, n);
        let k0 = self.s.m.i32(first);
        let base = self.s.m.bin(e, Bin::Add, k0, skip);
        let cl = self.console_lane();
        let is = self.s.m.cmp(self.cur, Pred::EQ, cl, lane);
        let lds = self.s.lds();
        let guarded = self.begin_guarded(Some(is));
        for (k, &(_, v)) in batch.iter().enumerate() {
            let kk = self.s.m.i32(k as u32);
            let index = self.s.m.bin(self.cur, Bin::Add, base, kk);
            let ptr = self.s.m.element(self.cur, lds, index);
            self.s.m.store(self.cur, ptr, v);
        }
        self.end_guarded(guarded, &[]);
        let c = self.cur;
        self.group_sync(c);
        let mut mine = x;
        for (k, &(offset, _)) in batch.iter().enumerate() {
            let kk = self.s.m.i32(k as u32);
            let index = self.s.m.bin(c, Bin::Add, base, kk);
            let ptr = self.s.m.element(c, lds, index);
            let r = self.s.m.load(c, ptr);
            self.lane_batch.insert((b, offset), r);
            if k == 0 {
                mine = r;
            }
        }

        self.group_sync(c);
        mine
    }

    pub(in crate::ShaderIr::Emit::Lower) fn float_of(&mut self, v: Value) -> Result<V, Why> {
        if let Some(&f) = self.floats.get(&v) {
            return Ok(f);
        }
        let x = self.i32_of(v)?;
        Ok(self.as_float(x))
    }

    pub(in crate::ShaderIr::Emit::Lower) fn vgprs(&mut self, inst: &Inst, op: &Operand, n: u8) -> Result<Vec<V>, Why> {
        let Operand::Vector { reg, .. } = *op else {
            return Err("a vector operand");
        };
        (0..n)
            .map(|k| {
                let v = inst.read(Reg::V(reg + k)).ok_or("an unread operand")?;
                self.i32_of(v)
            })
            .collect()
    }

    
}
