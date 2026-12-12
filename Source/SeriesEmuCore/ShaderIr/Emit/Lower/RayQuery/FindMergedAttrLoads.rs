use super::*;

pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn find_merged_attr_loads(
    parts: &Parts<'_>,
    ir: &IrIndex<'_>,
    surviving: &[SurvivingMeta],
    plan: &mut Plan,
    why: bool,
) {
    let p = parts.p;
    let st = parts.st;

    let mut inst_owner: HashMap<Value, usize> = HashMap::new();
    let mut inst_ambig: HashSet<Value> = HashSet::new();
    let mut tri_owner: HashMap<Value, usize> = HashMap::new();
    let mut tri_ambig: HashSet<Value> = HashSet::new();
    let mut tlas_shr8_owner: HashMap<Value, Vec<usize>> = HashMap::new();
    let mut tlas_lo_owner: HashMap<Value, Vec<usize>> = HashMap::new();

    for (qidx, meta) in surviving.iter().enumerate() {
        for &v in &meta.committed_inst_vals {
            if let Some(&prev) = inst_owner.get(&v)
                && prev != qidx
            {
                inst_ambig.insert(v);
            } else {
                inst_owner.insert(v, qidx);
            }
        }
        for &v in &meta.committed_tri_vals {
            if let Some(&prev) = tri_owner.get(&v)
                && prev != qidx
            {
                tri_ambig.insert(v);
            } else {
                tri_owner.insert(v, qidx);
            }
        }
        for &v in &meta.tlas_shr8_lo_vals {
            let e = tlas_shr8_owner.entry(v).or_default();
            if !e.contains(&qidx) {
                e.push(qidx);
            }
        }
        for &v in &meta.tlas_lo_vals {
            let e = tlas_lo_owner.entry(v).or_default();
            if !e.contains(&qidx) {
                e.push(qidx);
            }
        }
    }
    for v in inst_ambig {
        inst_owner.remove(&v);
    }
    for v in tri_ambig {
        tri_owner.remove(&v);
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Resolved {
        Query(usize),
        Zero,
        Unknown,
    }

    let resolve_unique_query = |start: Value,
                                owner: &HashMap<Value, usize>,
                                merge_block: usize,
                                max_rpo: usize|
     -> Resolved {
        let mut seen = HashSet::new();
        let mut work = vec![start];
        let mut found: Option<usize> = None;
        let mut saw_zero = false;
        while let Some(v) = work.pop() {
            if !seen.insert(v) {
                continue;
            }
            if seen.len() > 24 {
                return Resolved::Unknown;
            }
            if let Some(&qidx) = owner.get(&v) {
                if ir.rpo[plan.query_list[qidx].header] >= max_rpo {
                    return Resolved::Unknown;
                }
                match found {
                    None => found = Some(qidx),
                    Some(prev) if prev == qidx => {}
                    Some(_) => return Resolved::Unknown,
                }
                continue;
            }
            if let Some(&site) = ir.def_inst.get(&v) {
                let inst = ir.inst(site);
                let is_guarded = st.guards[site.0][site.1].is_some();
                if is_guarded
                    && let Some(old_v) = inst.writes.iter().find_map(|&(wr, wv)| {
                        if wv == v && matches!(wr, Reg::V(_)) {
                            inst.read(wr)
                        } else {
                            None
                        }
                    })
                {
                    work.push(old_v);
                }
                match (inst.name(), &inst.fields) {
                    ("v_mov_b32", Fields::Valu(val)) if val.src.len() == 1 => {
                        if const_u32(&val.src[0]) == Some(0) {
                            saw_zero = true;
                        } else if let Some(s) = read_op(inst, &val.src[0]) {
                            work.push(s);
                        } else {
                            return Resolved::Unknown;
                        }
                    }
                    ("s_mov_b32", Fields::Sop { src, .. }) if src.len() == 1 => {
                        if const_u32(&src[0]) == Some(0) {
                            saw_zero = true;
                        } else if let Some(s) = read_op(inst, &src[0]) {
                            work.push(s);
                        } else {
                            return Resolved::Unknown;
                        }
                    }
                    ("v_cndmask_b32", Fields::Valu(val)) if val.src.len() >= 2 => {
                        let mut handled = false;
                        if const_u32(&val.src[0]) == Some(0)
                            && let Some(s) = read_op(inst, &val.src[1])
                        {
                            saw_zero = true;
                            work.push(s);
                            handled = true;
                        } else if const_u32(&val.src[1]) == Some(0)
                            && let Some(s) = read_op(inst, &val.src[0])
                        {
                            saw_zero = true;
                            work.push(s);
                            handled = true;
                        }
                        if !handled {
                            return Resolved::Unknown;
                        }
                    }
                    _ => return Resolved::Unknown,
                }
            } else if let Some(&(pb, pi)) = ir.def_phi.get(&v) {
                if pb == merge_block || ir.rpo[pb] >= max_rpo {
                    return Resolved::Unknown;
                }
                for (&pr, &arg) in p.blocks[pb].preds.iter().zip(&p.blocks[pb].phis[pi].args) {
                    if ir.rpo[pr] != usize::MAX {
                        work.push(arg);
                    }
                }
            } else {
                return Resolved::Unknown;
            }
        }
        match (found, saw_zero) {
            (Some(q), _) => Resolved::Query(q),
            (None, true) => Resolved::Zero,
            (None, false) => Resolved::Unknown,
        }
    };

    let val_tlas_queries = |start: Value,
                            owner: &HashMap<Value, Vec<usize>>,
                            merge_block: usize,
                            max_rpo: usize|
     -> HashSet<usize> {
        let mut out = HashSet::new();
        let mut seen = HashSet::new();
        let mut work = vec![start];
        while let Some(v) = work.pop() {
            if !seen.insert(v) || seen.len() > 24 {
                continue;
            }
            if let Some(qs) = owner.get(&v) {
                for &q in qs {
                    if ir.rpo[plan.query_list[q].header] < max_rpo {
                        out.insert(q);
                    }
                }
                continue;
            }
            if let Some(&site) = ir.def_inst.get(&v) {
                let inst = ir.inst(site);
                if st.guards[site.0][site.1].is_some()
                    && let Some(old_v) = inst.writes.iter().find_map(|&(wr, wv)| {
                        if wv == v && matches!(wr, Reg::V(_)) {
                            inst.read(wr)
                        } else {
                            None
                        }
                    })
                {
                    work.push(old_v);
                }
                match (inst.name(), &inst.fields) {
                    ("v_mov_b32" | "v_readfirstlane_b32" | "v_readlane_b32", Fields::Valu(val))
                        if !val.src.is_empty() =>
                    {
                        if let Some(s) = read_op(inst, &val.src[0]) {
                            work.push(s);
                        }
                    }
                    ("s_mov_b32", Fields::Sop { src, .. }) if src.len() == 1 => {
                        if let Some(s) = read_op(inst, &src[0]) {
                            work.push(s);
                        }
                    }
                    _ => {}
                }
            } else if let Some(&(pb, pi)) = ir.def_phi.get(&v)
                && pb != merge_block
                && ir.rpo[pb] < max_rpo
            {
                for (&pr, &arg) in p.blocks[pb].preds.iter().zip(&p.blocks[pb].phis[pi].args) {
                    if ir.rpo[pr] != usize::MAX {
                        work.push(arg);
                    }
                }
            }
        }
        out
    };

    for b in 0..p.blocks.len() {
        let max_rpo = ir.rpo[b];
        if max_rpo == usize::MAX
            || plan.skipped_blocks.contains(&b)
            || plan.by_header.contains_key(&b)
            || p.blocks[b].preds.len() < 2
        {
            continue;
        }
        let blk = &p.blocks[b];

        let mut inst_groups: BTreeMap<Vec<Option<usize>>, Vec<Value>> = BTreeMap::new();
        for phi in &blk.phis {
            if !matches!(phi.reg, Reg::V(_)) {
                continue;
            }
            let mut pred_q = Vec::with_capacity(blk.preds.len());
            let mut distinct = BTreeSet::new();
            let mut ok = true;
            for (&pr, &arg) in blk.preds.iter().zip(&phi.args) {
                if ir.rpo[pr] == usize::MAX {
                    pred_q.push(None);
                    continue;
                }
                match resolve_unique_query(arg, &inst_owner, b, max_rpo) {
                    Resolved::Query(q) => {
                        distinct.insert(q);
                        pred_q.push(Some(q));
                    }
                    Resolved::Zero => pred_q.push(None),
                    Resolved::Unknown => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok && distinct.len() >= 2 {
                inst_groups.entry(pred_q).or_default().push(phi.value);
            }
        }
        if inst_groups.is_empty() {
            continue;
        }

        for (pred_query, inst_vals) in inst_groups {
            let queries: Vec<usize> = pred_query
                .iter()
                .flatten()
                .copied()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            let query_set: HashSet<usize> = queries.iter().copied().collect();

            let mut tri_roots: HashSet<Value> = HashSet::new();
            for phi in &blk.phis {
                if !matches!(phi.reg, Reg::V(_)) {
                    continue;
                }
                let mut distinct = BTreeSet::new();
                let mut ok = true;
                for ((&pr, &arg), &expected) in blk.preds.iter().zip(&phi.args).zip(&pred_query) {
                    if ir.rpo[pr] == usize::MAX {
                        continue;
                    }
                    match (resolve_unique_query(arg, &tri_owner, b, max_rpo), expected) {
                        (Resolved::Query(q), Some(eq)) if q == eq => {
                            distinct.insert(q);
                        }
                        (Resolved::Zero, _) => {}
                        _ => {
                            ok = false;
                            break;
                        }
                    }
                }
                if ok && distinct.len() >= 2 {
                    tri_roots.insert(phi.value);
                }
            }

            let mut tlas_shr8_phis: Vec<Value> = Vec::new();
            let mut tlas_lo_phis: Vec<Value> = Vec::new();
            for phi in &blk.phis {
                if !matches!(phi.reg, Reg::V(_)) {
                    continue;
                }
                let mut shr_matched = HashSet::new();
                let mut lo_matched = HashSet::new();
                for ((&pr, &arg), &expected) in blk.preds.iter().zip(&phi.args).zip(&pred_query) {
                    if ir.rpo[pr] == usize::MAX {
                        continue;
                    }
                    let Some(eq) = expected else { continue };
                    if val_tlas_queries(arg, &tlas_shr8_owner, b, max_rpo).contains(&eq) {
                        shr_matched.insert(eq);
                    }
                    if val_tlas_queries(arg, &tlas_lo_owner, b, max_rpo).contains(&eq) {
                        lo_matched.insert(eq);
                    }
                }
                if shr_matched.len() >= 2 && shr_matched.is_subset(&query_set) {
                    tlas_shr8_phis.push(phi.value);
                }
                if lo_matched.len() >= 2 && lo_matched.is_subset(&query_set) {
                    tlas_lo_phis.push(phi.value);
                }
            }

            let mut merged_tlas_lo_vals: HashSet<Value> = tlas_lo_phis.into_iter().collect();
            let mut shr_seen: HashSet<Value> = tlas_shr8_phis.iter().copied().collect();
            let mut shr_work: Vec<Value> = tlas_shr8_phis;
            while let Some(v) = shr_work.pop() {
                if let Some(uses) = ir.inst_uses.get(&v) {
                    for &u in uses {
                        if !ir.dominates(b, u.0)
                            || plan.skipped_blocks.contains(&u.0)
                            || plan.by_header.contains_key(&u.0)
                        {
                            continue;
                        }
                        let ui = ir.inst(u);
                        match (ui.name(), &ui.fields) {
                            ("v_mov_b32" | "s_mov_b32", _)
                                if ui
                                    .reads
                                    .iter()
                                    .any(|&(r, rv)| rv == v && is_explicit_read(ui, r)) =>
                            {
                                if let Some(w) = primary_write(ui)
                                    && shr_seen.insert(w)
                                {
                                    shr_work.push(w);
                                }
                            }
                            ("v_lshlrev_b64", Fields::Valu(val))
                                if val.src.len() >= 2
                                    && const_u32(&val.src[0]) == Some(8)
                                    && read_op_word(ui, &val.src[1], 0) == Some(v) =>
                            {
                                if let Some(Operand::Vector { reg, .. }) = val.dst
                                    && let Some(w) = ui.write(Reg::V(reg))
                                {
                                    merged_tlas_lo_vals.insert(w);
                                }
                            }
                            (
                                "s_lshl_b64",
                                Fields::Sop {
                                    src,
                                    dst: Some(Operand::Scalar { code, .. }),
                                    ..
                                },
                            ) if src.len() >= 2
                                && const_u32(&src[1]) == Some(8)
                                && read_op_word(ui, &src[0], 0) == Some(v) =>
                            {
                                if let Some(w) = ui.write(Reg::S(*code)) {
                                    merged_tlas_lo_vals.insert(w);
                                }
                            }
                            _ => {}
                        }
                    }
                }
                if let Some(puses) = ir.phi_uses.get(&v) {
                    for &(pb, pi) in puses {
                        if ir.dominates(b, pb)
                            && !plan.skipped_blocks.contains(&pb)
                            && !plan.by_header.contains_key(&pb)
                        {
                            let pv = p.blocks[pb].phis[pi].value;
                            if shr_seen.insert(pv) {
                                shr_work.push(pv);
                            }
                        }
                    }
                }
            }

            let mut lo_work: Vec<Value> = merged_tlas_lo_vals.iter().copied().collect();
            while let Some(v) = lo_work.pop() {
                if let Some(uses) = ir.inst_uses.get(&v) {
                    for &u in uses {
                        if !ir.dominates(b, u.0) {
                            continue;
                        }
                        let ui = ir.inst(u);
                        if matches!(ui.name(), "v_mov_b32" | "s_mov_b32")
                            && ui
                                .reads
                                .iter()
                                .any(|&(r, rv)| rv == v && is_explicit_read(ui, r))
                            && let Some(w) = primary_write(ui)
                            && merged_tlas_lo_vals.insert(w)
                        {
                            lo_work.push(w);
                        }
                    }
                }
            }
            if merged_tlas_lo_vals.is_empty() {
                continue;
            }

            let post_sites: Vec<Site> = (0..p.blocks.len())
                .filter(|&sb| {
                    ir.dominates(b, sb)
                        && !plan.skipped_blocks.contains(&sb)
                        && !plan.by_header.contains_key(&sb)
                })
                .flat_map(|sb| (0..p.blocks[sb].insts.len()).map(move |si| (sb, si)))
                .filter(|s| !plan.dead_sites.contains_key(s) && !plan.attr_loads.contains_key(s))
                .collect();

            let inst_roots: HashSet<Value> = inst_vals.into_iter().collect();
            let merged_tlas = TlasInfo {
                kind: TlasKind::Table((0, 0)),
                load_site: (b, 0),
                tlas_lo_vals: merged_tlas_lo_vals,
                tlas_shr8_lo_vals: HashSet::new(),
            };
            let mut merged_attrs = Vec::new();
            let mut merged_dead = Vec::new();
            match find_attr_loads(
                ir,
                st,
                &post_sites,
                &merged_tlas,
                &inst_roots,
                &tri_roots,
                false,
                &mut merged_attrs,
                &mut merged_dead,
            ) {
                Ok(()) if !merged_attrs.is_empty() || !merged_dead.is_empty() => {
                    let midx = plan.merged_queries.len();
                    if why {
                        eprintln!(
                            "HWRT-MERGE M{midx}: block=B{b} queries={queries:?} attrs={} dead={}",
                            merged_attrs.len(),
                            merged_dead.len(),
                        );
                    }
                    plan.merged_queries.push(MergedQuery {
                        merge_block: b,
                        queries,
                        pred_query,
                    });
                    plan.merged_by_block.entry(b).or_default().push(midx);
                    for ds in merged_dead {
                        plan.dead_sites.insert(ds, 0);
                    }
                    for (site, mut al) in merged_attrs {
                        al.source = AttrSource::Merged(midx);
                        plan.attr_loads.insert(site, al);
                    }
                }
                Ok(()) => {}
                Err(reason) => {
                    if why {
                        eprintln!("HWRT-MERGE-SKIP at B{b} queries={queries:?}: {reason}");
                    }
                }
            }
        }
    }
}


pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn make_load_cond(st: &crate::ShaderIr::Structure::Structured, site: Site) -> Vec<(Bool, bool)> {
    let mut cond = Vec::with_capacity(2);
    let reach = st.reach[site.0];
    if reach != Bool::TRUE {
        cond.push((reach, true));
    }
    if let Some(g) = st.guards[site.0][site.1]
        && g != Bool::TRUE
        && g != reach
    {
        cond.push((g, true));
    }
    cond
}


pub(in crate::ShaderIr::Emit::Lower::RayQuery) fn guarded_vgpr_split(
    ir: &IrIndex<'_>,
    st: &crate::ShaderIr::Structure::Structured,
    v: Value,
    load_cond: &[(Bool, bool)],
    meets: &mut crate::ShaderIr::Structure::Meets,
) -> (Option<Value>, bool) {
    let Some(&def_site) = ir.def_inst.get(&v) else {
        return (None, true);
    };
    let Some(def_g) = st.guards[def_site.0][def_site.1] else {
        return (None, true);
    };
    let inst = ir.inst(def_site);
    let old = inst.writes.iter().find_map(|&(wreg, wval)| {
        if wval == v && matches!(wreg, Reg::V(_)) {
            inst.read(wreg)
        } else {
            None
        }
    });
    let Some(old_v) = old else {
        return (None, true);
    };
    let mut c_false = load_cond.to_vec();
    c_false.push((def_g, false));
    if !st.bools.meet_seen(&c_false, meets) {
        return (None, true);
    }
    let mut c_true = load_cond.to_vec();
    c_true.push((def_g, true));
    let new_can_reach = st.bools.meet_seen(&c_true, meets);
    (Some(old_v), new_can_reach)
}

