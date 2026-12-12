use super::*;

pub(in crate::ShaderIr::Emit::Lower::RayQuery) const SLOT_TLAS_BASE: u8 = SLOT_RTAS;

pub(in crate::ShaderIr::Emit::Lower::RayQuery) const SLOT_TLAS_MAX: u8 = SLOT_RTAS + RTAS_VIEWS - 1;


pub(in crate::ShaderIr::Emit::Lower) mod RayFlag {
    pub const NONE: u32 = 0x00;
    pub const FORCE_OPAQUE: u32 = 0x01;
    pub const FORCE_NON_OPAQUE: u32 = 0x02;
    pub const ACCEPT_FIRST_HIT_AND_END_SEARCH: u32 = 0x04;
    pub const CULL_BACK_FACING_TRIANGLES: u32 = 0x10;
    pub const CULL_FRONT_FACING_TRIANGLES: u32 = 0x20;
    pub const CULL_OPAQUE: u32 = 0x40;
    pub const CULL_NON_OPAQUE: u32 = 0x80;
}


pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn why_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        crate::ShaderIr::Emit::env_var_os(None)
            .is_some_and(|v| v != "0")
    })
}


pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn why_verbose() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        crate::ShaderIr::Emit::env_var_os(None)
            .is_some_and(|v| v == "2")
    })
}


#[derive(Debug, Clone, Copy)]
pub(in crate::ShaderIr::Emit::Lower) enum TMin {
    Zero,
    Value(Value),
}


#[derive(Debug, Clone, Copy)]
pub(in crate::ShaderIr::Emit::Lower) enum InstanceMask {
    Const(u8),

    Value(Value),

    ValueShr24(Value),
}


#[derive(Debug, Clone, Copy)]
pub(in crate::ShaderIr::Emit::Lower) enum TlasSource {
    RootTable {
        tlas_slot: u8,
        table_slot: u8,
        table_dword: u32,
    },

    Heap {
        const_off: u32,
        dynamic: Option<Value>,
    },
}


#[derive(Debug, Clone, Copy)]
pub(in crate::ShaderIr::Emit::Lower) enum PreboundLane {
    Const(bool),
    CandFrontFace,
}


#[derive(Debug, Clone, Copy)]
pub(in crate::ShaderIr::Emit::Lower) enum LiveOutKind {
    CommittedRayT,
    CommittedHitSentinel,
    CommittedBaryU,
    CommittedBaryV,
    CommittedFrontFace,
    IterOverflowZero,

    DeadZero,

    Accumulator(usize),
}


#[derive(Debug, Clone)]
pub(in crate::ShaderIr::Emit::Lower) struct Accumulator {
    pub header_phi: Value,

    pub in_loop_vals: Vec<Value>,

    pub next_val: Value,

    pub out_vals: Vec<Value>,

    pub min_t: bool,
}


#[derive(Debug, Clone)]
pub(in crate::ShaderIr::Emit::Lower) struct Callback {
    pub kind: CallbackKind,

    pub cand_t: Value,

    pub cand_inv_d: Option<Value>,

    pub cand_u: Option<Value>,
    pub cand_v: Option<Value>,

    pub cand_ff: Option<Value>,

    pub cand_tris: Vec<Value>,
    pub cand_insts: Vec<Value>,
    pub cand_flags: Vec<Value>,

    pub committed_t_old: Value,

    pub committed_tri_old: Option<Value>,
    pub committed_inst_old: Option<Value>,
    pub committed_u_old: Option<Value>,
    pub committed_v_old: Option<Value>,
    pub committed_ff_old: Option<Value>,

    pub commit_decision: CommitDecision,

    pub abort_on_commit: bool,

    pub prebound_lanes: Vec<(Value, PreboundLane)>,

    pub prebound_mask_phis: Vec<Value>,

    pub dead_old_dsts: Vec<Value>,

    pub forwarded_in_loop_vals: Vec<(Value, Value)>,
}


#[derive(Debug, Clone)]
pub(in crate::ShaderIr::Emit::Lower) enum CallbackKind {
    Blocks {
        blocks: Vec<usize>,
        merge_block: usize,
    },

    Inline {
        block: usize,
        start: usize,
        end: usize,
    },
}


#[derive(Debug, Clone, Copy)]
pub(in crate::ShaderIr::Emit::Lower) enum CommitDecision {
    Always,

    Never,

    Mask { mask_val: Value, invert: bool },
}


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::ShaderIr::Emit::Lower) enum AttrSource {
    Single(usize),

    Merged(usize),
}


#[derive(Debug, Clone, Copy)]
pub(in crate::ShaderIr::Emit::Lower) struct AttrLoad {
    pub source: AttrSource,

    pub candidate: bool,
    pub kind: AttrKind,
}


#[derive(Debug, Clone)]
pub(in crate::ShaderIr::Emit::Lower) struct MergedQuery {
    pub merge_block: usize,

    pub queries: Vec<usize>,

    pub pred_query: Vec<Option<usize>>,
}


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::ShaderIr::Emit::Lower) enum AttrKind {
    InstanceId,
    InstanceContribution,
    InstanceIndex,
    GeometryIndexShl8,
    PrimitiveIndex,
    ObjToWorldRow(u8),

    ConstU32(u32),

    SynthTriVertex(u8),
}


#[derive(Debug, Clone)]
pub(in crate::ShaderIr::Emit::Lower) struct Query {
    pub header: usize,

    pub latch: usize,

    pub exit: usize,

    pub loop_blocks: HashSet<usize>,

    pub entry_preds: Vec<usize>,

    pub tlas: TlasSource,

    pub origin_vals: [Value; 3],
    pub dir_vals: [Value; 3],
    pub tmax_val: Value,

    pub active_mask: Option<Value>,

    pub tmin: TMin,

    pub instance_mask: InstanceMask,

    pub const_ray_flags: u32,

    pub dyn_ray_flags: Option<Value>,

    pub callback: Option<Callback>,

    pub accumulators: Vec<Accumulator>,

    pub live_outs: Vec<(Value, LiveOutKind, Option<Value>)>,
}


#[derive(Default, Clone)]
pub(in crate::ShaderIr::Emit::Lower) struct Plan {
    pub query_list: Vec<Query>,

    pub by_header: HashMap<usize, usize>,

    pub skipped_blocks: HashSet<usize>,

    pub callback_blocks: HashSet<usize>,

    pub dead_sites: HashMap<Site, u32>,

    pub attr_loads: HashMap<Site, AttrLoad>,

    pub merged_queries: Vec<MergedQuery>,

    pub merged_by_block: HashMap<usize, Vec<usize>>,

    pub tlas_bindings: Vec<(u8, u8, u32)>,

    pub found: [u16; 2],
    pub lifted: [u16; 2],

    pub first_skip: Option<String>,
}


pub(in crate::ShaderIr::Emit::Lower) fn lowering_refused(e: &crate::ShaderIr::ShaderError) -> String {
    let mut s = format!("lowering: {e}");
    s.truncate(96);
    s
}


impl Plan {
    pub(in crate::ShaderIr::Emit::Lower) fn is_active(&self) -> bool {
        !self.query_list.is_empty()
    }

    pub(in crate::ShaderIr::Emit::Lower) fn counts(&self) -> super::super::super::RayQueries {
        super::super::super::RayQueries {
            tlas_srvs: self.tlas_bindings.clone(),
            found: self.found,
            lifted: self.lifted,
            why: self.first_skip.clone(),
        }
    }

    pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn skipped(&mut self, tag: &str, reason: &str) {
        if self.first_skip.is_none() {
            let mut s = format!("{tag}: {reason}");
            s.truncate(96);
            self.first_skip = Some(s);
        }
    }

    pub(in crate::ShaderIr::Emit::Lower) fn is_eliminated(&self, b: usize, i: usize) -> bool {
        if self.dead_sites.contains_key(&(b, i)) || self.attr_loads.contains_key(&(b, i)) {
            return true;
        }
        if self.by_header.contains_key(&b) {
            return true;
        }
        self.skipped_blocks.contains(&b) && !self.callback_blocks.contains(&b)
    }
}


pub(in crate::ShaderIr::Emit::Lower::RayQuery) struct DenseValMap<T>(pub(in crate::ShaderIr::Emit::Lower::RayQuery) Vec<Option<T>>);


impl<T> DenseValMap<T> {
    #[inline]
    pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn get(&self, v: &Value) -> Option<&T> {
        self.0.get(v.0 as usize).and_then(Option::as_ref)
    }
}


pub(in crate::ShaderIr::Emit::Lower::RayQuery) struct CsrUses {
    pub(in crate::ShaderIr::Emit::Lower::RayQuery) off: Vec<u32>,
    pub(in crate::ShaderIr::Emit::Lower::RayQuery) data: Vec<(usize, usize)>,
}


impl CsrUses {
    #[inline]
    pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn get(&self, v: &Value) -> Option<&[(usize, usize)]> {
        let idx = v.0 as usize;
        if idx + 1 >= self.off.len() {
            return None;
        }
        let s = self.off[idx] as usize;
        let e = self.off[idx + 1] as usize;
        (s < e).then(|| &self.data[s..e])
    }

    #[inline]
    pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn contains_key(&self, v: &Value) -> bool {
        let idx = v.0 as usize;
        idx + 1 < self.off.len() && self.off[idx] < self.off[idx + 1]
    }
}


pub(in crate::ShaderIr::Emit::Lower::RayQuery) struct IrIndex<'a> {
    pub(in crate::ShaderIr::Emit::Lower::RayQuery) p: &'a Program,

    pub(in crate::ShaderIr::Emit::Lower::RayQuery) def_inst: DenseValMap<Site>,

    pub(in crate::ShaderIr::Emit::Lower::RayQuery) def_phi: crate::ShaderIr::Fx::FxMap<Value, (usize, usize)>,

    pub(in crate::ShaderIr::Emit::Lower::RayQuery) def_block: DenseValMap<usize>,

    pub(in crate::ShaderIr::Emit::Lower::RayQuery) inst_uses: CsrUses,

    pub(in crate::ShaderIr::Emit::Lower::RayQuery) phi_uses: CsrUses,
    pub(in crate::ShaderIr::Emit::Lower::RayQuery) rpo: Vec<usize>,
    pub(in crate::ShaderIr::Emit::Lower::RayQuery) idom: Vec<usize>,
    pub(in crate::ShaderIr::Emit::Lower::RayQuery) natural_loops: std::cell::RefCell<Vec<Option<Option<HashSet<usize>>>>>,
}

