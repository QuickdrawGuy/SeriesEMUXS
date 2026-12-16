use super::*;

pub(in crate::ShaderIr::Emit::Lower) type Why = &'static str;


#[derive(Debug, Clone, Copy)]
pub(in crate::ShaderIr::Emit::Lower) enum Eval {
    Mode(u8),

    Weights {
        p0: bool,
        i: Option<V>,
        j: Option<V>,
    },
}


#[derive(Debug, Clone, Copy)]
pub(in crate::ShaderIr::Emit::Lower) enum Val {
    I32(V),
    Bit(V),
    Missing(Why),
}


pub(crate) struct Lowered {
    #[cfg(test)]
    pub exit_discard_values: Vec<Vec<i64>>,
    pub dxil: Vec<u8>,

    pub cmp_samplers: u64,
    pub root_cbvs: Vec<u8>,
    pub root_srvs: Vec<u8>,
    pub root_uavs: Vec<u8>,

    pub half_views: Vec<(u8, u32)>,

    pub half_accesses: u32,

    pub constant_reads: Vec<(u8, u32, u32, u32)>,

    pub slot_views: Vec<(u8, u32)>,

    pub lds_meetings: [u32; 2],
    pub user_data: Vec<UserData>,
    pub samplers: Vec<[u32; 4]>,

    pub wave_size: Option<u32>,

    pub meets: Vec<usize>,

    #[cfg(test)]
    pub rovs: bool,

    #[cfg(test)]
    pub lds_dwords: u32,

    #[cfg(test)]
    pub legacy_mul_guard_checks: u32,

    #[allow(dead_code)]
    pub ray_queries: super::super::RayQueries,
}


pub(crate) struct Parts<'a> {
    pub native: &'a NativeProgram,
    pub p: &'a Program,
    pub st: &'a Structured,
    pub io: &'a Io,
    pub res: &'a Resources,
    pub inputs: Vec<SigElement>,
    pub outputs: Vec<SigElement>,
    pub prims: Vec<SigElement>,

    pub mesh_stride: u32,
}


pub(in crate::ShaderIr::Emit::Lower) enum Stop {
    Retry(Value, Why),

    Ask(Vec<usize>, Vec<usize>, Vec<usize>),
    Fail(ShaderError),
}


pub(crate) fn lower(parts: &Parts) -> Result<Lowered, ShaderError> {
    let _zone = crate::Profiling::zone!("shader: lower");
    let plan = RayQuery::analyze(parts);
    if !plan.is_active() {
        let mut l = lower_with(parts, RayQuery::Plan::default())?;
        l.ray_queries = plan.counts();
        return Ok(l);
    }
    let counts = plan.counts();

    match lower_with(parts, plan) {
        Ok(mut l) => {
            l.ray_queries = counts;
            Ok(l)
        }
        Err(e) => {
            let mut l = lower_with(parts, RayQuery::Plan::default())?;
            l.ray_queries = super::super::RayQueries {
                found: counts.found,
                why: Some(RayQuery::lowering_refused(&e)),
                ..Default::default()
            };
            Ok(l)
        }
    }
}


pub(in crate::ShaderIr::Emit::Lower) fn max_value(p: &Program) -> usize {
    let mut n = 0usize;
    for &(_, v) in &p.inputs {
        n = n.max(v.0 as usize + 1);
    }
    for blk in &p.blocks {
        for phi in &blk.phis {
            n = n.max(phi.value.0 as usize + 1);
        }
        for inst in &blk.insts {
            for &(_, v) in &inst.writes {
                n = n.max(v.0 as usize + 1);
            }
        }
    }
    n
}


pub(in crate::ShaderIr::Emit::Lower) struct ValMap<T>(pub(in crate::ShaderIr::Emit::Lower) Vec<Option<T>>);


pub(in crate::ShaderIr::Emit::Lower) struct ValEntry<'a, T>(pub(in crate::ShaderIr::Emit::Lower) &'a mut Option<T>);


impl<'a, T> ValEntry<'a, T> {
    #[inline]
    pub(in crate::ShaderIr::Emit::Lower) fn or_insert(self, default: T) -> &'a mut T {
        self.0.get_or_insert(default)
    }
}


impl<T> ValMap<T> {
    pub(in crate::ShaderIr::Emit::Lower) fn with_len(n: usize) -> Self {
        let mut v = Vec::with_capacity(n);
        v.resize_with(n, || None);
        Self(v)
    }

    #[inline]
    pub(in crate::ShaderIr::Emit::Lower) fn get(&self, v: &Value) -> Option<&T> {
        self.0.get(v.0 as usize).and_then(Option::as_ref)
    }

    #[inline]
    pub(in crate::ShaderIr::Emit::Lower) fn contains_key(&self, v: &Value) -> bool {
        self.0.get(v.0 as usize).is_some_and(Option::is_some)
    }

    #[inline]
    pub(in crate::ShaderIr::Emit::Lower) fn insert(&mut self, v: Value, val: T) -> Option<T> {
        let i = v.0 as usize;
        if i >= self.0.len() {
            self.0.resize_with(i + 1, || None);
        }
        self.0[i].replace(val)
    }

    #[inline]
    pub(in crate::ShaderIr::Emit::Lower) fn remove(&mut self, v: &Value) -> Option<T> {
        self.0.get_mut(v.0 as usize).and_then(Option::take)
    }

    #[inline]
    pub(in crate::ShaderIr::Emit::Lower) fn entry(&mut self, v: Value) -> ValEntry<'_, T> {
        let i = v.0 as usize;
        if i >= self.0.len() {
            self.0.resize_with(i + 1, || None);
        }
        ValEntry(&mut self.0[i])
    }
}


impl<T> std::ops::Index<&Value> for ValMap<T> {
    type Output = T;
    #[inline]
    fn index(&self, v: &Value) -> &T {
        self.0[v.0 as usize]
            .as_ref()
            .expect("value missing in ValMap")
    }
}


pub(in crate::ShaderIr::Emit::Lower) fn find_section_outs(
    p: &Program,
    sections: &[HashMap<usize, super::super::Wave::Section>],
    max_val: usize,
) -> FxSet<Value> {
    let mut inside: Vec<Option<(usize, usize, usize)>> = Vec::new();
    let mut any = false;
    for (b, found) in sections.iter().enumerate() {
        for (&start, sec) in found {
            if !any {
                inside.resize(max_val, None);
                any = true;
            }
            for i in start + 1..sec.end {
                for &(_, w) in &p.blocks[b].insts[i].writes {
                    inside[w.0 as usize] = Some((b, start, sec.end));
                }
            }
        }
    }
    let mut section_out = FxSet::default();
    if !any {
        return section_out;
    }
    for (b, block) in p.blocks.iter().enumerate() {
        for phi in &block.phis {
            for &a in &phi.args {
                if inside.get(a.0 as usize).is_some_and(Option::is_some) {
                    section_out.insert(a);
                }
            }
        }
        for (i, inst) in block.insts.iter().enumerate() {
            for &(_, r) in &inst.reads {
                if let Some((sb, start, end)) = inside.get(r.0 as usize).copied().flatten()
                    && !(sb == b && i > start && i < end)
                {
                    section_out.insert(r);
                }
            }
        }
    }
    section_out
}


pub(in crate::ShaderIr::Emit::Lower) fn lower_with(parts: &Parts, plan: RayQuery::Plan) -> Result<Lowered, ShaderError> {
    let max_val = max_value(parts.p);
    let readers = Readers::of(parts.p, parts.res, max_val);
    let left_sites = crate::ShaderIr::IrCore::left(parts.p);
    let wave_sections: Vec<HashMap<usize, super::super::Wave::Section>> = (0..parts.p.blocks.len())
        .map(|b| super::super::Wave::sections(parts.p, b))
        .collect();
    let section_out = find_section_outs(parts.p, &wave_sections, max_val);
    let mut phi_at = FxMap::default();
    let mut def_block = vec![u32::MAX; max_val];
    for (b, block) in parts.p.blocks.iter().enumerate() {
        for (i, phi) in block.phis.iter().enumerate() {
            phi_at.insert(phi.value, (b, i));
            def_block[phi.value.0 as usize] = b as u32;
        }
        for inst in &block.insts {
            for &(_, w) in &inst.writes {
                def_block[w.0 as usize] = b as u32;
            }
        }
    }
    let mut bad = FxMap::default();
    let (mut ask, mut together, mut wavewise) =
        (FxSet::default(), FxSet::default(), FxSet::default());
    loop {
        LIVE_QUADS.set([0; 2]);
        match Lower::new(
            parts,
            max_val,
            &readers,
            &phi_at,
            &def_block,
            &left_sites,
            &wave_sections,
            &section_out,
            &bad,
            &ask,
            &together,
            &wavewise,
            &plan,
        )
        .run()
        {
            Ok(l) => return Ok(l),
            Err(Stop::Retry(v, why)) => {
                if bad.insert(v, why).is_some() {
                    return Err(ShaderError::Unsupported {
                        offset: 0,
                        what: "a phi that does not settle",
                    });
                }
            }
            Err(Stop::Ask(sites, held, own)) => {
                let before = ask.len() + together.len() + wavewise.len();
                ask.extend(sites);
                together.extend(held);
                wavewise.extend(own);
                if ask.len() + together.len() + wavewise.len() == before {
                    return Err(ShaderError::Unsupported {
                        offset: 0,
                        what: "branches left out that do not settle",
                    });
                }
            }
            Err(Stop::Fail(e)) => return Err(e),
        }
    }
}


pub(in crate::ShaderIr::Emit::Lower) fn has_memory_or_export_side_effect(inst: &Inst) -> bool {
    let name = inst.name();
    matches!(inst.fields, Fields::Exp { .. })
        || matches!(inst.fields, Fields::Flat { .. }) && !name.starts_with("global_load_")
        || name.contains("store")
        || name.contains("atomic")
        || matches!(inst.fields, Fields::Ds { .. })
            && !(name.starts_with("ds_read")
                || name.starts_with("ds_swizzle")
                || name.contains("permute")
                || name == "ds_nop")
}


pub(in crate::ShaderIr::Emit::Lower) fn whole_wave_side_effect(inst: &Inst) -> bool {
    has_memory_or_export_side_effect(inst)
        || inst.name() == "s_barrier"
        || matches!(
            inst.fields,
            Fields::Buffer { lds: true, .. } | Fields::Flat { lds: true, .. }
        )
}


pub(in crate::ShaderIr::Emit::Lower) const TWO_PI: f32 = std::f32::consts::TAU;


pub(in crate::ShaderIr::Emit::Lower) const GS_ALLOC_REQ: u16 = 9;


pub(in crate::ShaderIr::Emit::Lower) fn inline_f16(c: u8) -> u32 {
    [
        0x3800, 0xB800, 0x3C00, 0xBC00, 0x4000, 0xC000, 0x4400, 0xC400, 0x3118,
    ][usize::from(c - 240)]
}


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::ShaderIr::Emit::Lower) enum Numeric {
    Unorm,
    Snorm,
    Uscaled,
    Sscaled,
    Uint,
    Sint,
    Float,
}


pub(in crate::ShaderIr::Emit::Lower) fn buffer_format(format: u8) -> Option<(&'static [u32], Numeric)> {
    use Numeric::*;
    const NORM: &[Numeric] = &[Unorm, Snorm, Uscaled, Sscaled, Uint, Sint];
    const ALL: &[Numeric] = &[Unorm, Snorm, Uscaled, Sscaled, Uint, Sint, Float];
    const WIDE: &[Numeric] = &[Uint, Sint, Float];

    const FAMILIES: [(&[u32], &[Numeric]); 14] = [
        (&[8], NORM),
        (&[16], ALL),
        (&[8, 8], NORM),
        (&[32], WIDE),
        (&[16, 16], ALL),
        (&[11, 11, 10], ALL),
        (&[10, 11, 11], ALL),
        (&[2, 10, 10, 10], NORM),
        (&[10, 10, 10, 2], NORM),
        (&[8, 8, 8, 8], NORM),
        (&[32, 32], WIDE),
        (&[16, 16, 16, 16], ALL),
        (&[32, 32, 32], WIDE),
        (&[32, 32, 32, 32], WIDE),
    ];
    let mut n = usize::from(format.checked_sub(1)?);
    for (bits, numerics) in FAMILIES {
        if n < numerics.len() {
            return Some((bits, numerics[n]));
        }
        n -= numerics.len();
    }
    None
}


pub(in crate::ShaderIr::Emit::Lower) fn half_shift(width: u32) -> u32 {
    debug_assert!(matches!(width, 10 | 11 | 16), "{width}-bit float");
    if width == 16 { 0 } else { 15 - width }
}


pub(in crate::ShaderIr::Emit::Lower) struct Readers {
    pub(in crate::ShaderIr::Emit::Lower) phi_off: Vec<u32>,
    pub(in crate::ShaderIr::Emit::Lower) phi_data: Vec<Value>,

    pub(in crate::ShaderIr::Emit::Lower) inst_off: Vec<u32>,
    pub(in crate::ShaderIr::Emit::Lower) inst_data: Vec<(u32, u32)>,

    pub(in crate::ShaderIr::Emit::Lower) taken: FxMap<Site, FxSet<Site>>,
}


impl Readers {
    pub(in crate::ShaderIr::Emit::Lower) fn of(p: &Program, res: &Resources, max_val: usize) -> Self {
        let mut phi_off = vec![0u32; max_val + 1];
        let mut inst_off = vec![0u32; max_val + 1];
        for block in &p.blocks {
            for phi in &block.phis {
                for &a in &phi.args {
                    if (a.0 as usize) < max_val {
                        phi_off[a.0 as usize + 1] += 1;
                    }
                }
            }
            for at in &block.insts {
                for &(_, v) in &at.reads {
                    if (v.0 as usize) < max_val {
                        inst_off[v.0 as usize + 1] += 1;
                    }
                }
            }
        }
        for i in 1..=max_val {
            phi_off[i] += phi_off[i - 1];
            inst_off[i] += inst_off[i - 1];
        }
        let mut phi_data = vec![Value(0); phi_off[max_val] as usize];
        let mut inst_data = vec![(0u32, 0u32); inst_off[max_val] as usize];
        let mut phi_cur = phi_off[..max_val].to_vec();
        let mut inst_cur = inst_off[..max_val].to_vec();
        for (b, block) in p.blocks.iter().enumerate() {
            for phi in &block.phis {
                for &a in &phi.args {
                    let idx = a.0 as usize;
                    if idx < max_val {
                        let pos = phi_cur[idx] as usize;
                        phi_data[pos] = phi.value;
                        phi_cur[idx] += 1;
                    }
                }
            }
            for (i, at) in block.insts.iter().enumerate() {
                for &(_, v) in &at.reads {
                    let idx = v.0 as usize;
                    if idx < max_val {
                        let pos = inst_cur[idx] as usize;
                        inst_data[pos] = (b as u32, i as u32);
                        inst_cur[idx] += 1;
                    }
                }
            }
        }
        let mut taken: FxMap<Site, FxSet<Site>> = FxMap::default();
        for d in &res.descriptors {
            for leaf in d.source.leaves() {
                if let Source::Loaded { load, .. } | Source::Fetched { load, .. } = leaf {
                    taken.entry(*load).or_default().insert(d.site);
                }
            }
        }
        Readers {
            phi_off,
            phi_data,
            inst_off,
            inst_data,
            taken,
        }
    }

    #[inline]
    pub(in crate::ShaderIr::Emit) fn phis_of(&self, v: Value) -> &[Value] {
        let idx = v.0 as usize;
        if idx + 1 < self.phi_off.len() {
            &self.phi_data[self.phi_off[idx] as usize..self.phi_off[idx + 1] as usize]
        } else {
            &[]
        }
    }

    #[inline]
    pub(in crate::ShaderIr::Emit) fn insts_of(&self, v: Value) -> &[(u32, u32)] {
        let idx = v.0 as usize;
        if idx + 1 < self.inst_off.len() {
            &self.inst_data[self.inst_off[idx] as usize..self.inst_off[idx + 1] as usize]
        } else {
            &[]
        }
    }
}

