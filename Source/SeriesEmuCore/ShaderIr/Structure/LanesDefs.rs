use super::*;

pub fn structure_wide(program: &Program, wide: &HashSet<usize>) -> Result<Structured, ShaderError> {
    let _zone = crate::Profiling::zone!("shader: structurise");
    let mut l = Lanes::new(program)?;
    l.wide = wide.iter().copied().collect();
    loop {
        let execs = l.masks_in_order();
        let cond = l.paths()?;
        let (wrong, new_derived) = l.check_joins(&cond);
        if l.b.overflow {
            return Err(TOO_LARGE);
        }
        if wrong.is_empty() && new_derived.is_empty() {
            return l.finish(&execs, &cond);
        }
        l.unresolved.extend(wrong);
        l.derived_phis.extend(new_derived);
        l.reset();
    }
}

pub(in crate::ShaderIr::Structure) type Key = (Value, Value);

pub(in crate::ShaderIr::Structure) struct Lanes<'a> {
    pub(in crate::ShaderIr::Structure) p: &'a Program,
    pub(in crate::ShaderIr::Structure) order: Vec<usize>,

    pub(in crate::ShaderIr::Structure) index: Vec<usize>,

    pub(in crate::ShaderIr::Structure) incoming: Vec<Vec<(usize, bool)>>,

    pub(in crate::ShaderIr::Structure) defs: Vec<(u32, u32)>,

    pub(in crate::ShaderIr::Structure) phis: Map<Value, (usize, usize)>,

    pub(in crate::ShaderIr::Structure) unresolved: Set<Value>,

    pub(in crate::ShaderIr::Structure) derived_phis: Set<Value>,
    pub(in crate::ShaderIr::Structure) b: Bools,

    pub(in crate::ShaderIr::Structure) masks: Map<Key, Bool>,

    pub(in crate::ShaderIr::Structure) other: Map<Key, Bool>,

    pub(in crate::ShaderIr::Structure) seen: Vec<Key>,

    pub(in crate::ShaderIr::Structure) scc_lane: Map<Value, Bool>,

    pub(in crate::ShaderIr::Structure) joins: Vec<Join>,

    pub(in crate::ShaderIr::Structure) phi_joins: Vec<PhiJoin>,
    pub(in crate::ShaderIr::Structure) phi_join_ids: Set<Value>,

    pub(in crate::ShaderIr::Structure) first: Vec<Bool>,

    pub(in crate::ShaderIr::Structure) when: Vec<Option<Bool>>,

    pub(in crate::ShaderIr::Structure) active: Set<Value>,

    pub(in crate::ShaderIr::Structure) wide: Set<usize>,

    pub(in crate::ShaderIr::Structure) scc_every: Set<Value>,

    pub(in crate::ShaderIr::Structure) wave_any: Vec<Option<bool>>,

    pub(in crate::ShaderIr::Structure) left: Vec<Option<Bool>>,

    pub(in crate::ShaderIr::Structure) quad_sources: Set<Value>,

    pub(in crate::ShaderIr::Structure) scc_quad: Map<Value, Bool>,
}

pub(in crate::ShaderIr::Structure) struct Join {
    pub(in crate::ShaderIr::Structure) block: usize,

    pub(in crate::ShaderIr::Structure) id: Value,
    pub(in crate::ShaderIr::Structure) value: bool,
    pub(in crate::ShaderIr::Structure) derived: bool,
    pub(in crate::ShaderIr::Structure) args: Vec<Key>,
}

pub(in crate::ShaderIr::Structure) struct PhiJoin {
    pub(in crate::ShaderIr::Structure) block: usize,
    pub(in crate::ShaderIr::Structure) id: Value,
    pub(in crate::ShaderIr::Structure) derived: bool,
    pub(in crate::ShaderIr::Structure) args: Vec<Key>,
}

pub(in crate::ShaderIr::Structure) struct SopMasks {
    pub(in crate::ShaderIr::Structure) dst: Option<(Key, Bool)>,
    pub(in crate::ShaderIr::Structure) exec: Option<(Key, Bool)>,

    pub(in crate::ShaderIr::Structure) derived: bool,

    pub(in crate::ShaderIr::Structure) scc: Option<Bool>,
}

pub(in crate::ShaderIr::Structure) const MAX_ROUNDS: usize = 256;
