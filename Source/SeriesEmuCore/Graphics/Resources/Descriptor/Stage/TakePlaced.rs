use super::*;

#[inline]
pub(crate) fn find(r: &Record, live: &Live) -> Option<Taken> {
    debug_assert!(
        live.serial() != 0,
        "a staged view found for a list not live"
    );
    match r.generation >> KIND_SHIFT {
        0 => {
            let e = entry_made(r.i)?;
            let kept = kept_answering(e, e.key.load(Acquire), r.generation, None)?;
            Some(Taken {
                shows: Shows::Kept(kept),
                found: Found::Table,
                made: false,
            })
        }
        PLACED => {
            if let Some(c) = carried(r)
                && let Some(taken) = take_carried(&c)
            {
                return Some(taken);
            }
            match take_entry(r, false) {
                Got::Staged(taken) => Some(taken),
                _ => None,
            }
        }
        MIP => match take_entry(r, false) {
            Got::Staged(taken) => Some(taken),
            _ => None,
        },
        _ => None,
    }
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor::Stage) fn take_carried(
    c: &Carried,
) -> Option<Taken> {
    let heap = heap()?;
    let framed = heap.framed.get(c.slot as usize)?.load(Acquire).cast_const();
    (!framed.is_null() && live_ref(framed).slot == c.slot)
        .then(|| Taken::framed(framed, Found::Carried, false))
}

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor::Stage) fn now() -> u64 {
    crate::Graphics::Frame::current() + 1
}

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor::Stage) fn touch(used: &AtomicU64, now: u64) {
    if used.load(Relaxed) != now {
        used.store(now, Relaxed);
    }
}

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor::Stage) fn kept_answers(
    k: &Kept,
    key: u64,
    generation: u32,
    words: Option<u64>,
) -> bool {
    answers(key, generation)
        && k.staged.index == key as u32
        && match words {
            Some(words) => k.key == words,
            None => (k.key >> 32) as u32 == generation,
        }
}

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor::Stage) fn kept_answering(
    e: &Entry,
    key: u64,
    generation: u32,
    words: Option<u64>,
) -> Option<*const Kept> {
    if !answers(key, generation) {
        return None;
    }
    let kept = e.view.load(Acquire).cast_const();
    (!kept.is_null() && kept_answers(live_ref(kept), key, generation, words)).then_some(kept)
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor::Stage) fn put_kept(
    e: &Entry,
    held: &mut Option<Arc<Kept>>,
    kept: &Arc<Kept>,
    new: u64,
    now: u64,
) -> Option<Arc<Kept>> {
    let old = held.replace(Arc::clone(kept));
    e.view.store(Arc::as_ptr(kept).cast_mut(), Release);
    e.used.store(now, Relaxed);
    let was = e.key.swap(new, AcqRel);
    if was != 0 && was != new {
        moved_other();
    }
    old
}

pub(in crate::Graphics::Resources::Descriptor::Stage) fn take_kept(i: u32, generation: u32) -> Got {
    let now = now();
    let Some(e) = entry(i) else {
        return match view_at(i, generation) {
            Some(view) if is_other(&view) => Got::Other(view),
            Some(view) => {
                count(N::Direct);
                Got::Direct(view)
            }
            None => Got::Gone,
        };
    };
    if let Some(kept) = kept_answering(e, e.key.load(Acquire), generation, None) {
        touch(&e.used, now);
        return Got::Staged(Taken {
            shows: Shows::Kept(kept),
            found: Found::Table,
            made: false,
        });
    }

    let mut held = e.kept.lock().unwrap_or_else(|e| e.into_inner());
    let key = e.key.load(Acquire);
    if let Some(kept) = held
        .as_ref()
        .filter(|k| kept_answers(k, key, generation, None))
    {
        touch(&e.used, now);
        return Got::Staged(Taken::kept(kept, Found::Table, false));
    }
    let Some(view) = view_at(i, generation) else {
        count(N::Gone);
        return Got::Gone;
    };
    if is_other(&view) {
        return Got::Other(view);
    }
    let kept = match make_kept(view, (u64::from(generation) << 32) | u64::from(i)) {
        Ok(kept) => kept,
        Err(got) => return got,
    };
    let flags = if super::super::Host::is_texture_view(&kept.view) {
        TEXTURE
    } else {
        0
    };
    let new = (u64::from(generation | flags) << 32) | u64::from(kept.staged.index);
    let mut met_while_made = false;
    let old = {
        let mut ranged = RANGED.lock().unwrap_or_else(|e| e.into_inner());
        let ranged = ranged.get_or_insert_with(Ranged::default);

        if kept
            .range
            .is_some_and(|range| SEQ.load(SeqCst) != kept.stamp && met_since(kept.stamp, range))
        {
            met_while_made = true;
            None
        } else {
            match kept.range {
                Some((start, end)) => {
                    ranged.insert(i, generation, start, end);
                    HAS_RANGED.store(true, Release);
                }
                None => {
                    ranged.remove(i);
                    if ranged.by_id.is_empty() {
                        HAS_RANGED.store(false, Release);
                    }
                }
            }
            put_kept(e, &mut held, &kept, new, now)
        }
    };
    drop(held);

    if met_while_made {
        moved_other();
        count(N::MetWhileMade);
        let taken = Taken::kept(&kept, Found::Table, true);
        retire(Ended::Kept(kept));
        return Got::Staged(taken);
    }
    if let Some(old) = old {
        retire(Ended::Kept(old));
    }
    if view_at(i, generation).is_none() && e.key.compare_exchange(new, 0, AcqRel, Relaxed).is_ok() {
        moved_other();
    }
    Got::Staged(Taken::kept(&kept, Found::Table, true))
}

pub(in crate::Graphics::Resources::Descriptor::Stage) fn take_entry(
    r: &Record,
    make: bool,
) -> Got {
    let Some((i, generation)) = carried_entry(r) else {
        return take_placed(r.i, r.generation, make);
    };
    let Some(e) = PLACED_TABLE.made(i) else {
        return take_placed(r.i, r.generation, make);
    };
    let words = (u64::from(r.generation) << 32) | u64::from(r.i);
    let now = now();
    if let Some(kept) = kept_answering(e, e.key.load(Acquire), generation, Some(words)) {
        touch(&e.used, now);
        return Got::Staged(Taken {
            shows: Shows::Kept(kept),
            found: Found::Table,
            made: false,
        });
    }

    let mut held = e.kept.lock().unwrap_or_else(|e| e.into_inner());
    let key = e.key.load(Acquire);
    if let Some(kept) = held
        .as_ref()
        .filter(|k| kept_answers(k, key, generation, Some(words)))
    {
        touch(&e.used, now);
        return Got::Staged(Taken::kept(kept, Found::Table, false));
    }

    if e.generation.load(Acquire) != generation {
        drop(held);
        count(N::NamedGone);
        return take_placed(r.i, r.generation, make);
    }
    if !make {
        return Got::Gone;
    }
    let Some(view) = view_at(r.i, r.generation) else {
        count(N::Gone);
        return Got::Gone;
    };
    let kept = match make_kept(view, words) {
        Ok(kept) => kept,
        Err(got) => return got,
    };
    let flags = if super::super::Host::is_texture_view(&kept.view) {
        TEXTURE
    } else {
        0
    };
    let new = (u64::from(generation | flags) << 32) | u64::from(kept.staged.index);
    let mut met_while_made = false;
    let old = {
        let mut ranged = RANGED_ENTRIES.lock().unwrap_or_else(|e| e.into_inner());
        let ranged = ranged.get_or_insert_with(Ranged::default);

        if kept
            .range
            .is_some_and(|range| SEQ.load(SeqCst) != kept.stamp && met_since(kept.stamp, range))
        {
            met_while_made = true;
            None
        } else {
            match kept.range {
                Some((start, end)) => {
                    ranged.insert(i, generation, start, end);
                    HAS_RANGED_ENTRIES.store(true, Release);
                }
                None => {
                    ranged.remove(i);
                    if ranged.by_id.is_empty() {
                        HAS_RANGED_ENTRIES.store(false, Release);
                    }
                }
            }
            put_kept(e, &mut held, &kept, new, now)
        }
    };
    drop(held);

    if met_while_made {
        moved_other();
        count(N::MetWhileMade);
        let taken = Taken::kept(&kept, Found::Table, true);
        retire(Ended::Kept(kept));
        return Got::Staged(taken);
    }
    if let Some(old) = old {
        retire(Ended::Kept(old));
    }
    if e.generation.load(Acquire) != generation
        && e.key.compare_exchange(new, 0, AcqRel, Relaxed).is_ok()
    {
        moved_other();
    }
    Got::Staged(Taken::kept(&kept, Found::Table, true))
}

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor::Stage) fn is_other(view: &View) -> bool {
    matches!(
        view,
        View::Constant(..) | View::Sampler(_) | View::ConsoleSampler(_)
    )
}

pub(in crate::Graphics::Resources::Descriptor::Stage) fn take_placed(
    i: u32,
    generation: u32,
    make: bool,
) -> Got {
    let key = (u64::from(generation) << 32) | u64::from(i);
    let framed = with_mine(|m| {
        m.begin();
        let address = super::super::placed_address(i, generation)?;
        if !within(&m.heap, address, address + 1) {
            return None;
        }
        let heap = heap()?;
        if let Some(f) = m.fallback.get(&key)
            && heap.owner[f.slot as usize].load(Acquire) == m.set.serial
        {
            count(N::FallbackFound);
            return Some(Got::Staged(Taken::framed(
                Arc::as_ptr(f),
                Found::Fallback,
                false,
            )));
        }
        if !make {
            return Some(Got::Gone);
        }

        let view = view_at(i, generation)?;
        let range = range(&view).filter(|r| within(&m.heap, r.0, r.1))?;
        if !matches!(&view, View::Placed(_, resource, _) if resource[0] == BUFFER) {
            return None;
        }
        Some(match m.frame(heap, view, range) {
            Ok((framed, _)) => {
                count(N::FallbackMade);
                let taken = Taken::framed(Arc::as_ptr(&framed), Found::Fallback, true);
                m.fallback.insert(key, framed);
                Got::Staged(taken)
            }
            Err(got) => got,
        })
    });
    if let Some(got) = framed {
        return got;
    }

    let now = now();
    let mut deferred_retire: [Option<Arc<Kept>>; 3] = [None, None, None];
    let mut deferred_drop: Option<Arc<Kept>> = None;

    let result = {
        let mut guard = shard(key).lock().unwrap_or_else(|e| e.into_inner());
        let shared = guard.get_or_insert_with(Map::default);
        if let Some(found) = shared.get(&key) {
            if !found.met.load(Acquire) {
                touch(&found.used, now);
                return Got::Staged(Taken::kept(found, Found::Fallback, false));
            }
            deferred_retire[0] = shared.remove(&key);
            deferred_drop = unranged(key);
            count(N::Stale);
        }
        if !make {
            Got::Gone
        } else if let Some(view) = view_at(i, generation) {
            match make_kept(view, key) {
                Ok(kept) => {
                    let mut met_while_made = false;
                    if let Some((start, end)) = kept.range {
                        let mut ranged = RANGED_PLACED.lock().unwrap_or_else(|e| e.into_inner());
                        if SEQ.load(SeqCst) != kept.stamp && met_since(kept.stamp, (start, end)) {
                            met_while_made = true;
                        } else {
                            deferred_retire[1] = ranged
                                .get_or_insert_with(Ranged::default)
                                .insert(key, Arc::clone(&kept), start, end);
                            HAS_RANGED_PLACED.store(true, Release);
                        }
                    }
                    if met_while_made {
                        moved_other();
                        count(N::MetWhileMade);
                        let taken = Taken::kept(&kept, Found::Fallback, true);
                        deferred_retire[2] = Some(kept);
                        Got::Staged(taken)
                    } else {
                        kept.used.store(now, Relaxed);
                        let taken = Taken::kept(&kept, Found::Fallback, true);
                        deferred_retire[2] = shared.insert(key, kept);
                        Got::Staged(taken)
                    }
                }
                Err(got) => got,
            }
        } else {
            count(N::Gone);
            Got::Gone
        }
    };

    drop(deferred_drop);
    if deferred_retire.iter().any(Option::is_some) {
        retire_all(deferred_retire.into_iter().flatten().map(Ended::Kept));
    }
    result
}

pub(in crate::Graphics::Resources::Descriptor::Stage) fn make_kept(
    view: View,
    key: u64,
) -> Result<Arc<Kept>, Got> {
    let Some(heap) = heap() else {
        count(N::Direct);
        return Err(Got::Direct(view));
    };
    let Some(slot) = with_mine(|m| m.slot(heap)) else {
        count(N::Direct);
        return Err(Got::Direct(view));
    };
    let at = cpu(heap, slot);

    let stamp = SEQ.load(SeqCst);
    let null = of_nothing(&view);

    let resource = match super::super::Host::make(&view, at) {
        Some((resource, shift)) => {
            super::super::Host::write_shift(heap.shifts.as_deref(), heap.base + slot, shift);
            resource
        }
        None if null => {
            super::super::Host::null_for(&view, at);
            super::super::Host::write_shift(heap.shifts.as_deref(), heap.base + slot, 0);
            None
        }
        None => {
            with_mine(|m| m.slots.push(slot));
            count(N::Refused + refused_kind(&view));
            return Err(Got::Refused(view));
        }
    };

    let range = range(&view);
    let placed = matches!(view, View::Placed(..));
    let buffer = range.is_some()
        && !matches!(&view, View::Placed(false, resource, _) if resource[0] != BUFFER);
    if null {
        count(N::Nulls);
    } else {
        count(N::Made + usize::from(placed) * 2 + usize::from(!buffer));
    }

    let resolved = match range {
        Some((start, end)) if buffer => super::super::Host::buffer_copy_by(&view)
            .filter(|(_, (at, len))| *at >= start && at.saturating_add((*len).max(1)) <= end)
            .map(|((copy, at, len), _)| (copy.shared(), at, len)),
        _ => None,
    };

    let shows = resource.as_ref().map(windows::core::Interface::as_raw);
    let texture = if buffer || null {
        None
    } else {
        super::super::Host::texture_use(&view).filter(|t| {
            t.side.twin.is_none()
                && t.side
                    .copy
                    .as_ref()
                    .is_none_or(|c| Some(windows::core::Interface::as_raw(&c.texture)) == shows)
        })
    };

    let staged = Staged {
        slot,
        index: heap.base + slot,
        resource,
    };
    Ok(Arc::new(Kept {
        staged,
        view,
        key,
        range,
        stamp,
        met: AtomicBool::new(false),
        resolved,
        texture,
        used: AtomicU64::new(0),
    }))
}

pub(crate) fn carry(view: &View, i: u32, generation: u32) -> [u32; 5] {
    let View::Placed(unordered, resource, desc) = view else {
        return [0; 5];
    };
    let kind = generation >> KIND_SHIFT;
    let entry = |place: u64| {
        let r = Record {
            i,
            generation,
            carried: [0; 5],
        };
        match named((u64::from(generation) << 32) | u64::from(i), place) {
            Some((entry, at)) => entry_words(&r, entry, at),
            None => [0; 5],
        }
    };

    if resource[0] != BUFFER {
        if *unordered || (kind != PLACED && kind != MIP) {
            return [0; 5];
        }
        return match range(view) {
            Some((place, _)) => entry(place),
            None => [0; 5],
        };
    }

    if kind != PLACED {
        return [0; 5];
    }
    let Some(range) = range(view) else {
        return [0; 5];
    };

    if crate::Graphics::Pieces::holds(range.0, 1) {
        count(N::NamedPieces);
        return entry(range.0);
    }

    let way = if *unordered {
        Way::Unordered
    } else {
        match super::super::Host::fed_bytes(resource, desc) {
            Ok((at, len)) => {
                Ways::add(Way::Bytes);
                return bytes_words(
                    &Record {
                        i,
                        generation,
                        carried: [0; 5],
                    },
                    at,
                    len,
                );
            }
            Err(super::super::Host::NotFed::Typed) => Way::Typed,
            Err(super::super::Host::NotFed::Outside) => Way::Outside,
        }
    };
    Ways::add(way);

    let Some(heap) = heap() else { return [0; 5] };
    with_mine(|m| {
        m.begin();
        if !within(&m.heap, range.0, range.1) {
            return [0; 5];
        }
        let Ok((framed, position)) = m.frame(heap, view.clone(), range) else {
            return [0; 5];
        };
        count(N::Carried);
        let r = Record {
            i,
            generation,
            carried: [0; 5],
        };
        carried_words(
            &r,
            &Carried {
                index: framed.index,
                slot: framed.slot,
                serial: m.set.serial,
                position,
            },
        )
    })
}

pub(in crate::Graphics::Resources::Descriptor::Stage) struct Mine {
    pub(in crate::Graphics::Resources::Descriptor::Stage) slots: Vec<u32>,
    pub(in crate::Graphics::Resources::Descriptor::Stage) set: Arc<FrameSet>,
    pub(in crate::Graphics::Resources::Descriptor::Stage) framed_in: u64,
    pub(in crate::Graphics::Resources::Descriptor::Stage) fallback: Map<Arc<Framed>>,
    pub(in crate::Graphics::Resources::Descriptor::Stage) made: usize,
    pub(in crate::Graphics::Resources::Descriptor::Stage) heap: Vec<(u64, u64)>,
    pub(in crate::Graphics::Resources::Descriptor::Stage) heap_told: u64,
}

pub(in crate::Graphics::Resources::Descriptor::Stage) static MINES: Mutex<Vec<Arc<Mutex<Mine>>>> =
    Mutex::new(Vec::new());

#[inline]
pub(in crate::Graphics::Resources::Descriptor::Stage) fn with_mine<R>(
    f: impl FnOnce(&mut Mine) -> R,
) -> R {
    MINE.with(|m| f(&mut m.lock().unwrap_or_else(|e| e.into_inner())))
}
