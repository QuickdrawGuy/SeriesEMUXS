use super::*;

pub(in crate::Graphics::Host) fn plan_card_order(runs: &[&HostList]) {
    let _zone = crate::Profiling::zone!("plan_card_order");
    use std::sync::Arc;
    PLANNED.with(|p| p.borrow_mut().clear());
    CARD_COPIES.with(|c| c.borrow_mut().clear());
    let do_copy = copy_late();
    let do_refresh = refresh_late();
    let do_fill = fill_late();
    if !(do_copy || do_refresh || do_fill) {
        return;
    }

    let card = (do_copy || do_refresh)
        && CARD_WORK
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some();
    let need_owners = do_refresh && card;
    let (written, by_copy, owners) = {
        let line = line();
        if line.written.is_empty() {
            return;
        }
        let mut owners: Vec<(usize, Arc<crate::Graphics::Shadow::Shadow>)> = Vec::new();
        if need_owners {
            for item in &line.line {
                if let Late::Run(flight) = item {
                    for shadow in flight
                        .back
                        .iter()
                        .map(|(s, _)| s)
                        .chain(flight.closed.iter().map(|(_, _, from)| from))
                    {
                        let key = Arc::as_ptr(shadow) as usize;
                        if !owners.iter().any(|o| o.0 == key) {
                            owners.push((key, Arc::clone(shadow)));
                        }
                    }
                }
            }
        }
        (line.written.clone(), line.by_copy.clone(), owners)
    };
    let any_written = |from: usize, to: usize| touches(&written, from, to);

    struct Item {
        list: usize,
        at: usize,
        kind: u8,
        from: usize,
        to: usize,
        src: usize,
        shadow: Option<Arc<crate::Graphics::Shadow::Shadow>>,
    }
    let est_items: usize = runs.iter().map(|l| l.deferred().copies.len()).sum();
    let mut items: Vec<Item> = Vec::with_capacity(est_items);
    for (i, list) in runs.iter().enumerate() {
        for step in &list.deferred().copies {
            let at = step as *const Step as usize;
            let item = |kind, from, len, src, shadow| Item {
                list: i,
                at,
                kind,
                from,
                to: from + len,
                src,
                shadow,
            };
            match step {
                &Step::Copy(dst, src, len, _) => items.push(item(0, dst, len, src, None)),
                &Step::Fill(dst, src, len, _) => items.push(item(1, src, len, dst, None)),
                Step::Refresh(shadow, address, len, _) => {
                    items.push(item(2, *address, *len, 0, Some(Arc::clone(shadow))));
                }
                Step::Exact(shadow, address, len, _) => {
                    items.push(item(3, *address, *len, 0, Some(Arc::clone(shadow))));
                }
                &Step::HostRead(src, len, _) => items.push(item(3, src, len, 0, None)),
                Step::GpuWrite(shadow, address, len) => {
                    items.push(item(4, *address, *len, 0, Some(Arc::clone(shadow))));
                }
                Step::Run(_) => return,
                Step::Host(_) => continue,
            }
        }
    }

    let mut gpu_writes: FastMap<usize, Vec<(usize, usize, usize)>> = FastMap::default();
    if do_fill || need_owners {
        for t in items.iter().filter(|t| t.kind == 4) {
            if let Some(c) = &t.shadow {
                gpu_writes
                    .entry(Arc::as_ptr(c) as usize)
                    .or_default()
                    .push((t.list, t.from, t.to));
            }
        }
    }
    let shaders_write = |copy: usize, before_list: usize, from: usize, to: usize| {
        gpu_writes.get(&copy).is_some_and(|w| {
            w.iter()
                .any(|&(l, a, b)| l < before_list && a < to && from < b)
        })
    };

    if do_fill {
        let met = items
            .iter()
            .filter(|t| t.kind == 1 && any_written(t.from, t.to))
            .count();
        if met != 0 {
            FILL_LATE[3].fetch_add(met as u64, Ordering::Relaxed);
        }
    }

    let one_owner = |from: usize, to: usize| -> Option<usize> {
        let mut iter = by_copy
            .iter()
            .filter(|&&(_, a, b)| a < to && from < b)
            .map(|&(o, _, _)| o);
        let first = iter.next()?;
        iter.all(|o| o == first).then_some(first)
    };

    let usable = |c: &crate::Graphics::Shadow::Shadow, from: usize, len: usize| {
        !c.writes_stay() && c.offset_in(from as u64).is_some() && c.left(from as u64) >= len as u64
    };
    let key = |c: &Arc<crate::Graphics::Shadow::Shadow>| Arc::as_ptr(c) as usize;

    let mut reads: Vec<usize> = Vec::new();
    let mut writes: Vec<usize> = Vec::new();
    #[inline]
    fn take(reads: &mut Vec<usize>, writes: &mut Vec<usize>, from: &[usize], to: usize) -> bool {
        if from.iter().any(|f| writes.contains(f) || *f == to) || reads.contains(&to) {
            return false;
        }
        reads.extend_from_slice(from);
        writes.push(to);
        true
    }

    PLANNED.with(|cell| {
        let mut plan = cell.borrow_mut();
        for (n, t) in items.iter().enumerate() {
            match t.kind {
                1 if do_fill => {
                    let (src, len, dst) = (t.from, t.to - t.from, t.src);
                    if !any_written(src, src + len) {
                        continue;
                    }
                    if let Some(owner) = one_owner(src, src + len)
                        && let Some(shadow) = crate::Graphics::Shadow::find(src as u64, len as u64)
                        && key(&shadow) == owner
                        && usable(&shadow, src, len)
                        && let Some(from) = shadow.offset_in(src as u64)
                        && let Some((chunk, at)) = runs[t.list].fill_chunk(dst, len)
                        && !shaders_write(owner, t.list, src, src + len)
                    {
                        plan.insert(
                            t.at,
                            Planned::Fill(shadow, chunk, at, from, t.list, src, src + len),
                        );
                    } else {
                        plan.insert(t.at, Planned::Wait(t.list, src, src + len));
                    }
                }
                0 if do_copy && card => {
                    let (dst, src, len) = (t.from, t.src, t.to - t.from);
                    if !any_written(src, src + len) && !any_written(dst, dst + len) {
                        continue;
                    }
                    let why: Result<Planned, &str> = (|| {
                        if touches(&written, dst, dst + len) {
                            return Err("flights write its destination");
                        }
                        let source = crate::Graphics::Shadow::find(src as u64, len as u64)
                            .ok_or("no host copy of its source")?;
                        let dest = crate::Graphics::Shadow::find(dst as u64, len as u64)
                            .ok_or("no host copy of its destination")?;
                        let src_key = key(&source);
                        let dst_key = key(&dest);
                        if !usable(&source, src, len)
                            || !usable(&dest, dst, len)
                            || src_key == dst_key
                        {
                            return Err("the fed heap's copy, too short, or the same copy");
                        }
                        if by_copy
                            .iter()
                            .any(|&(o, a, b)| a < src + len && src < b && o != src_key)
                        {
                            return Err("another copy's shaders write its source");
                        }

                        let mut extra: Vec<(Arc<crate::Graphics::Shadow::Shadow>, usize, usize)> =
                            Vec::new();
                        for (m, u) in items.iter().enumerate() {
                            if m == n {
                                continue;
                            }
                            if m > n
                                && u.kind == 0
                                && u.src < dst + len
                                && dst < u.src + (u.to - u.from)
                            {
                                return Err(
                                    "another title buffer copy after it reads its destination",
                                );
                            }
                            if !(u.from < dst + len && dst < u.to) {
                                continue;
                            }
                            match (u.kind, &u.shadow) {
                                (2 | 4, Some(c)) if key(c) == dst_key => {}
                                (1, _) if m < n && !(do_fill && any_written(u.from, u.to)) => {}
                                (2 | 3, _) if m < n => {}
                                (2, Some(c)) => {
                                    let ck = key(c);
                                    if ck == src_key {
                                        return Err(
                                            "its source's copy holds its destination's bytes",
                                        );
                                    }
                                    if extra.iter().any(|e| key(&e.0) == ck) {
                                        continue;
                                    }
                                    let (start, n) = c.span();
                                    let (a, b) = (
                                        dst.max(start as usize),
                                        (dst + len).min((start + n) as usize),
                                    );
                                    if a >= b || !usable(c, a, b - a) {
                                        return Err(
                                            "another copy over its destination is the fed heap's, or too short",
                                        );
                                    }
                                    extra.push((Arc::clone(c), a, b));
                                }
                                (4, _) => {
                                    return Err(
                                        "another copy's shaders write its destination in this submission",
                                    );
                                }
                                (0, _) => {
                                    return Err("another title buffer copy writes its destination");
                                }
                                (1, _) => return Err("a fill after it reads its destination"),
                                (3, _) => {
                                    return Err(
                                        "a texture, a read on the CPU or an exact refresh after it reads its destination",
                                    );
                                }
                                _ => {
                                    return Err(
                                        "another step of the submission touches its destination",
                                    );
                                }
                            }
                        }

                        if writes.contains(&src_key)
                            || dst_key == src_key
                            || reads.contains(&dst_key)
                            || extra
                                .iter()
                                .any(|e| key(&e.0) == src_key || reads.contains(&key(&e.0)))
                        {
                            return Err("its copies meet another card copy of the list");
                        }
                        take(&mut reads, &mut writes, &[src_key], dst_key);
                        for e in &extra {
                            take(&mut reads, &mut writes, &[src_key], key(&e.0));
                        }
                        Ok(Planned::Copy(source, dest, src, len, extra))
                    })();
                    match why {
                        Ok(p) => {
                            plan.insert(t.at, p);
                        }
                        Err(_) => {
                            CARD_ORDER[2].fetch_add(1, Ordering::Relaxed);
                        }
                    }
                }
                2 if need_owners => {
                    let Some(copy) = &t.shadow else { continue };
                    let (from, to) = (t.from, t.to);
                    let mine = key(copy);
                    if !touches_other(&written, &by_copy, mine, from, to) {
                        continue;
                    }
                    let why: Result<Planned, &str> = (|| {
                        let mut pieces = Vec::new();
                        let mut sources = Vec::new();
                        for &(o, a, b) in by_copy
                            .iter()
                            .filter(|&&(o, a, b)| o != mine && a < to && from < b)
                        {
                            let (a, b) = (a.max(from), b.min(to));
                            if o == 0 {
                                return Err("a read-back writes those bytes");
                            }
                            if by_copy.iter().any(|&(p, c, d)| p != o && c < b && a < d) {
                                return Err("two copies' shaders write the same bytes");
                            }
                            let source = owners
                                .iter()
                                .find(|w| w.0 == o)
                                .map(|w| Arc::clone(&w.1))
                                .ok_or("the writing flight is being landed")?;
                            if !usable(&source, a, b - a) || !usable(copy, a, b - a) {
                                return Err("the fed heap's copy, or too short");
                            }
                            if shaders_write(mine, usize::MAX, a, b) {
                                return Err("its own shaders write those bytes in this submission");
                            }
                            sources.push(o);
                            pieces.push((source, a, b));
                        }
                        if !take(&mut reads, &mut writes, &sources, mine) {
                            return Err("its copies meet another card copy of the list");
                        }
                        Ok(Planned::Refresh(pieces))
                    })();
                    match why {
                        Ok(p) => {
                            plan.insert(t.at, p);
                        }
                        Err(_) => {
                            CARD_ORDER[5].fetch_add(1, Ordering::Relaxed);
                        }
                    }
                }
                _ => {}
            }
        }
    });
}

pub(in crate::Graphics::Host) fn recheck_plan() -> bool {
    let stale = |w: &crate::Graphics::Shadow::Shadow, a: usize, n: usize, kind: usize| -> bool {
        let Some(why) = w.stale_why(a, n) else {
            return false;
        };
        RECHECK[kind * 3 + why].fetch_add(1, Ordering::Relaxed);
        true
    };
    PLANNED.with(|p| {
        let mut p = p.borrow_mut();
        if p.is_empty() {
            return false;
        }
        let before = p.len();
        let mut waits = Vec::new();
        p.retain(|at, planned| match planned {
            Planned::Copy(source, _, src, len, _) => !stale(source, *src, *len, 0),
            &mut Planned::Fill(ref shadow, _, _, _, list, from, to) => {
                if stale(shadow, from, to - from, 2) {
                    waits.push((*at, Planned::Wait(list, from, to)));
                    return false;
                }
                true
            }
            Planned::Refresh(pieces) => !pieces
                .iter()
                .fold(false, |any, (w, a, b)| stale(w, *a, b - a, 1) || any),
            Planned::Wait(..) => true,
        });
        let dropped = before - p.len();
        if dropped != 0 {
            CARD_ORDER[6].fetch_add(dropped as u64, Ordering::Relaxed);
        }
        p.extend(waits);
        before > p.len()
    })
}

#[inline]
pub(in crate::Graphics::Host) fn touches(ranges: &[(usize, usize)], from: usize, to: usize) -> bool {
    if from >= to || ranges.is_empty() {
        return false;
    }
    let at = ranges.partition_point(|r| r.1 <= from);
    ranges.get(at).is_some_and(|r| r.0 < to)
}

#[inline]
pub(in crate::Graphics::Host) fn touches_other(
    written: &[(usize, usize)],
    by_copy: &[(usize, usize, usize)],
    copy: usize,
    from: usize,
    to: usize,
) -> bool {
    touches(written, from, to)
        && by_copy
            .iter()
            .any(|&(owner, a, b)| owner != copy && a < to && b > from)
}

#[inline]
pub(in crate::Graphics::Host) fn join_ranges(
    ranges: &mut Vec<(usize, usize)>,
    more: impl IntoIterator<Item = (usize, usize)>,
) {
    ranges.extend(more.into_iter().filter(|r| r.0 < r.1));
    if ranges.len() <= 1 {
        return;
    }
    ranges.sort_unstable();
    let mut write = 0usize;
    for read in 1..ranges.len() {
        let (from, to) = ranges[read];
        if from <= ranges[write].1 {
            ranges[write].1 = ranges[write].1.max(to);
        } else {
            write += 1;
            ranges[write] = (from, to);
        }
    }
    ranges.truncate(write + 1);
}

#[inline]
pub(in crate::Graphics::Host) fn join_copy_ranges(
    ranges: &mut Vec<(usize, usize, usize)>,
    more: impl IntoIterator<Item = (usize, usize, usize)>,
) {
    ranges.extend(more.into_iter().filter(|r| r.1 < r.2));
    if ranges.len() <= 1 {
        return;
    }
    ranges.sort_unstable();
    let mut write = 0usize;
    for read in 1..ranges.len() {
        let (owner, from, to) = ranges[read];
        if ranges[write].0 == owner && from <= ranges[write].2 {
            ranges[write].2 = ranges[write].2.max(to);
        } else {
            write += 1;
            ranges[write] = (owner, from, to);
        }
    }
    ranges.truncate(write + 1);
}

#[inline]
pub(in crate::Graphics::Host) fn flying() -> bool {
    if !late() {
        return false;
    }
    let line = line();
    line.settling || line.line.iter().any(|l| matches!(l, Late::Run(_)))
}

pub(in crate::Graphics::Host) fn late_blocked(runs: &[&HostList]) -> Option<usize> {
    let _zone = crate::Profiling::zone!("late_blocked");
    let (written, by_copy) = {
        let line = line();
        if line.written.is_empty() {
            return None;
        }
        (line.written.clone(), line.by_copy.clone())
    };
    blocked_by(&written, &by_copy, runs, true)
}

pub(in crate::Graphics::Host) fn blocked_by_steps<'a>(
    written: &[(usize, usize)],
    by_copy: &[(usize, usize, usize)],
    steps: impl IntoIterator<Item = &'a Step>,
) -> Option<(usize, Option<usize>)> {
    if written.is_empty() {
        return None;
    }
    let any_written = |from: usize, to: usize| touches(written, from, to);
    let mut read_stat: Option<Option<usize>> = None;
    for step in steps {
        match step {
            &Step::Copy(dst, src, len, _) => {
                if planned(step) {
                    continue;
                }
                if read_stat.is_none()
                    && (any_written(src, src + len) || any_written(dst, dst + len))
                {
                    read_stat = Some(Some(15));
                }
            }
            &Step::Fill(_, src, len, _) => {
                if read_stat.is_none() && !planned(step) && any_written(src, src + len) {
                    read_stat = Some(Some(16));
                }
            }
            &Step::HostRead(src, len, _) => {
                if read_stat.is_none() && any_written(src, src + len) {
                    read_stat = Some(Some(16));
                }
            }
            Step::Refresh(shadow, address, len, _) => {
                if read_stat.is_none() && !planned(step) {
                    let (from, to) = (*address, *address + *len);
                    let copy = std::sync::Arc::as_ptr(shadow) as usize;
                    if touches_other(written, by_copy, copy, from, to) {
                        read_stat = Some(Some(17));
                    }
                }
            }
            Step::Exact(shadow, address, len, _) => {
                if read_stat.is_none() {
                    let (from, to) = (*address, *address + *len);
                    let copy = std::sync::Arc::as_ptr(shadow) as usize;
                    if touches_other(written, by_copy, copy, from, to) {
                        read_stat = Some(Some(17));
                    }
                }
            }
            Step::Run(_) => return Some((WHY_RUN, None)),
            Step::GpuWrite(..) | Step::Host(_) => {}
        }
    }
    read_stat.map(|stat| (WHY_READ, stat))
}

pub(in crate::Graphics::Host) fn blocked_by(
    written: &[(usize, usize)],
    by_copy: &[(usize, usize, usize)],
    runs: &[&HostList],
    count: bool,
) -> Option<usize> {
    if written.is_empty() {
        return None;
    }
    let mut read_stat: Option<Option<usize>> = None;
    for list in runs {
        let deferred = list.deferred();
        if let Some((why, stat)) = blocked_by_steps(written, by_copy, &deferred.copies) {
            if why == WHY_RUN {
                return Some(WHY_RUN);
            }
            if read_stat.is_none() {
                read_stat = Some(stat);
            }
        }
    }
    if let Some(stat) = read_stat {
        if count && let Some(slot) = stat {
            LATE_STATS[slot].fetch_add(1, Ordering::Relaxed);
        }
        return Some(WHY_READ);
    }
    None
}

pub(in crate::Graphics::Host) fn stale_under_flights(runs: &[&HostList]) -> bool {
    use std::sync::Arc;

    let mut spans: Vec<(Arc<crate::Graphics::Shadow::Shadow>, usize, usize)> = Vec::new();
    for list in runs {
        for step in &list.deferred().copies {
            let refreshed = match step {
                Step::Refresh(shadow, address, len, _) | Step::Exact(shadow, address, len, _) => {
                    Some((shadow, *address, *len))
                }
                _ => None,
            };
            if let Some((shadow, address, len)) = refreshed
                && shadow.writes_pending()
            {
                match spans.iter_mut().find(|s| Arc::ptr_eq(&s.0, shadow)) {
                    Some(s) => {
                        s.1 = s.1.min(address);
                        s.2 = s.2.max(address + len);
                    }
                    None => spans.push((Arc::clone(shadow), address, address + len)),
                }
            }
        }
    }

    let mut runs_left = 512;
    spans
        .iter()
        .any(|(shadow, from, to)| shadow.merge_under_writes(*from, *to - *from, &mut runs_left))
}
