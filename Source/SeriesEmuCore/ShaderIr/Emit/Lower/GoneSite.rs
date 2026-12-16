use super::*;

impl<'a> Lower<'a>
{
    pub(in crate::ShaderIr::Emit::Lower) fn gone_site(&mut self, k: usize) -> Result<Option<Gone>, Why>
    {
        if let Some(&r) = self.gone.get(&k)
        {
            return Ok(Some(r));
        }
        let site = self.left[k].block;
        let around = self.gone(site)?;
        let at = self.tail[site].ok_or("a branch left out that is lowered after its region")?;
        let &left = self
            .x
            .st
            .left
            .get(&site)
            .ok_or("a branch left out without its lane mask")?;

        let mut leaves = self.boolean(left, at)?;
        if let Some(around) = around
        {
            leaves = self.s.m.bin(at, Bin::Or, leaves, around.leaves);
        }
        let t = self.s.m.bool(true);
        let stays = self.s.m.bin(at, Bin::Xor, leaves, t);
        let i1t = self.s.t.i1;
        let mut some = self
            .s
            .op(at, "waveAnyTrue", Attr::NoUnwind, i1t, 113, &[stays]);
        self.s.flags |= Flags::WAVE_OPS;

        let whole = self.every.as_ref().is_some_and(|e| e[site]);
        let ends = self.left[k].ends
            && whole
            && !self.s.pixel
            && matches!(self.s.m.term(at), Some(Term::Br(_)));

        if self.ask.contains(&site)
        {
            let Some(slot) = self.gone_slot else
            {
                return Err("a branch left out needing more than 32 KiB of LDS");
            };
            if !whole
            {
                need(site);
                return Err("a branch left out before a meeting where not every lane runs");
            }
            let group = self.s.threads.map_or(0, |t| t.iter().product::<u32>());
            let console =
                group > 64 && group.is_multiple_of(64) && (ends || self.wavewise.contains(&site));

            let own = match self.gone_own
            {
                Some(v) => v,
                None =>
                {
                    let e = self.s.entry;
                    let thread = self.console_thread();
                    let five = self.s.m.i32(5);
                    let wave = self.s.m.bin(e, Bin::LShr, thread, five);
                    let base = self.s.m.i32(slot);
                    let v = self.s.m.bin(e, Bin::Add, base, wave);
                    self.gone_own = Some(v);
                    v
                }
            };

            let i32t = self.s.t.i32;
            let lds = self.s.lds();
            let mine = self.s.m.cast(at, Cast::ZExt, some, i32t);
            let ptr = self.s.m.element(at, lds, own);
            self.s.m.store(at, ptr, mine);
            self.group_sync(at);

            let all = if console
            {
                /*own was just stored with mine; only load the paired wave's slot*/
                let base = self.s.m.i32(slot);
                let wave = self.s.m.bin(at, Bin::Sub, own, base);
                let one = self.s.m.i32(1);
                let other = self.s.m.bin(at, Bin::Xor, wave, one);
                let other = self.s.m.bin(at, Bin::Add, base, other);
                let ptr = self.s.m.element(at, lds, other);
                let x = self.s.m.load(at, ptr);
                self.s.m.bin(at, Bin::Or, mine, x)
            }
            else
            {
                let mut acc: Option<V> = None;
                for w in 0..group.div_ceil(32)
                {
                    let k = self.s.m.i32(slot + w);
                    let ptr = self.s.m.element(at, lds, k);
                    let x = self.s.m.load(at, ptr);
                    acc = Some(match acc
                    {
                        Some(prev) => self.s.m.bin(at, Bin::Or, prev, x),
                        None => x,
                    });
                }
                acc.unwrap_or_else(|| self.s.m.i32(0))
            };

            self.group_sync(at);
            let z = self.s.m.i32(0);
            some = self.s.m.cmp(at, Pred::NE, all, z);
        }

        let mut gone = self.s.m.bin(at, Bin::Xor, some, t);
        if let Some(around) = around
            && !around.ended
        {
            gone = self.s.m.bin(at, Bin::Or, gone, around.gone);
        }
        let live = self.s.m.bin(at, Bin::Xor, gone, t);

        if ends && let Some(Term::Br(next)) = self.s.m.term(at)
        {
            let end = self.s.m.new_block();
            self.s.m.terminate(end, Term::Ret);
            self.s.m.terminate(at, Term::CondBr(gone, end, next));
            let f = self.s.m.bool(false);
            let r = Gone {
                gone: f,
                live: t,
                leaves,
                stays,
                ended: true,
            };
            self.gone.insert(k, r);
            return Ok(Some(r));
        }

        let r = Gone {
            gone,
            live,
            leaves,
            stays,
            ended: false,
        };
        self.gone.insert(k, r);
        Ok(Some(r))
    }

    pub(in crate::ShaderIr::Emit::Lower) fn open_span(&mut self, live: V)
    {
        if self.span.is_some()
        {
            return;
        }
        let (then, join) = (self.s.m.new_block(), self.s.m.new_block());
        self.s.m.terminate(self.cur, Term::CondBr(live, then, join));
        self.span = Some(Span {
            head: self.cur,
            join,
            written: Vec::new(),
        });
        self.cur = then;
    }

    pub(in crate::ShaderIr::Emit::Lower) fn close_span(&mut self)
    {
        let Some(span) = self.span.take() else { return };
        let tail = self.cur;
        self.s.m.terminate(tail, Term::Br(span.join));
        self.cur = span.join;

        for (v, other) in span.written
        {
            let (inside, isBit) = match self.vals.get(&v)
            {
                Some(&Val::I32(x)) => (x, false),
                Some(&Val::Bit(x)) => (x, true),
                _ => continue,
            };
            let ty = self.s.m.type_of(inside);
            let phi = self.s.m.phi(span.join, ty);
            self.s
                .m
                .set_phi(phi, vec![(inside, tail), (other, span.head)]);
            self.vals
                .insert(v, if isBit { Val::Bit(phi) } else { Val::I32(phi) });
            self.floats.remove(&v);
        }
    }

    pub(in crate::ShaderIr::Emit::Lower) fn spanned(
        &mut self,
        inst: &Inst,
        live: V,
        lower: impl FnOnce(&mut Self) -> Result<(), Why>,
    ) -> Result<(), Why>
    {
        self.open_span(live);

        let mut others = Vec::with_capacity(inst.writes.len());
        for &(reg, new) in &inst.writes
        {
            let old = match reg
            {
                Reg::V(_) => inst.read(reg),
                _ => None,
            };
            let span = self.span.as_ref().expect("open");
            let kept = old.and_then(|old| {
                span.written.iter().find(|w| w.0 == old).map(|w| w.1).or(
                    match self.vals.get(&old)
                    {
                        Some(&Val::I32(x)) => Some(x),
                        _ => None,
                    },
                )
            });
            others.push((new, reg, kept));
        }

        let meets = self.meets.len();
        let r = lower(self);
        if self.meets.len() != meets
        {
            return Err("a meeting inside a load that a wave with no lane left skips");
        }

        for (new, reg, kept) in others
        {
            let other = match (self.vals.get(&new), reg)
            {
                (Some(Val::Bit(_)), _) => self.s.m.bool(false),
                (Some(Val::I32(_)), _) => kept.unwrap_or_else(|| self.s.m.i32(0)),
                _ => continue,
            };
            if let Some(span) = self.span.as_mut()
            {
                span.written.push((new, other));
            }
        }
        r
    }

    pub(in crate::ShaderIr::Emit::Lower) fn settle_left(&mut self) -> Result<(), Stop>
    {
        if self.left.is_empty()
        {
            return Ok(());
        }
        let p = self.x.p;
        let offset = |b: usize| {
            p.blocks[b]
                .insts
                .last()
                .map_or(p.blocks[b].offset, |i| i.machine.offset)
        };

        for site in self.left
        {
            let woken = self.x.st.revived.iter().any(|&(x, i)| {
                site.region[x]
                    && !self.sections[x]
                        .iter()
                        .any(|(start, sec)| i >= *start && i < sec.end)
            });
            if woken || self.x.st.leaks.contains(&site.block)
            {
                return Err(unsupported(
                    offset(site.block),
                    "a branch left out whose region wakes lanes it had masked",
                ));
            }
        }

        let mut more: Vec<usize> = Vec::new();
        loop
        {
            let before = more.len();
            for (k, site) in self.left.iter().enumerate()
            {
                if !self.gone.contains_key(&k)
                    || self.ask.contains(&site.block)
                    || more.contains(&site.block)
                {
                    continue;
                }
                if self.meets.iter().chain(&more).any(|&m| site.region[m])
                {
                    more.push(site.block);
                }
            }
            if more.len() == before
            {
                break;
            }
        }

        let held: Vec<usize> = (0..self.left.len())
            .filter(|&k| self.gone.contains_key(&k) && self.alone(k) && !self.steady(k, &more))
            .map(|k| self.left[k].block)
            .collect();
        if !more.is_empty() || !held.is_empty()
        {
            return Err(Stop::Ask(more, held, Vec::new()));
        }

        let group = self.s.threads.map_or(0, |t| t.iter().product::<u32>());
        if group <= 64 || !group.is_multiple_of(64)
        {
            return Ok(());
        }

        let own: Vec<usize> = (0..self.left.len())
            .filter(|&k| {
                let site = self.left[k].block;
                self.gone.contains_key(&k)
                    && self.ask.contains(&site)
                    && !self.wavewise.contains(&site)
                    && self.steady(k, &[])
            })
            .map(|k| self.left[k].block)
            .collect();
        if own.is_empty()
        {
            Ok(())
        }
        else
        {
            Err(Stop::Ask(Vec::new(), Vec::new(), own))
        }
    }

    #[inline(always)]
    pub(in crate::ShaderIr::Emit::Lower) fn alone(&self, k: usize) -> bool
    {
        !self.console_lanes && !self.together.contains(&self.left[k].block)
    }

    pub(in crate::ShaderIr::Emit::Lower) fn steady(&self, k: usize, more: &[usize]) -> bool
    {
        let p = self.x.p;
        let n = p.blocks.len();
        let site = &self.left[k];
        let Exit::Jump(first) = p.blocks[site.block].exit else
        {
            return false;
        };

        let mut seen = vec![false; n];
        let mut stack = Vec::with_capacity(n.min(64));

        for &m in self.meets.iter().chain(more)
        {
            if !site.region[m]
            {
                continue;
            }

            seen.fill(false);
            stack.clear();
            stack.extend_from_slice(&p.blocks[m].exit.successors());
            while let Some(x) = stack.pop()
            {
                if x == m
                {
                    return false;
                }
                if seen[x] || !site.region[x]
                {
                    continue;
                }
                seen[x] = true;
                stack.extend_from_slice(&p.blocks[x].exit.successors());
            }

            seen.fill(false);
            stack.clear();
            stack.push(first);
            while let Some(x) = stack.pop()
            {
                if x == m || seen[x]
                {
                    continue;
                }
                let succs = p.blocks[x].exit.successors();
                if !site.region[x] || succs.is_empty()
                {
                    return false;
                }
                seen[x] = true;
                stack.extend_from_slice(&succs);
            }
        }
        true
    }

    #[inline(always)]
    pub(in crate::ShaderIr::Emit::Lower) fn set(&mut self, v: Option<Value>, val: Val)
    {
        if let Some(v) = v
        {
            self.vals.insert(v, val);
        }
    }

    #[inline]
    pub(in crate::ShaderIr::Emit::Lower) fn write(
        &mut self,
        inst: &Inst,
        reg: Reg,
        x: V,
        guard: Option<V>,
    )
    {
        let x = match (Self::sdwa_dst(inst), reg)
        {
            (Some((sel, unused)), Reg::V(_)) => self.place_bits(inst, reg, x, sel, unused),
            _ => x,
        };
        self.write_placed(inst, reg, x, guard);
    }

    #[inline]
    pub(in crate::ShaderIr::Emit::Lower) fn write_placed(
        &mut self,
        inst: &Inst,
        reg: Reg,
        x: V,
        guard: Option<V>,
    )
    {
        let Some(new) = inst.write(reg) else { return };

        let free = std::mem::replace(&mut self.free_on, false);
        if free && matches!(reg, Reg::V(_))
        {
            self.free.insert(new, x);
        }
        let x = match (guard, reg)
        {
            (Some(g), Reg::V(_)) =>
            {
                let old = self.kept(inst, reg, false);
                self.s.m.select(self.cur, g, x, old)
            }
            _ => x,
        };
        self.free_on = free;
        self.vals.insert(new, Val::I32(x));
    }

    pub(in crate::ShaderIr::Emit::Lower) fn kept(&mut self, inst: &Inst, reg: Reg, float: bool) -> V
    {
        let was = std::mem::replace(&mut self.keeping, true);
        let old = match inst.read(reg).map(|o| {
            if float
            {
                self.float_of(o)
            }
            else
            {
                self.i32_of(o)
            }
        })
        {
            Some(Ok(o)) => o,
            _ if float => self.s.m.f32(0),
            _ => self.s.m.i32(0),
        };
        self.keeping = was;
        old
    }

    #[inline(always)]
    pub(in crate::ShaderIr::Emit::Lower) fn sdwa_dst(inst: &Inst) -> Option<(u8, u8)>
    {
        let Fields::Valu(v) = &inst.fields else
        {
            return None;
        };
        let s = v.sdwa?;
        (s.dst_sel < 6).then_some((s.dst_sel, s.dst_unused))
    }

    pub(in crate::ShaderIr::Emit::Lower) fn place_bits(
        &mut self,
        inst: &Inst,
        reg: Reg,
        x: V,
        sel: u8,
        unused: u8,
    ) -> V
    {
        let c = self.cur;
        let (width, at) = if sel < 4
        {
            (8u32, 8 * u32::from(sel))
        }
        else
        {
            (16, 16 * u32::from(sel - 4))
        };
        let left = self.s.m.i32(32 - width);
        let t = self.s.m.bin(c, Bin::Shl, x, left);
        let right = self.s.m.i32(32 - width - at);
        if unused == 1
        {
            return self.s.m.bin(c, Bin::AShr, t, right);
        }
        let field = self.s.m.bin(c, Bin::LShr, t, right);
        if unused != 2
        {
            return field;
        }
        let old = match inst.read(reg).map(|o| self.i32_of(o))
        {
            Some(Ok(o)) => o,
            _ => self.s.m.i32(0),
        };
        let keep = self.s.m.i32(!((((1u64 << width) - 1) as u32) << at));
        let old = self.s.m.bin(c, Bin::And, old, keep);
        self.s.m.bin(c, Bin::Or, old, field)
    }

    pub(in crate::ShaderIr::Emit::Lower) fn write_f(
        &mut self,
        inst: &Inst,
        mut f: V,
        guard: Option<V>,
    ) -> Result<(), Why>
    {
        let Fields::Valu(v) = &inst.fields else
        {
            unreachable!()
        };
        if v.omod != 0
        {
            let factor = [1.0f32, 2.0, 4.0, 0.5][usize::from(v.omod)];
            let c = self.s.m.f32(factor.to_bits());
            f = self.s.m.bin(self.cur, Bin::Mul, f, c);
        }
        if v.clamp
        {
            f = self.unary(7, f);
        }
        let Some(Operand::Vector { reg, .. }) = v.dst else
        {
            return Err("a float result outside a VGPR");
        };
        let reg = Reg::V(reg);
        match (guard, Self::sdwa_dst(inst), inst.write(reg))
        {
            (None, None, Some(new)) =>
            {
                let x = self.as_int(f);
                self.write_placed(inst, reg, x, None);
                self.floats.insert(new, f);
            }
            (Some(g), None, Some(new)) =>
            {
                let free = std::mem::replace(&mut self.free_on, false);
                if free
                {
                    let x = self.as_int(f);
                    self.free.insert(new, x);
                }
                let old = self.kept(inst, reg, true);
                let picked = self.s.m.select(self.cur, g, f, old);
                let x = self.as_int(picked);
                self.free_on = free;
                self.vals.insert(new, Val::I32(x));
                self.floats.insert(new, picked);
            }
            _ =>
            {
                let x = self.as_int(f);
                self.write(inst, reg, x, guard);
            }
        }
        Ok(())
    }

    pub(in crate::ShaderIr::Emit::Lower) fn write_i(
        &mut self,
        inst: &Inst,
        x: V,
        guard: Option<V>,
    ) -> Result<(), Why>
    {
        let Fields::Valu(v) = &inst.fields else
        {
            unreachable!()
        };
        if v.clamp || v.omod != 0
        {
            return Err("integer output modifiers");
        }
        match v.dst
        {
            Some(Operand::Vector { reg, .. }) => self.write(inst, Reg::V(reg), x, guard),
            Some(Operand::Scalar { code, .. }) => self.write(inst, Reg::S(code), x, None),
            _ => return Err("a result without a register"),
        }
        Ok(())
    }

    #[inline]
    pub(in crate::ShaderIr::Emit::Lower) fn begin_guarded(
        &mut self,
        guard: Option<V>,
    ) -> Option<(usize, usize)>
    {
        let g = guard?;
        let (then, join) = (self.s.m.new_block(), self.s.m.new_block());
        self.s.m.terminate(self.cur, Term::CondBr(g, then, join));
        let head = self.cur;
        self.cur = then;
        Some((head, join))
    }

    pub(in crate::ShaderIr::Emit::Lower) fn end_guarded(
        &mut self,
        at: Option<(usize, usize)>,
        values: &[(V, V)],
    ) -> Vec<V>
    {
        let Some((head, join)) = at else
        {
            return if values.is_empty()
            {
                Vec::new()
            }
            else
            {
                values.iter().map(|v| v.0).collect()
            };
        };
        let then = self.cur;
        self.s.m.terminate(then, Term::Br(join));
        self.cur = join;
        if values.is_empty()
        {
            return Vec::new();
        }
        values
            .iter()
            .map(|&(inside, outside)| {
                let ty = self.s.m.type_of(inside);
                let phi = self.s.m.phi(join, ty);
                self.s.m.set_phi(phi, vec![(inside, then), (outside, head)]);
                phi
            })
            .collect()
    }

    #[inline]
    pub(in crate::ShaderIr::Emit::Lower) fn cross_lane(&mut self, quad: bool) -> Result<(), Why>
    {
        if self.s.mesh.is_some()
        {
            return Err("a cross-lane operation in a mesh shader");
        }
        if self.s.threads.is_none() && !(quad && self.s.pixel)
        {
            return Err("a cross-lane operation outside compute");
        }
        debug_assert!(self.s.threads.is_none() || self.console_lanes);
        self.s.flags |= Flags::WAVE_OPS;
        Ok(())
    }
}
