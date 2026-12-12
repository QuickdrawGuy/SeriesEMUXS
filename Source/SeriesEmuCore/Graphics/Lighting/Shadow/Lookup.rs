use super::*;

#[track_caller]
pub(in crate::Graphics::Lighting::Shadow) fn lookup(address: u64, len: u64, end: u64) -> Option<Arc<Shadow>> {
    let mut upload: Option<crate::Graphics::Staging::Made> = None;
    'ask: loop {
        let (key, seen, plan) = {
            let map = buffers();
            let Some((key, from, until)) = holding_span(&map, address, end) else {
                return missed(map, address, end, len);
            };
            let entry = &map.map[&key];
            if let Some(shadow) = &entry.shadow {
                if entry.object.is_none() && shadow.fed {
                    keep(Kept {
                        opened: OPENED.load(Ordering::Acquire),
                        from,
                        until,
                        end: entry.end,
                        copy: std::rc::Rc::new(shadow.clone()),
                    });
                }
                match &entry.object {
                    Some(object) if object.in_class() => return Some(shadow.clone()),

                    Some(_) if shadow.uploaded.is_some() => {}
                    _ => {
                        note_small(shadow);
                        return Some(shadow.clone());
                    }
                }
            }
            let bytes = entry.end - key.0;
            let plan = match &entry.object {
                Some(object) if object.in_class() => Plan::Uploaded(object.clone()),
                _ if crate::Graphics::Regions::owned(key.0 as usize, bytes as usize) => Plan::Owned,

                _ if crate::Graphics::Regions::in_graphics_heap(
                    key.0 as usize,
                    (key.0 + bytes) as usize,
                ) && crate::Graphics::HeapFeed::feeding(key.0, bytes) =>
                {
                    let heap = if crate::Graphics::HeapFeed::on() && !crate::Graphics::HeapFeed::made() {
                        heap_buffer(&map, key)
                    } else {
                        None
                    };
                    let (from, to) = heap.unwrap_or((key.0, key.0 + bytes));
                    Plan::Fed(from, to)
                }
                _ => Plan::Mirrored,
            };
            (key, Seen::of(entry), plan)
        };
        let bytes = seen.end - key.0;
        // one maker: one maker per copy. A thread that plans a copy
        // another thread is making waits for that making to end and asks
        // again; the maker holds `_maker` until its copy is stored or lost
        // (the end of this pass of 'ask). The fed heap has a lock of its own.
        let _maker = if matches!(plan, Plan::Fed(..)) {
            None
        } else {
            let object = seen.object.as_ref().map_or(0, |o| Arc::as_ptr(o) as usize);
            match crate::Graphics::OneMaker::turn(key.0, seen.end, object, seen.in_class) {
                crate::Graphics::OneMaker::Turn::Make(guard) => guard,
                crate::Graphics::OneMaker::Turn::Waited => continue 'ask,
            }
        };

        let copy = match plan {
            Plan::Uploaded(object) => Arc::new(Shadow::uploaded_copy(object)?),
            Plan::Owned => Arc::new(Shadow::owned_copy(key.0, bytes, false)?),
            Plan::Fed(from, to) => match fed_for(key.0, bytes, from, to) {
                Some(fed) => fed,
                None => Arc::new(mirrored(key.0, bytes)?),
            },
            Plan::Mirrored => Arc::new(mirrored(key.0, bytes)?),
        };

        let mut no_memory = false;

        loop {
            let mut map = buffers_mut();
            let entry = match holding(&map, address, end) {
                Some(k) if k == key => map.get_mut(&key).filter(|e| seen.holds(e)),
                _ => None,
            };
            let Some(entry) = entry else {
                drop(map);
                lost(copy);
                continue 'ask;
            };

            let stale =
                !seen.in_class && entry.shadow.as_ref().is_some_and(|s| s.uploaded.is_some());
            if !stale && let Some(shadow) = &entry.shadow {
                let shadow = shadow.clone();
                drop(map);
                lost(copy);
                note_small(&shadow);
                return Some(shadow);
            }

            let first = copy.uploaded.is_some() || (entry.taken && entry.upload && copy.taken);
            let sends = if first && !no_memory {
                match first_sends(copy.len, &mut upload) {
                    Ok(sends) => Some(sends),
                    Err(want) => {
                        drop(map);
                        drop(upload.take());
                        match want.make() {
                            Some(made) => upload = Some(made),
                            None => no_memory = true,
                        }
                        continue;
                    }
                }
            } else {
                None
            };
            if let Some(object) = &copy.uploaded {
                object.first_use();
            }
            if let Some(rb) = &copy.readback {
                rb.copy_made(&copy);
            }
            if first && copy.uploaded.is_none() {
                entry.upload = false;
            }
            let old = if stale { entry.shadow.take() } else { None };
            if old.is_some() {
                crate::Graphics::Descriptor::Stage::changed(key.0, entry.end);
            }
            entry.shadow = Some(copy.clone());
            drop(map);
            match sends {
                Some((sends, piece)) => owned_upload_held(sends, piece, &copy, Upload::First),
                None if first => no_upload(&copy),
                None => {}
            }
            if let Some(old) = old {
                crate::Graphics::Host::retire(old);
            }
            if copy.card.is_some() {
                CARDED
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(Arc::downgrade(&copy));
            }
            note_small(&copy);
            return Some(copy);
        }
    }
}

pub(in crate::Graphics::Lighting::Shadow) fn lost(copy: Arc<Shadow>) {
    drop(copy);
}

pub(in crate::Graphics::Lighting::Shadow) fn fed_for(start: u64, len: u64, from: u64, to: u64) -> Option<Arc<Shadow>> {
    static MAKING: Mutex<()> = Mutex::new(());
    let making = MAKING.lock().unwrap_or_else(|e| e.into_inner());
    if !crate::Graphics::HeapFeed::feeding(start, len) {
        return None;
    }
    if let Some(fed) = crate::Graphics::HeapFeed::holding(start, len) {
        return Some(fed);
    }
    if crate::Graphics::HeapFeed::made() {
        crate::Graphics::HeapFeed::beside(start, len);
        return None;
    }
    let fed = Shadow::fed_copy(from, to - from).map(Arc::new);
    if let Some(fed) = &fed
        && crate::Graphics::HeapFeed::fill(fed)
    {
        return Some(fed.clone());
    }
    let filled = crate::Graphics::HeapFeed::holding(start, len);
    if filled.is_none() {
        crate::Graphics::HeapFeed::refused(
            start,
            len,
            "its card buffer, or upload memory for its first fill, could not be made",
        );
    }

    drop(making);
    drop(fed);
    filled
}

pub(in crate::Graphics::Lighting::Shadow) fn mirrored(start: u64, len: u64) -> Option<Shadow> {
    let size = len.next_multiple_of(1 << 16);
    let (buffer, data) = host()?.shared_buffer(crate::Graphics::HostMemory::Pool::Copies, size)?;
    crate::Graphics::Host::name(&buffer, || format!("title buffer {start:#x}+{len:#x}"));
    let (buffer, card) = match card_for(size) {
        Some(on_card) => {
            crate::Graphics::Host::name(&on_card, || {
                format!("title buffer {start:#x}+{len:#x} on the card")
            });
            tracing::debug!(
                start = format_args!("{start:#x}"),
                len,
                "host copy: a buffer's is in the card's memory"
            );
            let card = Card {
                staging: buffer,
                before: Mutex::default(),
                dirty: Mutex::default(),
                sent: Mutex::default(),
                size,
            };
            (on_card, Some(card))
        }
        None => (buffer, None),
    };
    // SAFETY: a live buffer.
    let gpu = unsafe { buffer.GetGPUVirtualAddress() };
    if len >= 16 << 20 {
        tracing::debug!(
            start = format_args!("{start:#x}"),
            len,
            "host copy: a large buffer's made"
        );
    } else {
        tracing::trace!(
            start = format_args!("{start:#x}"),
            len,
            "host copy: a buffer's made"
        );
    }
    let mut shadow = Shadow::new(buffer, data, gpu, start, len);

    if card.is_none() && size < CARD_LEAST {
        SMALL[0].fetch_add(1, Ordering::Relaxed);
    }
    shadow.card = card;
    Some(shadow)
}

#[track_caller]
pub(in crate::Graphics::Lighting::Shadow) fn missed<M: std::ops::Deref<Target = Buffers>>(
    map: M,
    address: u64,
    end: u64,
    len: u64,
) -> Option<Arc<Shadow>> {
    drop(map);

    if address < NULL_PAGE {
        NULL_ASKS.fetch_add(1, Ordering::Relaxed);
        return None;
    }
    loose(address, end, len <= 1)
}

pub(in crate::Graphics::Lighting::Shadow) const WINDOW: u64 = 4 << 20;

pub(in crate::Graphics::Lighting::Shadow) fn window_of(address: u64, end: u64, grid: u64) -> (u64, u64) {
    let start = address & !(grid - 1);
    (start, end.next_multiple_of(grid) - start)
}

#[allow(dead_code)]
pub(in crate::Graphics::Lighting::Shadow) fn cover(windows: impl Iterator<Item = (u64, u64)>) -> u64 {
    let (mut covered, mut reached) = (0, 0);
    for (start, bytes) in windows {
        let end = start + bytes;
        if end > reached {
            covered += end - start.max(reached);
            reached = end;
        }
    }
    covered
}

pub(in crate::Graphics::Lighting::Shadow) static LOOSE: Mutex<BTreeMap<(u64, u64), Arc<Shadow>>> = Mutex::new(BTreeMap::new());

#[track_caller]
pub(in crate::Graphics::Lighting::Shadow) fn loose(address: u64, end: u64, unsized_ask: bool) -> Option<Arc<Shadow>> {
    let mut map = LOOSE.lock().unwrap_or_else(|e| e.into_inner());
    let (mut start, mut len) = window_of(address, end, WINDOW);

    if start < NULL_PAGE {
        drop(map);
        NULL_ASKS.fetch_add(1, Ordering::Relaxed);
        return None;
    }

    let note = |shadow: &Shadow| {
        crate::Graphics::Host::note_used(&shadow.used);
        shadow.asked[0].fetch_min(address, Ordering::Relaxed);
        shadow.asked[1].fetch_max(end, Ordering::Relaxed);
        if unsized_ask {
            shadow.unsized_asks.fetch_add(1, Ordering::Relaxed);
        }
    };
    if let Some(shadow) = map.get(&(start, len)) {
        note(shadow);
        return Some(shadow.clone());
    }

    if crate::Graphics::Regions::owned(start as usize, len as usize) {
        crate::Graphics::Regions::refused(
            crate::Graphics::Regions::Refused::Window,
            address as usize,
            (end - address) as usize,
        );
        let shadow = Arc::new(Shadow::owned_copy(start, len, true)?);
        note(&shadow);
        map.insert((start, len), shadow.clone());
        crate::Graphics::Descriptor::Stage::changed(start, start + len);
        return Some(shadow);
    }

    let mut over_taken = false;
    if crate::Graphics::Regions::touches_taken(start as usize, len as usize) {
        if let Some((clamped_start, clamped_end)) = crate::Graphics::Regions::clamp_outside_taken(
            address as usize,
            end as usize,
            start as usize,
            (start + len) as usize,
        ) {
            start = clamped_start as u64;
            len = (clamped_end - clamped_start) as u64;
            if let Some(shadow) = map.get(&(start, len)) {
                note(shadow);
                return Some(shadow.clone());
            }
        } else {
            over_taken = true;
            crate::Graphics::Regions::window_over_taken(
                address as usize,
                (end - address) as usize,
                start as usize,
                len as usize,
                std::panic::Location::caller(),
            );
        }
    }

    if let Some(placed) = crate::Graphics::Uma::place_window(&host()?.device, start, len) {
        crate::Graphics::Host::name(&placed.buffer, || {
            format!("uma title memory {start:#x}+{len:#x}")
        });
        let mut shadow = Shadow::new(placed.buffer, start as *mut u8, placed.gpu, start, len);
        *shadow.watched.get_mut() = NOT_WATCHED;
        shadow.owned = true;
        shadow.window = true;
        shadow.skip_taken = !over_taken;
        shadow.uma = Some((placed.heap, placed.aligned_bytes, placed.dedicated));
        let shadow = Arc::new(shadow);
        note(&shadow);
        map.insert((start, len), shadow.clone());
        crate::Graphics::Descriptor::Stage::changed(start, start + len);
        return Some(shadow);
    }

    let mapped = window_mapped_for(len);
    let is_mapped = mapped.is_some();
    let (buffer, data) = match mapped {
        Some(made) => made,
        None => host()?.shared_buffer(crate::Graphics::HostMemory::Pool::Copies, len)?,
    };
    crate::Graphics::Host::name(&buffer, || format!("title memory {start:#x}+{len:#x}"));
    // SAFETY: a live buffer.
    let gpu = unsafe { buffer.GetGPUVirtualAddress() };
    tracing::trace!(
        start = format_args!("{start:#x}"),
        len,
        "host copy: of loose memory, made"
    );
    let mut shadow = Shadow::new(buffer, data, gpu, start, len);
    shadow.window = true;
    shadow.mapped = is_mapped;
    shadow.skip_taken = !over_taken;
    let shadow = Arc::new(shadow);
    note(&shadow);
    map.insert((start, len), shadow.clone());
    crate::Graphics::Descriptor::Stage::changed(start, start + len);
    Some(shadow)
}

pub(crate) fn near(va: u64) -> String {
    let mut all: Vec<(u64, u64, u64)> = buffers()
        .values()
        .filter_map(|e| e.shadow.as_deref().map(|s| (s.gpu, s.start, s.len)))
        .collect();
    all.extend(
        LOOSE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .map(|s| (s.gpu, s.start, s.len)),
    );
    let below = all.iter().filter(|c| c.0 <= va).max();
    let above = all.iter().filter(|c| c.0 > va).min();
    let mut text = match below {
        Some(&(gpu, start, len)) => format!(
            "; the nearest title memory copy below it: {start:#x}+{len:#x} at host {gpu:#x}, offset {:#x}",
            va - gpu
        ),
        None => "; no title memory copy below it".into(),
    };
    if let Some(&(gpu, start, len)) = above {
        text.push_str(&format!(
            "; the nearest above: {start:#x}+{len:#x} at host {gpu:#x} ({} copies in all)",
            all.len()
        ));
    }
    text
}
