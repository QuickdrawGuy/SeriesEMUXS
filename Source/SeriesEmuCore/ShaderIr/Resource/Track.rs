use super::*;

pub type Site = (usize, usize);


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Address {
    pub param: usize,

    pub offset: u32,
    pub dynamic: Option<Value>,
}


pub const CODE: usize = usize::MAX;


pub const MEMORY: usize = usize::MAX - 1;


pub(in crate::ShaderIr::Resource) const RAW: [&str; 5] = [
    "an address not from a root parameter",
    "an address from a root parameter that is no address",
    "an address in an SGPR that is no root parameter",
    "an address loaded from memory",
    "an address from a phi",
];


pub(in crate::ShaderIr::Resource) fn parse_movrel_waterfalls(
    primary: Option<&std::ffi::OsStr>,
    fallback: Option<&std::ffi::OsStr>,
) -> bool {
    let Some(raw) = primary.or(fallback).and_then(|s| s.to_str()) else {
        return true;
    };
    !matches!(
        raw.trim().to_ascii_lowercase().as_str(),
        "0" | "off" | "false"
    )
}


pub(in crate::ShaderIr::Resource) fn movrel_waterfalls() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_MOVREL_WATERFALL.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        parse_movrel_waterfalls(
            None::<std::ffi::OsString>.as_deref(),
            None::<std::ffi::OsString>.as_deref(),
        )
    })
}


#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Loaded {
        load: Site,
        first: u8,
    },

    Built {
        address: Address,
        bits: u32,
        words: [u32; 2],
    },

    Constant(Vec<u32>),

    Phi {
        block: usize,
        args: Vec<Source>,
    },

    Select {
        scc: Value,
        args: Vec<Source>,
    },

    Fetched {
        load: Site,
        first: u8,
    },

    Lanes {
        mask: Value,
        args: Vec<Source>,
    },

    LanePhi {
        block: usize,
        args: Vec<Option<Source>>,
    },
}


impl Source {
    pub fn leaves(&self) -> Vec<&Source> {
        match self {
            Source::Phi { args, .. } | Source::Select { args, .. } | Source::Lanes { args, .. } => {
                args.iter().flat_map(Source::leaves).collect()
            }
            Source::LanePhi { args, .. } => {
                args.iter().flatten().flat_map(Source::leaves).collect()
            }
            s => vec![s],
        }
    }
}


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Resource,
    Sampler,
}


#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Descriptor {
    pub site: Site,
    pub role: Role,
    pub source: Source,
}


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RootIndexedView {
    pub table_slot: u8,
    pub constant_slot: u8,
    pub constant_dword: u32,
    pub byte_offset: u32,
    pub shift: u8,
}


#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Resources {
    pub scalar: Vec<(Site, Address)>,
    pub descriptors: Vec<Descriptor>,

    pub root_indexed_views: Vec<RootIndexedView>,

    pub params: Vec<(Value, usize, u32)>,

    pub lane_copied: Vec<Site>,
    pub waterfall: Waterfall,

    pub bvh: Vec<(Site, BvhNodes)>,
}


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BvhNodes {
    Resource,

    Memory { word1: u32, word3: u32 },
}


#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Waterfall {
    pub compares: Vec<Site>,

    pub reads: Vec<Value>,

    pub loads: Vec<Site>,
}


pub fn track(
    p: &Program,
    layout: &[RootParam],
    stage: HwStage,
    lanes: Option<&Structured>,
) -> Result<Resources, ShaderError> {
    let _zone = crate::Profiling::zone!("shader: resource tracking");
    let t = Tracer::new(p, layout, stage, lanes)?;
    let mut out = Resources {
        params: p
            .inputs
            .iter()
            .filter_map(|&(reg, v)| {
                let (param, dword) = t.param_of(reg)?;
                Some((v, param, dword))
            })
            .collect(),
        ..Resources::default()
    };

    let mut first_lane_at = std::collections::BTreeMap::<usize, (Vec<usize>, Vec<Value>)>::new();

    let mut offset_at =
        std::collections::BTreeMap::<usize, (Vec<usize>, Vec<Value>, Vec<Site>)>::new();
    for (b, block) in p.blocks.iter().enumerate() {
        t.at.set(Some(b));
        for (i, inst) in block.insts.iter().enumerate() {
            let site = (b, i);
            let fail = |what| ShaderError::Unsupported {
                offset: inst.machine.offset,
                what,
            };
            let mut first_lane = Vec::new();
            let mut offset = Vec::new();
            let mut descriptor = |op: &Operand, role| -> Result<(), ShaderError> {
                let (source, kept) = t.descriptor(inst, op, site).map_err(fail)?;

                if !kept {
                    first_lane.extend(t.first_lane_words(inst, op).unwrap_or_default());
                }
                if let Source::Loaded { load, .. } = source
                    && out.scalar.binary_search_by_key(&load, |s| s.0).is_ok()
                    && let Some(v) = t.first_lane_offset(load)
                {
                    offset.push((v, load));
                }
                out.descriptors.push(Descriptor { site, role, source });
                Ok(())
            };
            match &inst.fields {
                Fields::Image { rsrc, .. } if inst.name().starts_with("image_bvh") => {
                    let word = |k: u8| match *rsrc {
                        Operand::Scalar { code, dwords } if k < dwords => {
                            inst.read(Reg::S(code + k)).map(|v| t.origin(v))
                        }
                        _ => None,
                    };
                    match (word(1), word(3)) {
                        (Some(Term::Const(word1)), Some(Term::Const(word3)))
                            if word3 >> 28 == crate::ShaderIr::Bvh::DESCRIPTOR_TYPE =>
                        {
                            out.bvh.push((site, BvhNodes::Memory { word1, word3 }));
                        }
                        _ => {
                            descriptor(rsrc, Role::Resource)?;
                            out.bvh.push((site, BvhNodes::Resource));
                        }
                    }
                }
                Fields::Image { rsrc, sampler, .. } => {
                    descriptor(rsrc, Role::Resource)?;
                    if let Some(s) = sampler {
                        descriptor(s, Role::Sampler)?;
                    }
                }

                Fields::Buffer { rsrc, .. } if !inst.name().ends_with("_inv") => {
                    descriptor(rsrc, Role::Resource)?
                }
                Fields::Buffer { .. } => {}
                Fields::Smem { base, .. } if inst.name().starts_with("s_buffer_") => {
                    descriptor(base, Role::Resource)?;
                }
                Fields::Smem {
                    base,
                    offset,
                    soffset,
                    ..
                } if inst.name().contains("_load_") || inst.name().contains("_store_") => {
                    let address = t
                        .smem_address(inst, base, *offset, soffset)
                        .or_else(|why| t.by_address(why))
                        .map_err(fail)?;
                    out.scalar.push((site, address));
                }
                Fields::Flat {
                    addr,
                    saddr,
                    offset,
                    ..
                } if inst.name().starts_with("global_") => {
                    let address = t
                        .flat_address(inst, addr.as_ref(), saddr.as_ref(), *offset)
                        .or_else(|why| t.by_address(why))
                        .map_err(fail)?;
                    out.scalar.push((site, address));
                }
                _ => {}
            }
            if !first_lane.is_empty() {
                let (accesses, reads) = first_lane_at.entry(b).or_default();
                accesses.push(i);
                reads.extend(first_lane);
            }
            if !offset.is_empty() {
                let (accesses, reads, loads) = offset_at.entry(b).or_default();
                accesses.push(i);
                for (v, load) in offset {
                    reads.push(v);
                    loads.push(load);
                }
            }
        }
    }

    t.at.set(None);

    if t.lanes.is_none() {
        return Ok(out);
    }
    for (block, (accesses, mut reads)) in first_lane_at {
        reads.sort_unstable();
        reads.dedup();
        let proof =
            t.waterfall(block, &accesses, &reads)
                .map_err(|what| ShaderError::Unsupported {
                    offset: t.inst((block, accesses[0])).machine.offset,
                    what,
                })?;
        out.waterfall.compares.extend(proof.compares);
        out.waterfall.reads.extend(proof.reads);
    }

    for (block, (accesses, mut reads, loads)) in offset_at {
        reads.sort_unstable();
        reads.dedup();
        if let Ok(proof) = t.waterfall(block, &accesses, &reads) {
            out.waterfall.compares.extend(proof.compares);
            out.waterfall.reads.extend(proof.reads);
            out.waterfall.loads.extend(loads);
        }
    }

    if movrel_waterfalls() {
        let mut movrel_at = std::collections::BTreeMap::<usize, (Vec<usize>, Vec<Value>)>::new();
        for (b, block) in p.blocks.iter().enumerate() {
            for (i, inst) in block.insts.iter().enumerate() {
                if !inst.name().starts_with("v_movrel") {
                    continue;
                }
                let Some(m0) = inst.read(Reg::S(crate::ShaderIr::IrCore::M0)) else {
                    continue;
                };
                let Term::Value(x) = t.origin(m0) else {
                    continue;
                };
                if t.first_lane_source(x).is_none()
                    || t.defs[x.0 as usize].is_none_or(|at| at.0 != b)
                {
                    continue;
                }
                let (accesses, reads) = movrel_at.entry(b).or_default();
                accesses.push(i);
                if !reads.contains(&x) {
                    reads.push(x);
                }
            }
        }
        for (block, (accesses, mut reads)) in movrel_at {
            reads.sort_unstable();
            if let Ok(proof) = t.waterfall(block, &accesses, &reads) {
                for cmp in proof.compares {
                    if !out.waterfall.compares.contains(&cmp) {
                        out.waterfall.compares.push(cmp);
                    }
                }
                for r in proof.reads {
                    if !out.waterfall.reads.contains(&r) {
                        out.waterfall.reads.push(r);
                    }
                }
            }
        }
    }
    out.lane_copied = t.lane_copied.take();
    out.lane_copied.sort_unstable();
    out.lane_copied.dedup();
    out.root_indexed_views = out
        .descriptors
        .iter()
        .filter_map(|d| t.root_indexed_view(d, &out.scalar))
        .collect();
    Ok(out)
}


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::ShaderIr::Resource) enum Term {
    Const(u32),
    Value(Value),
}


pub(in crate::ShaderIr::Resource) struct Sum {
    pub(in crate::ShaderIr::Resource) base: Option<Value>,
    pub(in crate::ShaderIr::Resource) offset: u32,
    pub(in crate::ShaderIr::Resource) dynamic: Option<Value>,
}


pub(in crate::ShaderIr::Resource) struct Tracer<'a> {
    pub(in crate::ShaderIr::Resource) p: &'a Program,
    pub(in crate::ShaderIr::Resource) layout: &'a [RootParam],
    pub(in crate::ShaderIr::Resource) stage: HwStage,

    pub(in crate::ShaderIr::Resource) defs: Vec<Option<Site>>,

    pub(in crate::ShaderIr::Resource) phis: Vec<Option<(usize, usize)>>,

    pub(in crate::ShaderIr::Resource) inputs: Vec<Option<Reg>>,
    pub(in crate::ShaderIr::Resource) origin: Vec<Term>,

    pub(in crate::ShaderIr::Resource) lane_copied: std::cell::RefCell<Vec<Site>>,
    pub(in crate::ShaderIr::Resource) lanes: Option<&'a Structured>,

    pub(in crate::ShaderIr::Resource) read_first_lane: std::cell::Cell<bool>,

    pub(in crate::ShaderIr::Resource) meets: std::cell::RefCell<Meets>,

    pub(in crate::ShaderIr::Resource) rpo: Vec<usize>,

    pub(in crate::ShaderIr::Resource) at: std::cell::Cell<Option<usize>>,

    pub(in crate::ShaderIr::Resource) exec: std::cell::Cell<Option<Bool>>,
}


pub(in crate::ShaderIr::Resource) type Known = Vec<(Bool, bool)>;


pub(in crate::ShaderIr::Resource) const MAX_ROUNDS: usize = 64;

pub(in crate::ShaderIr::Resource) const MAX_JOINS: usize = 8;


pub(in crate::ShaderIr::Resource) const MAX_COPIES: usize = 64;

