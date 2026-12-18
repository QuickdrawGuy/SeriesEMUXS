use super::super::*;

impl<'a> Lower<'a>
{
    pub(in crate::ShaderIr::Emit::Lower) fn image(
        &mut self,
        inst: &Inst,
        b: usize,
        i: usize,
    ) -> Result<(), Why>
    {
        let Fields::Image {
            data,
            addr,
            dmask,
            dim,
            unorm,
            a16,
            d16,
            tfe,
            lwe,
            ..
        } = &inst.fields
        else
        {
            unreachable!()
        };
        if *tfe || *lwe
        {
            return Err("an image access with tfe or lwe");
        }
        let name = inst.name();

        let dmask = if *dmask == 0 { &1 } else { dmask };
        let site = (b, i);
        let guard = self.guard(b, i)?;
        let c = self.cur;
        let (kind, coords) = match dim
        {
            0 => (1, 1),
            1 => (2, 2),
            2 => (4, 3),
            3 if name.starts_with("image_sample")
                || name.starts_with("image_gather")
                || name == "image_get_resinfo" =>
            {
                (9, 3)
            }
            4 => (6, 2),
            5 => (7, 3),
            _ => return Err("an image dimension (cube loads or MSAA)"),
        };

        let mut regsBuf = [0u8; 16];
        let mut regsLen = 0usize;
        for a in addr
        {
            if let Operand::Vector { reg, dwords } = *a
            {
                for k in 0..dwords
                {
                    if regsLen < regsBuf.len()
                    {
                        regsBuf[regsLen] = reg + k;
                        regsLen += 1;
                    }
                }
            }
        }
        let regs = &regsBuf[..regsLen];

        let addrU32 = |l: &mut Self, regIdx: usize| -> Result<V, Why> {
            let r = *regs.get(regIdx).ok_or("an image address")?;
            let v = inst.read(Reg::V(r)).ok_or("an image address")?;
            l.i32_of(v)
        };

        let addrPacked = |l: &mut Self, baseReg: usize, k: usize| -> Result<V, Why> {
            let x = addrU32(l, baseReg + if *a16 { k / 2 } else { k })?;
            if !*a16
            {
                return Ok(x);
            }
            let c = l.cur;
            let (sh, mask) = (l.s.m.i32(16 * (k as u32 % 2)), l.s.m.i32(0xFFFF));
            let x = l.s.m.bin(c, Bin::LShr, x, sh);
            Ok(l.s.m.bin(c, Bin::And, x, mask))
        };
        let addrVal = |l: &mut Self, k: usize| -> Result<V, Why> { addrPacked(l, 0, k) };

        let src = self
            .descriptors
            .get(&(site, false))
            .copied()
            .ok_or("an untracked image")?;
        let store = name.starts_with("image_store");
        let uav = store
            || self
                .used_kind(src)
                .is_some_and(|u| u.kind == ResourceType::Uav);
        let props = (kind | if uav { 0x1000 } else { 0 }, 0x409);

        if let Some(op) = name.strip_prefix("image_atomic_")
        {
            let code = match op
            {
                "add" | "sub" => 0,
                "and" => 1,
                "or" => 2,
                "xor" => 3,
                "smin" => 4,
                "smax" => 5,
                "umin" => 6,
                "umax" => 7,
                "swap" => 8,
                "cmpswap" => u32::MAX,
                _ => return Err(name),
            };
            let Fields::Image { cache, .. } = &inst.fields else
            {
                unreachable!()
            };
            if *d16 || *a16
            {
                return Err("a 16-bit image atomic");
            }

            let compare = code == u32::MAX;
            let wide = match (compare, *dmask)
            {
                (false, 1) | (true, 3) => false,
                (false, 3) | (true, 15) => true,
                _ => return Err("an image atomic data mask"),
            };
            let iu = self.s.m.undef(self.s.t.i32);
            let mut cs = [iu; 3];
            for (k, slot) in cs.iter_mut().enumerate().take(coords)
            {
                *slot = addrVal(self, k)?;
            }
            let Operand::Vector { reg, .. } = *data else
            {
                return Err("image atomic data");
            };
            let width = if wide { 2 } else { 1 };
            let vals = self.vgprs(inst, data, if compare { 2 * width } else { width })?;
            let (ty, component) = if wide
            {
                self.s.flags |= Flags::INT64 | Flags::ATOMIC_TYPED64 | Flags::ATOMIC_HEAP64;
                (self.s.m.int(64), 0x107)
            }
            else
            {
                (self.s.t.i32, 0x105)
            };
            let original = if wide { self.join64(vals[0], vals[1]) } else { vals[0] };
            let value = if op == "sub"
            {
                let zero = self.s.m.int_const(ty, 0);
                self.s.m.bin(c, Bin::Sub, zero, original)
            }
            else
            {
                original
            };
            let h = self.handle(site, src, false, (kind | 0x1000, component))?;
            let (args, intrinsic, opcode) = if compare
            {
                let comparand = if wide { self.join64(vals[2], vals[3]) } else { vals[1] };
                let intrinsic = if wide
                {
                    "atomicCompareExchange.i64"
                }
                else
                {
                    "atomicCompareExchange.i32"
                };
                ([h, cs[0], cs[1], cs[2], comparand, value], intrinsic, 79)
            }
            else
            {
                let codeVal = self.s.m.i32(code);
                let intrinsic = if wide { "atomicBinOp.i64" } else { "atomicBinOp.i32" };
                ([h, codeVal, cs[0], cs[1], cs[2], value], intrinsic, 78)
            };
            let at = self.begin_guarded(guard);
            let r = self
                .s
                .op(self.cur, intrinsic, Attr::NoUnwind, ty, opcode, &args);
            if cache.glc
            {
                let old = self.end_guarded(at, &[(r, original)])[0];
                if wide
                {
                    let (lo, hi) = self.split64(old);
                    self.write(inst, Reg::V(reg), lo, None);
                    self.write(inst, Reg::V(reg + 1), hi, None);
                }
                else
                {
                    self.write(inst, Reg::V(reg), old, None);
                }
            }
            else
            {
                self.end_guarded(at, &[]);
            }
            return Ok(());
        }

        if store
        {
            if name != "image_store"
            {
                return Err("an image store to a mip level");
            }
            if *dmask != 0xF
            {
                return Err("an image store of some channels");
            }
            let iu = self.s.m.undef(self.s.t.i32);
            let mut cs = [iu; 3];
            for (k, slot) in cs.iter_mut().enumerate().take(coords)
            {
                *slot = addrVal(self, k)?;
            }
            let Operand::Vector { reg, .. } = *data else
            {
                return Err("image store data");
            };
            let fu = self.s.m.undef(self.s.t.f32);
            let mut vals = [fu; 4];
            for (k, slot) in vals.iter_mut().enumerate()
            {
                let k = k as u8;
                let r = if *d16 { k / 2 } else { k };
                let v = inst.read(Reg::V(reg + r)).ok_or("image store data")?;
                *slot = if *d16
                {
                    let mut x = self.i32_of(v)?;
                    if k % 2 == 1
                    {
                        let k16 = self.s.m.i32(16);
                        x = self.s.m.bin(self.cur, Bin::LShr, x, k16);
                    }
                    let f32t = self.s.t.f32;
                    self.s
                        .op(self.cur, "legacyF16ToF32", Attr::ReadNone, f32t, 131, &[x])
                }
                else
                {
                    self.float_of(v)?
                };
            }
            let h = self.handle(site, src, false, props)?;
            let at = self.begin_guarded(guard);
            let mask = self.s.m.i8(0xF);
            let args = [h, cs[0], cs[1], cs[2], vals[0], vals[1], vals[2], vals[3], mask];
            let void = self.s.t.void;
            self.s
                .op(self.cur, "textureStore.f32", Attr::NoUnwind, void, 67, &args);
            self.end_guarded(at, &[]);
            return Ok(());
        }

        let hasCl = name.ends_with("_cl");
        let (op, sample) = match name
        {
            "image_sample" | "image_sample_o" | "image_sample_cl" => (60, true),
            "image_sample_lz" | "image_sample_l" | "image_sample_lz_o" => (62, true),
            "image_sample_l_o" if matches!(kind, 2 | 7) => (62, true),
            "image_sample_b" | "image_sample_b_cl" => (61, true),
            "image_sample_c_lz" => (65, true),
            "image_sample_d" | "image_sample_d_cl" => (63, true),
            "image_get_lod" if self.s.pixel => (81, true),
            "image_sample_c" | "image_sample_c_cl" if self.s.pixel => (64, true),
            "image_gather4" | "image_gather4_lz" | "image_gather4_lz_o" | "image_gather4_l"
            | "image_gather4_l_o" => (73, true),
            "image_load" | "image_load_mip" => (66, false),
            "image_get_resinfo" => (72, false),
            _ => return Err(name),
        };

        if op == 72
        {
            let h = self.handle(site, src, false, props)?;
            let mip = if uav
            {
                self.s.m.undef(self.s.t.i32)
            }
            else
            {
                addrVal(self, 0)?
            };
            let i32t = self.s.t.i32;
            let dims = self.s.m.named_struct("dx.types.Dimensions", vec![i32t; 4]);
            let d = self
                .s
                .op(c, "getDimensions", Attr::ReadOnly, dims, 72, &[h, mip]);
            let one = self.s.m.i32(1);
            let present = match kind
            {
                1 => [true, false, false, true],
                2 | 5 | 6 => [true, true, false, true],
                _ => [true, true, true, true],
            };
            let Operand::Vector { reg, .. } = *data else
            {
                return Err("an image result");
            };
            for (k, ch) in (0..4u32).filter(|ch| dmask >> ch & 1 != 0).enumerate()
            {
                let x = if ch == 3 && uav || !present[ch as usize]
                {
                    one
                }
                else
                {
                    self.s.m.extract(c, d, ch)
                };
                self.write(inst, Reg::V(reg + k as u8), x, guard);
            }
            return Ok(());
        }

        if uav && op != 66
        {
            return Err("sampling a UAV");
        }

        let intLoad = !sample
            && !*d16
            && kind == 2
            && !uav
            && *dmask == 1
            && crate::ShaderIr::Emit::ByHash::water_ray_load(
                crate::ShaderIr::Emit::ByHash::current_hash(),
                self.table_place(src),
            );
        let loadProps = if intLoad
        {
            (kind | if uav { 0x1000 } else { 0 }, 0x405)
        }
        else
        {
            props
        };
        let h = self.handle(site, src, false, loadProps)?;
        let fu = self.s.m.undef(self.s.t.f32);
        let iu = self.s.m.undef(self.s.t.i32);

        let mut gathered: Option<[V; 4]> = None;
        let mut validRay: Option<V> = None;
        let mut chosen = None;

        let rs = if sample
        {
            let ss = self
                .descriptors
                .get(&(site, true))
                .copied()
                .ok_or("an untracked sampler")?;

            let cmp = matches!(op, 64 | 65);
            if cmp && (*a16 || dmask.count_ones() != 1)
            {
                return Err("a comparison sample of 16-bit coordinates or several channels");
            }
            let sprops = (14 | if cmp { 0x8000 } else { 0 }, 0);
            let shs = match self.chosen_samplers(site, ss, sprops)?
            {
                Some((handles, edge)) =>
                {
                    chosen = Some(edge);
                    handles
                }
                None => vec![self.handle(site, ss, true, sprops)?],
            };
            let sh = shs[0];

            let offsetWord = name.ends_with("_o");
            let first = usize::from(offsetWord)
                + usize::from(name.starts_with("image_sample_b"))
                + usize::from(cmp);

            let spatial = coords - usize::from(kind == 6 || kind == 7);
            let grads = if kind == 9 { 2 } else { spatial };
            let derivRegs = if op == 63
            {
                if *a16 { grads.div_ceil(2) } else { grads }
            }
            else
            {
                0
            };
            let coordBase = first + 2 * derivRegs;

            let toFloat = |l: &mut Self, x: V| {
                if *a16
                {
                    let f = l.s.t.f32;
                    l.s.op(l.cur, "legacyF16ToF32", Attr::ReadNone, f, 131, &[x])
                }
                else
                {
                    l.as_float(x)
                }
            };
            if kind == 9 && (*unorm || op == 81)
            {
                return Err("a cube sample with texel coordinates or a level query");
            }

            let makeCoords = |l: &mut Self, raw: &[V]| -> [V; 4] {
                let mut cs = [fu; 4];
                for (k, slot) in cs.iter_mut().enumerate().take(coords)
                {
                    let mut x = raw[if *a16 { k / 2 } else { k }];
                    if *a16
                    {
                        let c = l.cur;
                        let (sh, mask) = (l.s.m.i32(16 * (k as u32 % 2)), l.s.m.i32(0xFFFF));
                        let t = l.s.m.bin(c, Bin::LShr, x, sh);
                        x = l.s.m.bin(c, Bin::And, t, mask);
                    }
                    *slot = toFloat(l, x);
                }
                if kind == 9
                {
                    let (dir, slice) = l.cube_direction(cs[0], cs[1], cs[2]);
                    cs[..3].copy_from_slice(&dir);
                    cs[3] = slice;
                }
                if *unorm
                {
                    let i32t = l.s.t.i32;
                    let dims = l.s.m.named_struct("dx.types.Dimensions", vec![i32t; 4]);
                    let z = l.s.m.i32(0);
                    let d = l.s.op(c, "getDimensions", Attr::ReadOnly, dims, 72, &[h, z]);
                    for (k, slot) in cs.iter_mut().enumerate().take(spatial)
                    {
                        let n = l.s.m.extract(c, d, k as u32);
                        let n = l.s.m.cast(c, Cast::UiToFp, n, l.s.t.f32);
                        *slot = l.s.m.bin(c, Bin::SDiv, *slot, n);
                    }
                }
                cs
            };

            let coordRegs = if *a16 { coords.div_ceil(2) } else { coords };
            let mut rawBuf = [iu; 4];
            for j in 0..coordRegs
            {
                rawBuf[j] = addrU32(self, coordBase + j)?;
            }
            let raw = &rawBuf[..coordRegs];
            let mut cs = makeCoords(self, raw);

            if op == 81 && shs.len() > 1
            {
                return Err("a level query with a sampler chosen by control flow");
            }
            if op == 81
            {
                let Operand::Vector { reg, .. } = *data else
                {
                    return Err("an image result");
                };
                for slot in cs.iter_mut().skip(spatial)
                {
                    *slot = fu;
                }
                let f32t = self.s.t.f32;
                for (k, ch) in (0..2u32).filter(|ch| dmask >> ch & 1 != 0).enumerate()
                {
                    let clamped = self.s.m.bool(ch == 0);
                    let lod = self.s.op(
                        c,
                        "calculateLOD.f32",
                        Attr::ReadOnly,
                        f32t,
                        81,
                        &[h, sh, cs[0], cs[1], cs[2], clamped],
                    );
                    let x = self.as_int(lod);
                    self.write(inst, Reg::V(reg + k as u8), x, guard);
                }
                return Ok(());
            }

            let offsets = if kind == 9
            {
                0
            }
            else
            {
                (coords - usize::from(kind == 6 || kind == 7)).min(3)
            };
            let zero = self.s.m.i32(0);
            let mut os = [iu; 3];
            for o in os.iter_mut().take(offsets)
            {
                *o = zero;
            }
            if offsetWord && offsets > 0
            {
                let w = addrU32(self, 0)?;
                let folded = self.s.m.int_value(w).and_then(|w| {
                    let w = w as u32;
                    let mut fields = [0i32; 3];
                    for (k, slot) in fields.iter_mut().enumerate().take(offsets)
                    {
                        let x = (w >> (8 * k) & 0x3F) as i32;
                        let v = if x >= 32 { x - 64 } else { x };
                        if !(-8..=7).contains(&v)
                        {
                            return None;
                        }
                        *slot = v;
                    }
                    Some(fields)
                });
                if let Some(fields) = folded
                {
                    for k in 0..offsets
                    {
                        os[k] = self.s.m.i32(fields[k] as u32);
                    }
                }
                else
                {
                    for (k, at) in [(0, 26), (1, 18), (2, 10)].into_iter().take(offsets)
                    {
                        let left = self.s.m.i32(at);
                        let t = self.s.m.bin(c, Bin::Shl, w, left);
                        let k26 = self.s.m.i32(26);
                        os[k] = self.s.m.bin(c, Bin::AShr, t, k26);
                    }
                }
            }

            /*Non-AMD explicit-level 2D sampling: move by half an 8-bit
              subtexel step, rather than moving a corner sample half a texel.
              Gather, compare, cube and integer-addressed loads do not enter
              this path. Only the two spatial coordinates are changed.*/
            #[cfg(test)]
            let amd = crate::ShaderIr::Emit::TEST_SAMPLE_ROUNDING_AMD
                .get()
                .unwrap_or_else(host_is_amd);
            #[cfg(not(test))]
            let amd = host_is_amd();
            let cs = if !amd && op == 62 && matches!(kind, 2 | 7)
            {
                let lod = if matches!(name, "image_sample_l" | "image_sample_l_o")
                {
                    let x = addrPacked(self, coordBase, coords)?;
                    toFloat(self, x)
                }
                else
                {
                    self.s.m.f32(0)
                };
                let (i32t, f32t) = (self.s.t.i32, self.s.t.f32);
                let dims = self.s.m.named_struct("dx.types.Dimensions", vec![i32t; 4]);
                let z = self.s.m.i32(0);
                let one = self.s.m.i32(1);
                let d = self.s.op(c, "getDimensions", Attr::ReadOnly, dims, 72, &[h, z]);
                /*Query the SRV's base mip once. Dimension >> level gives the
                  actual size of each NPOT mip too. Clamp only this size query;
                  the original floating LOD still goes to the sampler.*/
                let levels = self.s.m.extract(c, d, 3);
                let present = self.s.m.cmp(c, Pred::NE, levels, z);
                let levels = self.s.m.select(c, present, levels, one);
                let last = self.s.m.bin(c, Bin::Sub, levels, one);
                let last = self.s.m.cast(c, Cast::UiToFp, last, f32t);
                let zero_f = self.s.m.f32(0);
                let bounded = self.binary(35, lod, zero_f);
                let bounded = self.binary(36, bounded, last);
                let mip = self.s.m.cast(c, Cast::FpToUi, bounded, i32t);
                let step = self.s.m.f32((1.0f32 / 512.0).to_bits());
                let mut moved = cs;
                for (k, x) in moved.iter_mut().enumerate().take(2)
                {
                    let n = self.s.m.extract(c, d, k as u32);
                    let n = self.s.m.bin(c, Bin::LShr, n, mip);
                    let present = self.s.m.cmp(c, Pred::NE, n, z);
                    let n = self.s.m.select(c, present, n, one);
                    let n = self.s.m.cast(c, Cast::UiToFp, n, f32t);
                    let by = self.s.m.bin(c, Bin::SDiv, step, n);
                    *x = self.s.m.bin(c, Bin::Add, *x, by);
                }
                moved
            }
            else
            {
                cs
            };
            let mut args = Vec::with_capacity(16);
            args.extend_from_slice(&[h, sh, cs[0], cs[1], cs[2], cs[3]]);

            let clamp = if hasCl
            {
                let x = addrPacked(self, coordBase, coords)?;
                toFloat(self, x)
            }
            else
            {
                fu
            };

            let readBias = |l: &mut Self| -> Result<V, Why> {
                let bias = addrU32(l, usize::from(offsetWord))?;
                Ok(if *a16
                {
                    let low = l.s.m.i32(0xFFFF);
                    let bias = l.s.m.bin(c, Bin::And, bias, low);
                    toFloat(l, bias)
                }
                else
                {
                    l.as_float(bias)
                })
            };

            let call: Option<(&'static str, u32)> = match op
            {
                60 | 61 if self.s.threads.is_some() && self.s.mesh.is_none() =>
                {
                    self.cross_lane(false)?;
                    let bias = if op == 61 { Some(readBias(self)?) } else { None };
                    let mut lanes = [[iu; 4]; 3];
                    for (j, &x) in raw.iter().enumerate()
                    {
                        let r = *regs.get(coordBase + j).ok_or("an image address")?;
                        let v = inst.read(Reg::V(r)).ok_or("an image address")?;
                        let q = self.quad_lanes(v, x);
                        lanes[0][j] = q[0];
                        lanes[1][j] = q[1];
                        lanes[2][j] = q[2];
                    }
                    let c0 = makeCoords(self, &lanes[0][..coordRegs]);
                    let c1 = makeCoords(self, &lanes[1][..coordRegs]);
                    let c2 = makeCoords(self, &lanes[2][..coordRegs]);
                    let scale = bias.map(|b| self.unary(21, b));
                    let mut g = [fu; 6];
                    for k in 0..if kind == 9 { 3 } else { spatial }
                    {
                        let mut dx = self.s.m.bin(c, Bin::Sub, c1[k], c0[k]);
                        let mut dy = self.s.m.bin(c, Bin::Sub, c2[k], c0[k]);
                        if let Some(s) = scale
                        {
                            dx = self.s.m.bin(c, Bin::Mul, dx, s);
                            dy = self.s.m.bin(c, Bin::Mul, dy, s);
                        }
                        g[k] = dx;
                        g[3 + k] = dy;
                    }
                    args.extend_from_slice(&os);
                    args.extend_from_slice(&g);
                    args.push(clamp);
                    Some(("sampleGrad.f32", 63))
                }
                60 if !self.s.pixel =>
                {
                    args.extend_from_slice(&os);
                    args.push(self.s.m.f32(0));
                    Some(("sampleLevel.f32", 62))
                }
                60 =>
                {
                    args.extend_from_slice(&os);
                    args.push(clamp);
                    Some(("sample.f32", 60))
                }
                61 =>
                {
                    let bias = readBias(self)?;
                    args.extend_from_slice(&os);
                    if self.s.pixel
                    {
                        args.extend_from_slice(&[bias, clamp]);
                        Some(("sampleBias.f32", 61))
                    }
                    else
                    {
                        args.push(bias);
                        Some(("sampleLevel.f32", 62))
                    }
                }
                63 if kind == 9 =>
                {
                    let mut len = [fu; 2];
                    for (axis, slot) in len.iter_mut().enumerate()
                    {
                        let mut sum = self.s.m.f32(0);
                        for k in 0..2
                        {
                            let x = addrPacked(self, first + axis * derivRegs, k)?;
                            let x = toFloat(self, x);
                            let sq = self.s.m.bin(c, Bin::Mul, x, x);
                            sum = self.s.m.bin(c, Bin::Add, sum, sq);
                        }
                        *slot = self.unary(24, sum);
                    }
                    let longer = self.binary(35, len[0], len[1]);
                    let i32t = self.s.t.i32;
                    let dims = self.s.m.named_struct("dx.types.Dimensions", vec![i32t; 4]);
                    let z = self.s.m.i32(0);
                    let d = self
                        .s
                        .op(c, "getDimensions", Attr::ReadOnly, dims, 72, &[h, z]);
                    let width = self.s.m.extract(c, d, 0);
                    let width = self.s.m.cast(c, Cast::UiToFp, width, self.s.t.f32);
                    let texels = self.s.m.bin(c, Bin::Mul, longer, width);
                    let lod = self.unary(23, texels);
                    args.extend_from_slice(&os);
                    args.push(lod);
                    Some(("sampleLevel.f32", 62))
                }
                63 =>
                {
                    let mut g = [fu; 6];
                    for k in 0..spatial
                    {
                        let x = addrPacked(self, first, k)?;
                        g[k] = toFloat(self, x);
                        let y = addrPacked(self, first + derivRegs, k)?;
                        g[3 + k] = toFloat(self, y);
                    }
                    args.extend_from_slice(&os);
                    args.extend_from_slice(&g);
                    args.push(clamp);
                    Some(("sampleGrad.f32", 63))
                }
                64 | 65 =>
                {
                    let reference = addrU32(self, first - 1)?;
                    let reference = self.as_float(reference);
                    args.extend_from_slice(&os);
                    args.push(reference);
                    let opName = if op == 64
                    {
                        args.push(clamp);
                        "sampleCmp.f32"
                    }
                    else
                    {
                        "sampleCmpLevelZero.f32"
                    };
                    Some((opName, op))
                }
                62 =>
                {
                    let lod = if matches!(name, "image_sample_l" | "image_sample_l_o")
                    {
                        let x = addrPacked(self, coordBase, coords)?;
                        toFloat(self, x)
                    }
                    else
                    {
                        self.s.m.f32(0)
                    };
                    args.extend_from_slice(&os);
                    args.push(lod);
                    Some(("sampleLevel.f32", 62))
                }
                _ =>
                {
                    if name == "image_gather4"
                    {
                        return Err("a gather with implicit level");
                    }
                    if dmask.count_ones() != 1
                    {
                        return Err("a gather of several channels");
                    }
                    if matches!(name, "image_gather4_l" | "image_gather4_l_o")
                        && matches!(coords, 2 | 3)
                        && spatial == 2
                    {
                        let lod = addrPacked(self, coordBase, coords)?;
                        let lod = toFloat(self, lod);
                        let (i32t, f32t) = (self.s.t.i32, self.s.t.f32);
                        let zero = self.s.m.f32(0);
                        let lod = self.binary(35, lod, zero);
                        let lod = self.unary(26, lod);
                        let mip = self.s.m.cast(c, Cast::FpToUi, lod, i32t);
                        let dims = self.s.m.named_struct("dx.types.Dimensions", vec![i32t; 4]);
                        let d = self
                            .s
                            .op(c, "getDimensions", Attr::ReadOnly, dims, 72, &[h, mip]);
                        let half = self.s.m.f32(0.5f32.to_bits());
                        let one = self.s.m.f32(1.0f32.to_bits());
                        let (mut lo, mut hi) = ([iu; 2], [iu; 2]);
                        for k in 0..2
                        {
                            let n = self.s.m.extract(c, d, k as u32);
                            let n = self.s.m.cast(c, Cast::UiToFp, n, f32t);
                            let last = self.s.m.bin(c, Bin::Sub, n, one);
                            let t = self.s.m.bin(c, Bin::Mul, cs[k], n);
                            let t = self.s.m.bin(c, Bin::Sub, t, half);
                            let first = self.unary(27, t);

                            let by = self.s.m.cast(c, Cast::SiToFp, os[k], f32t);
                            let first = self.s.m.bin(c, Bin::Add, first, by);
                            let next = self.s.m.bin(c, Bin::Add, first, one);
                            for (slot, x) in [(&mut lo[k], first), (&mut hi[k], next)]
                            {
                                let x = self.binary(35, x, zero);
                                let x = self.binary(36, x, last);
                                *slot = self.s.m.cast(c, Cast::FpToSi, x, i32t);
                            }
                        }
                        let slice = if coords == 3
                        {
                            let n = self.s.m.extract(c, d, 2);
                            let n = self.s.m.cast(c, Cast::UiToFp, n, f32t);
                            let last = self.s.m.bin(c, Bin::Sub, n, one);
                            let z = self.unary(26, cs[2]);
                            let z = self.binary(35, z, zero);
                            let z = self.binary(36, z, last);
                            self.s.m.cast(c, Cast::FpToSi, z, i32t)
                        }
                        else
                        {
                            iu
                        };
                        let ch = dmask.trailing_zeros();
                        let mut g = [fu; 4];
                        let texels = [
                            (lo[0], hi[1]),
                            (hi[0], hi[1]),
                            (hi[0], lo[1]),
                            (lo[0], lo[1]),
                        ];
                        for (slot, (x, y)) in g.iter_mut().zip(texels)
                        {
                            let r = self.s.op(
                                c,
                                "textureLoad.f32",
                                Attr::ReadOnly,
                                self.s.t.res_ret,
                                66,
                                &[h, mip, x, y, slice, iu, iu, iu],
                            );
                            *slot = self.s.m.extract(c, r, ch);
                        }
                        gathered = Some(g);
                        None
                    }
                    else
                    {
                        args.extend_from_slice(&os[..2]);
                        args.push(self.s.m.i32(dmask.trailing_zeros()));
                        Some(("textureGather.f32", 73))
                    }
                }
            };

            match call
            {
                Some((opName, opcode)) =>
                {
                    let mut rs = Vec::with_capacity(shs.len());
                    for &sh in &shs
                    {
                        args[1] = sh;
                        rs.push(self.s.op(
                            c,
                            opName,
                            Attr::ReadOnly,
                            self.s.t.res_ret,
                            opcode,
                            &args,
                        ));
                    }
                    rs
                }
                None => Vec::new(),
            }
        }
        else
        {
            let mut cs = [iu; 3];
            for (k, slot) in cs.iter_mut().enumerate().take(coords)
            {
                *slot = addrVal(self, k)?;
            }
            let mip = if name == "image_load_mip"
            {
                addrVal(self, coords)?
            }
            else if uav
            {
                self.s.flags |= Flags::TYPED_UAV_LOADS;
                iu
            }
            else
            {
                self.s.m.i32(0)
            };
            let argsArr = [h, mip, cs[0], cs[1], cs[2], iu, iu, iu];
            if intLoad
            {
                let i32t = self.s.t.i32;
                let ret = self.s.m.named_struct("dx.types.ResRet.i32", vec![i32t; 5]);
                vec![self
                    .s
                    .op(c, "textureLoad.i32", Attr::ReadOnly, ret, 66, &argsArr)]
            }
            else
            {
                if kind == 2
                    && !uav
                    && !*d16
                    && crate::ShaderIr::Emit::ByHash::water_fallback_load(
                        crate::ShaderIr::Emit::ByHash::current_hash(),
                        inst.machine.offset,
                    )
                {
                    validRay = self.water_ray_valid(src, argsArr);
                }
                vec![self.s.op(
                    c,
                    "textureLoad.f32",
                    Attr::ReadOnly,
                    self.s.t.res_ret,
                    66,
                    &argsArr,
                )]
            }
        };

        let Operand::Vector { reg, .. } = *data else
        {
            return Err("an image result");
        };

        let mut chBuf = [0u32; 4];
        let chLen = if op == 73
        {
            chBuf = [0, 1, 2, 3];
            4
        }
        else if matches!(op, 64 | 65)
        {
            chBuf[0] = 0;
            1
        }
        else
        {
            let mut n = 0;
            for ch in 0..4u32
            {
                if (dmask >> ch) & 1 != 0
                {
                    chBuf[n] = ch;
                    n += 1;
                }
            }
            n
        };

        let mut xsBuf = [iu; 4];
        for (idx, &ch) in chBuf[..chLen].iter().enumerate()
        {
            let x = match gathered
            {
                Some(g) => g[ch as usize],
                None =>
                {
                    let (&last, rest) =
                        rs.split_last().ok_or("an image access without a result")?;
                    let mut x = self.s.m.extract(c, last, ch);
                    if let Some(edge) = chosen
                    {
                        for (k, &r) in rest.iter().enumerate().rev()
                        {
                            let y = self.s.m.extract(c, r, ch);
                            let k = self.s.m.i32(k as u32);
                            let is = self.s.m.cmp(c, Pred::EQ, edge, k);
                            x = self.s.m.select(c, is, y, x);
                        }
                    }
                    x
                }
            };
            let x = if let Some(valid) = validRay
            {
                let black = self.s.m.f32(0);
                self.s.m.select(c, valid, x, black)
            }
            else
            {
                x
            };
            xsBuf[idx] = if *d16
            {
                self.f16_bits(x, false)
            }
            else if intLoad
            {
                x
            }
            else
            {
                self.as_int(x)
            };
        }

        if *d16
        {
            let k16 = self.s.m.i32(16);
            for (k, pair) in xsBuf[..chLen].chunks(2).enumerate()
            {
                let packed = match *pair
                {
                    [lo, hi] =>
                    {
                        let hi = self.s.m.bin(c, Bin::Shl, hi, k16);
                        self.s.m.bin(c, Bin::Or, lo, hi)
                    }
                    [only] => only,
                    _ => unreachable!(),
                };
                self.write(inst, Reg::V(reg + k as u8), packed, guard);
            }
        }
        else
        {
            for (k, &x) in xsBuf[..chLen].iter().enumerate()
            {
                self.write(inst, Reg::V(reg + k as u8), x, guard);
            }
        }
        Ok(())
    }

    fn water_ray_valid(&mut self, radiance: &Source, mut args: [V; 8]) -> Option<V>
    {
        let Source::Loaded { load, .. } = radiance else
        {
            return None;
        };
        let param = self.scalar.get(load)?.param;
        let (slot, dword) = crate::ShaderIr::Emit::ByHash::water_ray_view(
            self.table_place(radiance),
            self.x.native.layout.get(param)?.user_data,
            &self.x.native.used,
        )?;
        let Val::I32(base) = self.user(param, 0) else
        {
            return None;
        };
        self.slot_entries.insert((slot, dword / 8));
        let offset = self.s.m.i32(dword * 4);
        let address = self.s.m.bin(self.cur, Bin::Add, base, offset);
        let index = self.heap_slot(RootType::Table, address, false);
        args[0] = self.s.heap_handle(self.cur, index, false, false, (2, 0x405));
        let ret = self.s.m.named_struct("dx.types.ResRet.i32", vec![self.s.t.i32; 5]);
        let result = self
            .s
            .op(self.cur, "textureLoad.i32", Attr::ReadOnly, ret, 66, &args);
        let id = self.s.m.extract(self.cur, result, 0);
        let mask = self.s.m.i32(crate::ShaderIr::Emit::ByHash::WATER_REJECT_BIT);
        let masked = self.s.m.bin(self.cur, Bin::And, id, mask);
        let zero = self.s.m.i32(0);
        Some(self.s.m.cmp(self.cur, Pred::EQ, masked, zero))
    }
}
