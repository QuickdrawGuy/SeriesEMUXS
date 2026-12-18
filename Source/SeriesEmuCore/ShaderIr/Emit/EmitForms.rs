use super::*;

pub(in crate::ShaderIr::Emit) fn emit_forms(
    c: &Container,
    native: &NativeProgram,
    p: &IrCore::Program,
    st: &Structure::Structured,
    io: &Io::Io,
    res: &Resource::Resources,
) -> Result<(HostShader, Option<u32>), ShaderError> {
    Lower::take_needs();
    Lower::take_live_quads();

    let _rules = ByHash::enter(ByHash::rules(c));
    let _hash = ByHash::enter_hash(ByHash::hash(c));

    let _lowering = ByHash::enter_lowering(ByHash::lowering(c));

    let rule = ByHash::rule(c);
    let cs_wave32 = native.stage == HwStage::Cs && native.wave64 && Lower::host_uses_wave32();

    /*Honor per-hash local-wave override before general forms.*/
    if cs_wave32
        && rule == Some(ByHash::Rule::LocalWaves)
        && Lower::wave_local(p, st).is_ok()
        && let Ok((shader, wave, _)) = Lower::with_local_waves(|| emit_program(c, native, p, st, io, res))
        && wave != Some(64)
    {
        return Ok((shader, wave));
    }

    /*Honor per-hash lane-pair override before general forms.*/
    if cs_wave32
        && ByHash::want_lane_pairs(c)
        && matches!(
            native.io,
            crate::ShaderIr::Native::StageIo::Cs(cs)
                if (cs.lds_bytes() == 0 || cs.threads.iter().product::<u32>() == 64)
                    && cs.threads.iter().product::<u32>().is_multiple_of(64)
        )
        && let Ok((shader, wave, _)) =
            lane_pairs(c, native, p, st.wide.is_empty().then_some(st), Some(io))
        && wave != Some(64)
    {
        return Ok((shader, wave));
    }

    let original = emit_program(c, native, p, st, io, res);

    let stuck = match &original {
        Ok((_, wave, _)) => *wave == Some(64),
        Err(ShaderError::Unsupported { what, .. }) => Lower::needs_every_lane(what),
        Err(_) => false,
    };

    let exact_only = matches!(&original, Err(ShaderError::Unsupported { what, .. }) if *what == Lower::MASK_ELSEWHERE);
    if stuck && native.stage == HwStage::Cs && native.wave64 && host_uses_wave32() {
        let done = |r: &Result<(HostShader, Option<u32>, Vec<usize>), ShaderError>| matches!(r, Ok((_, wave, _)) if *wave != Some(64));

        let single_wave = matches!(
            native.io,
            crate::ShaderIr::Native::StageIo::Cs(cs) if cs.threads.iter().product::<u32>() == 64
        );
        if single_wave && matches!(rule, Some(ByHash::Rule::WaveWide | ByHash::Rule::WaveWideMade)) {
            let pre = st.wide.is_empty().then_some((st, io, res));
            let widened = if rule == Some(ByHash::Rule::WaveWideMade) {
                Lower::with_made(|| widen_with(c, native, p, pre, false, false))
            } else {
                widen_with(c, native, p, pre, false, false)
            };
            if done(&widened) {
                return widened.map(|(shader, wave, _)| (shader, wave));
            }
        }
        if single_wave && rule == Some(ByHash::Rule::ConsoleBranches) {
            let pre = st.wide.is_empty().then_some((st, io, res));
            let made = Lower::with_console_branches(|| {
                Lower::with_made(|| widen_with(c, native, p, pre, true, true))
            });
            if done(&made) {
                return made.map(|(shader, wave, _)| (shader, wave));
            }
            let widened =
                Lower::with_console_branches(|| widen_with(c, native, p, pre, true, true));
            if done(&widened) {
                return widened.map(|(shader, wave, _)| (shader, wave));
            }
        }

        let idiom = |p: &IrCore::Program, st: &Structure::Structured| Lower::wave_local(p, st).is_ok();

        type Form = (
            IrCore::Program,
            Structure::Structured,
            Io::Io,
            Resource::Resources,
        );
        let form = |p: Option<IrCore::Program>| -> Option<Form> {
            p.and_then(|p| {
                let st = Structure::structure(&p).ok()?;
                let io = Io::raise(&p, native).ok()?;
                let res = Resource::track(&p, &native.layout, native.stage, Some(&st)).ok()?;
                Some((p, st, io, res))
            })
        };
        let form0: std::cell::OnceCell<Option<Form>> = std::cell::OnceCell::new();
        let form1: std::cell::OnceCell<Option<Form>> = std::cell::OnceCell::new();
        let deep_cell: std::cell::OnceCell<Option<Form>> = std::cell::OnceCell::new();
        let get_form = |idx: usize| -> Option<&Form> {
            match idx {
                0 => form0
                    .get_or_init(|| form(IrCore::without_early_outs(p)))
                    .as_ref(),
                _ => form1
                    .get_or_init(|| form(IrCore::without_skips(p, false)))
                    .as_ref(),
            }
        };
        let get_deep = || -> Option<&Form> {
            deep_cell
                .get_or_init(|| form(IrCore::without_skips(p, true)))
                .as_ref()
        };
        let multi_wave = matches!(
            native.io,
            crate::ShaderIr::Native::StageIo::Cs(cs) if cs.threads.iter().product::<u32>() > 64
        );
        if multi_wave
            && let Some((p_sunk, st_sunk, io_sunk, res_sunk)) = form(IrCore::sink_wave_skips(p))
        {
            let again = emit_program(c, native, &p_sunk, &st_sunk, &io_sunk, &res_sunk);
            if done(&again) {
                return again.map(|(shader, wave, _)| (shader, wave));
            }
        }
        for idx in 0..2 {
            if let Some((p, st, io, res)) = get_form(idx) {
                let again = emit_program(c, native, p, st, io, res);
                if done(&again) {
                    return again.map(|(shader, wave, _)| (shader, wave));
                }
            }
        }

        for exact in [true, false] {
            if !exact {
                if let Some((p, st, io, res)) = get_deep() {
                    let again = emit_program(c, native, p, st, io, res);
                    if done(&again) {
                        return again.map(|(shader, wave, _)| (shader, wave));
                    }
                }

                if matches!(
                    native.io,
                    crate::ShaderIr::Native::StageIo::Cs(cs)
                        if cs.lds_bytes() == 0 && cs.threads.iter().product::<u32>().is_multiple_of(64)
                ) {
                    let paired =
                        lane_pairs(c, native, p, st.wide.is_empty().then_some(st), Some(io));
                    if done(&paired) {
                        return paired.map(|(shader, wave, _)| (shader, wave));
                    }
                }

                if matches!(
                    native.io,
                    crate::ShaderIr::Native::StageIo::Cs(cs) if cs.threads.iter().product::<u32>() == 64
                ) {
                    let pre = st.wide.is_empty().then_some((st, io, res));
                    let made = Lower::with_console_branches(|| {
                        Lower::with_made(|| widen_with(c, native, p, pre, true, true))
                    });
                    if done(&made) {
                        return made.map(|(shader, wave, _)| (shader, wave));
                    }
                    let widened =
                        Lower::with_console_branches(|| widen_with(c, native, p, pre, true, true));
                    if done(&widened) {
                        return widened.map(|(shader, wave, _)| (shader, wave));
                    }
                }
            }
            if exact_only {
                continue;
            }

            if idiom(p, st) == exact {
                let local = Lower::with_local_waves(|| emit_program(c, native, p, st, io, res));
                if done(&local) {
                    return local.map(|(shader, wave, _)| (shader, wave));
                }
            }
            for idx in 0..2 {
                if let Some((p, st, io, res)) = get_form(idx)
                    && idiom(p, st) == exact
                {
                    let local = Lower::with_local_waves(|| emit_program(c, native, p, st, io, res));
                    if done(&local) {
                        return local.map(|(shader, wave, _)| (shader, wave));
                    }
                }
            }
        }
        if !exact_only {
            for idx in 0..2 {
                if let Some((p, st, io, res)) = get_form(idx) {
                    let local =
                        Lower::with_local_waves_any(|| emit_program(c, native, p, st, io, res));
                    if done(&local) {
                        return local.map(|(shader, wave, _)| (shader, wave));
                    }
                }
            }
            let local = Lower::with_local_waves_any(|| emit_program(c, native, p, st, io, res));
            if done(&local) {
                return local.map(|(shader, wave, _)| (shader, wave));
            }
        }

        let deep = get_deep();
        let bases = [
            deep.map(|f| (&f.0, Some((&f.1, &f.2, &f.3)))),
            get_form(1).map(|f| (&f.0, Some((&f.1, &f.2, &f.3)))),
            get_form(0).map(|f| (&f.0, Some((&f.1, &f.2, &f.3)))),
            Some((p, st.wide.is_empty().then_some((st, io, res)))),
        ];
        for (base, pre) in bases.into_iter().flatten() {
            let again = widen_with(c, native, base, pre, false, false);
            if done(&again) {
                return again.map(|(shader, wave, _)| (shader, wave));
            }
        }
    }

    let original = match original {
        Err(ShaderError::Unsupported { what, .. })
            if native.stage == HwStage::Cs && what == Lower::LANE_MASK =>
        {
            let pre = st.wide.is_empty().then_some((st, io, res));
            let again = widen_with(c, native, p, pre, false, false);
            match again {
                Ok(_) => again,
                Err(_) => emit_program(c, native, p, st, io, res),
            }
        }
        other => other,
    };
    let original = original.map(|(shader, wave, _)| (shader, wave));

    if !matches!(original, Err(ShaderError::Unsupported { .. })) {
        return original;
    }
    let edges = Threading::constant_edges(p, st);
    if edges.is_empty() {
        return original;
    }
    let p = IrCore::thread_edges(p, &edges)?;
    let st = Structure::structure(&p)?;
    let io = Io::raise(&p, native)?;
    let res = Resource::track(&p, &native.layout, native.stage, Some(&st))?;
    emit_program(c, native, &p, &st, &io, &res).map(|(shader, wave, _)| (shader, wave))
}

pub(in crate::ShaderIr::Emit) fn safe_single_wave_loops(
    p: &IrCore::Program,
    st: &Structure::Structured,
    res: &Resource::Resources,
    wide: &std::collections::HashSet<usize>,
    targets: &[usize],
    more: &[usize],
) -> bool {
    let n = p.blocks.len();
    let order = IrCore::reverse_postorder(&p.blocks);
    let mut rpo = vec![usize::MAX; n];
    for (i, &b) in order.iter().enumerate() {
        rpo[b] = i;
    }
    let mut succ = vec![Vec::new(); n];
    let mut pred = vec![Vec::new(); n];
    let mut back_edges = Vec::new();
    for (b, blk) in p.blocks.iter().enumerate() {
        if rpo[b] == usize::MAX {
            continue;
        }
        match blk.exit {
            IrCore::Exit::Jump(t) => {
                succ[b].push(t);
                pred[t].push(b);
                if rpo[t] <= rpo[b] {
                    back_edges.push((b, t));
                }
            }
            IrCore::Exit::Branch { taken, not_taken } => {
                succ[b].push(taken);
                succ[b].push(not_taken);
                pred[taken].push(b);
                pred[not_taken].push(b);
                if rpo[taken] <= rpo[b] {
                    back_edges.push((b, taken));
                }
                if rpo[not_taken] <= rpo[b] {
                    back_edges.push((b, not_taken));
                }
            }
            IrCore::Exit::End | IrCore::Exit::Indirect => {}
        }
    }
    if back_edges.is_empty() {
        return true;
    }
    let counted = Counted::Counted::new(p);

    let alike = ByHash::current_lowering()
        .alike
        .then(|| Alike::find(p, st, &res.waterfall.reads))
        .flatten();
    let is_uniform_without_widen = |u: usize| -> bool {
        if wide.contains(&u) || more.contains(&u) {
            return false;
        }
        if let Some(al) = &alike {
            return al.together.get(u).copied().unwrap_or(false);
        }
        match st.exits[u] {
            Structure::LaneExit::Jump(_) => true,
            Structure::LaneExit::Branch { when, .. } => {
                st.wave_any[u].is_none()
                    && st
                        .bools
                        .support(when)
                        .iter()
                        .all(|a| matches!(a, Structure::Atom::Uniform(_)))
            }
            Structure::LaneExit::End | Structure::LaneExit::Indirect => false,
        }
    };
    let mut in_loop = vec![false; n];
    let mut stack = Vec::new();
    for &(latch, header) in &back_edges {
        in_loop.fill(false);
        in_loop[header] = true;
        stack.clear();
        if !in_loop[latch] {
            in_loop[latch] = true;
            stack.push(latch);
        }
        while let Some(v) = stack.pop() {
            for &pr in &pred[v] {
                if !in_loop[pr] {
                    in_loop[pr] = true;
                    stack.push(pr);
                }
            }
        }

        let bounded = counted
            .passes(header, |q| rpo[q] != usize::MAX && rpo[header] <= rpo[q])
            .is_some();
        if !bounded
            && more.iter().any(|&b| {
                b == latch
                    || (in_loop[b] && succ[b].iter().any(|&t| !in_loop[t] || rpo[t] <= rpo[b]))
            })
        {
            return false;
        }
        let touches = targets
            .iter()
            .chain(more.iter())
            .any(|&b| in_loop.get(b).copied().unwrap_or(false));
        if !touches {
            continue;
        }
        for u in 0..n {
            if !in_loop[u] {
                continue;
            }

            if u != header && pred[u].iter().any(|&pr| !in_loop[pr]) {
                return false;
            }

            if matches!(
                st.exits[u],
                Structure::LaneExit::End | Structure::LaneExit::Indirect
            ) {
                return false;
            }
            let exits_or_back = succ[u].iter().any(|&t| !in_loop[t] || rpo[t] <= rpo[u]);
            if exits_or_back {
                if is_uniform_without_widen(u) {
                    continue;
                }

                let is_widened = wide.contains(&u) || more.contains(&u);
                if !(is_widened && bounded) {
                    return false;
                }
            }
        }
    }
    true
}

#[cfg(test)]
pub(in crate::ShaderIr::Emit) fn widen(
    c: &Container,
    native: &NativeProgram,
    p: &IrCore::Program,
    per_lane_resources: bool,
    reject_unbounded_barriers: bool,
) -> Result<(HostShader, Option<u32>, Vec<usize>), ShaderError> {
    widen_with(
        c,
        native,
        p,
        None,
        per_lane_resources,
        reject_unbounded_barriers,
    )
}

pub(in crate::ShaderIr::Emit) fn widen_with(
    c: &Container,
    native: &NativeProgram,
    p: &IrCore::Program,
    pre: Option<(&Structure::Structured, &Io::Io, &Resource::Resources)>,
    per_lane_resources: bool,
    reject_unbounded_barriers: bool,
) -> Result<(HostShader, Option<u32>, Vec<usize>), ShaderError> {
    const NOT: ShaderError = ShaderError::Unsupported {
        offset: 0,
        what: "wave-wide branches in a thread group of several console waves",
    };
    const UNBOUNDED_LOOP_BARRIER: ShaderError = ShaderError::Unsupported {
        offset: 0,
        what: "a group barrier inside an unbounded or divergent loop",
    };
    match native.io {
        crate::ShaderIr::Native::StageIo::Cs(_) if !(native.wave64 && host_uses_wave32()) => {}
        crate::ShaderIr::Native::StageIo::Cs(cs) if cs.threads.iter().product::<u32>() == 64 => {}
        _ => return Err(NOT),
    }
    let mut wide = std::collections::HashSet::new();
    let io_owned;
    let io = match pre {
        Some((_, io, _)) => io,
        None => {
            io_owned = Io::raise(p, native)?;
            &io_owned
        }
    };
    let per_lane_owned;
    let per_lane: Option<&Resource::Resources> = if per_lane_resources {
        match pre {
            Some((_, _, res)) => Some(res),
            None => {
                let st = Structure::structure(p)?;
                per_lane_owned = Resource::track(p, &native.layout, native.stage, Some(&st))?;
                Some(&per_lane_owned)
            }
        }
    } else {
        None
    };
    loop {
        let st_owned;
        let st = if wide.is_empty()
            && let Some((pre_st, _, _)) = pre
        {
            pre_st
        } else {
            st_owned = Structure::structure_wide(p, &wide)?;
            &st_owned
        };
        let tracked;
        let res = match per_lane {
            Some(res) => res,
            None if wide.is_empty() && pre.is_some() => pre.unwrap().2,
            None => {
                tracked = Resource::track(p, &native.layout, native.stage, Some(st))?;
                &tracked
            }
        };
        Lower::take_needs();
        let r = emit_program(c, native, p, st, io, res);
        let needs = Lower::take_needs();

        let stuck = matches!(&r, Err(ShaderError::Unsupported { what, .. })
                if Lower::needs_every_lane(what) || *what == Lower::LANE_MASK && !needs.is_empty())
            || matches!(&r, Ok((_, Some(64), _))) && !needs.is_empty();
        if !stuck {
            if reject_unbounded_barriers
                && let Ok((_, wave, ref meets)) = r
                && wave != Some(64)
                && !safe_single_wave_loops(p, st, res, &wide, meets, &[])
            {
                return Err(UNBOUNDED_LOOP_BARRIER);
            }

            if Lower::made_on() && r.is_ok() {
                let escapes = Lower::scalar_escapes(p, st);
                if escapes.is_none_or(|e| !e.is_empty()) {
                    return Err(ShaderError::Unsupported {
                        offset: 0,
                        what: "a scalar written where some lanes run, read where the others run",
                    });
                }
            }
            return r;
        }
        let more: Vec<usize> = Lower::branches_around_of(p, st, res, &needs)
            .unwrap_or_default()
            .into_iter()
            .filter(|b| !wide.contains(b))
            .collect();
        if more.is_empty() {
            return r;
        }
        if reject_unbounded_barriers && !safe_single_wave_loops(p, st, res, &wide, &needs, &more) {
            return Err(UNBOUNDED_LOOP_BARRIER);
        }
        wide.extend(more);
    }
}

pub(in crate::ShaderIr::Emit) fn corner_index_mask() -> u32 {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *ON.get_or_init(|| None::<std::ffi::OsString>.is_some_and(|v| v == "1")) {
        0x1FF
    } else {
        0x3FF
    }
}

pub(in crate::ShaderIr::Emit) fn lane_pairs(
    c: &Container,
    native: &NativeProgram,
    p: &IrCore::Program,
    per_lane_in: Option<&Structure::Structured>,
    io_in: Option<&Io::Io>,
) -> Result<(HostShader, Option<u32>, Vec<usize>), ShaderError> {
    let per_lane_owned;
    let per_lane = match per_lane_in {
        Some(st) => st,
        None => {
            per_lane_owned = Structure::structure(p)?;
            &per_lane_owned
        }
    };
    let wide: std::collections::HashSet<usize> = (0..p.blocks.len())
        .filter(|&b| per_lane.wave_any.get(b).copied().flatten().is_some())
        .collect();
    let st = Structure::structure_wide(p, &wide)?;
    let io_owned;
    let io = match io_in {
        Some(io) => io,
        None => {
            io_owned = Io::raise(p, native)?;
            &io_owned
        }
    };
    let res = Resource::track(p, &native.layout, native.stage, Some(&st))?;
    Lower::take_needs();
    let r = Lower::with_lane_pairs(|| emit_program(c, native, p, &st, io, &res));
    Lower::take_needs();
    r
}
