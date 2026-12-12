use super::*;

pub(in crate::Graphics::MemoryManagement::HeapFeed) fn lie_line(frames: f64) {
    let c = LIE
        .each_ref()
        .map(|c| c.swap(0, Ordering::Relaxed) as f64 / frames);
    if c[0] == 0.0 {
        return;
    }
    tracing::info!(
        "the fed graphics heap's copies by where they lie, per frame: {:.1} sends of {:.1} copies; sorted by where they go in their send, each against the furthest byte those before it reach: {:.1} begin          before it, {:.1} at it ({:.1} of them with their upload pieces touching too), {:.1} within {LIE_NEAR} bytes          behind it ({:.0} bytes between), {:.1} within {LIE_CLOSE} ({:.1} KB between), {:.1} further; the first of          each send and those further make {:.1} blocks",
        c[0],
        c[1],
        c[2],
        c[3],
        c[4],
        c[5],
        c[6],
        c[7],
        c[8] / 1e3,
        c[9],
        c[0] + c[9],
    );
}

pub(crate) fn queued() -> bool {
    QUEUED.load(Ordering::Acquire)
}

pub(crate) fn take_queued(number: u64) -> Option<(Vec<CopyUp>, Vec<ID3D12Resource>)> {
    let (queued, buffer) = {
        let mut feed = feed();
        QUEUED.store(false, Ordering::Release);
        let queued = std::mem::take(&mut feed.queued);
        for q in &queued {
            feed.staging.taken(q.arena, number);
        }
        let heap = feed.heap.as_ref()?;
        (queued, heap.shadow.buffer.clone())
    };
    if queued.is_empty() {
        return None;
    }
    if crate::Graphics::CardZones::times() {
        lie(&queued);
    }
    let mut copies = Vec::with_capacity(queued.len());
    let mut to_retire = Vec::new();
    if feed_merge() && queued.len() > 1 {
        // feed merge: the copies as pieces that write no byte twice,
        // joined where they touch in the card buffer and the upload buffer.
        for (from, offset, at, len) in merge_plan(&queued) {
            copies.push(CopyUp {
                class: CopyClass::Heap,
                to: buffer.clone(),
                from: queued[from].buffer.clone(),
                offset,
                at,
                len,
            });
        }
        for q in queued {
            if q.arena.is_none() {
                to_retire.push(q.buffer);
            }
        }
        return Some((copies, to_retire));
    }
    for q in queued {
        copies.push(CopyUp {
            class: CopyClass::Heap,
            to: buffer.clone(),
            from: q.buffer.clone(),
            offset: q.offset,
            at: q.at,
            len: q.len,
        });
        if q.arena.is_none() {
            to_retire.push(q.buffer);
        }
    }
    Some((copies, to_retire))
}

pub(in crate::Graphics::MemoryManagement::HeapFeed) fn feed_merge() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = !Err::<String, std::env::VarError>(std::env::VarError::NotPresent).is_ok_and(|v| {
            matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no")
        });
        tracing::info!(on, "perf switch: feed merge (fed heap copies sent as disjoint pieces)");
        on
    })
}

/// Copies `queued`, in the order queued, as pieces apart, sorted by place in
/// the card buffer: (index of the copy the bytes come from, source offset,
/// destination offset, length). A sweep over the copies by place with the
/// copies over the place in a heap by their order queued (the latest on
/// top); a piece ends where its copy ends or the next copy begins.
pub(in crate::Graphics::MemoryManagement::HeapFeed) fn merge_plan(queued: &[Queued]) -> Vec<(usize, u64, u64, u64)> {
    use std::collections::BinaryHeap;
    use windows::core::Interface;
    let n = queued.len();
    let mut pieces: Vec<(usize, u64, u64, u64)> = Vec::with_capacity(n);
    let mut order: Vec<u32> = (0..n as u32).filter(|&i| queued[i as usize].len > 0).collect();
    order.sort_unstable_by_key(|&i| (queued[i as usize].at, i));
    // (order queued, end)
    let mut over: BinaryHeap<(u32, u64)> = BinaryHeap::new();
    let mut k = 0usize;
    let mut pos = 0u64;
    loop {
        if over.is_empty() {
            let Some(&i) = order.get(k) else { break };
            pos = queued[i as usize].at;
        }
        while let Some(&i) = order.get(k) {
            let q = &queued[i as usize];
            if q.at > pos {
                break;
            }
            over.push((i, q.at + q.len));
            k += 1;
        }
        while let Some(&(_, end)) = over.peek() {
            if end > pos {
                break;
            }
            over.pop();
        }
        let Some(&(i, end)) = over.peek() else { continue };
        let next = order.get(k).map_or(u64::MAX, |&j| queued[j as usize].at);
        let stop = end.min(next);
        let q = &queued[i as usize];
        let offset = q.offset + (pos - q.at);
        let len = stop - pos;
        match pieces.last_mut() {
            Some(last)
                if last.2 + last.3 == pos
                    && last.1 + last.3 == offset
                    && queued[last.0].buffer.as_raw() == q.buffer.as_raw() =>
            {
                last.3 += len;
            }
            _ => pieces.push((i as usize, offset, pos, len)),
        }
        pos = stop;
    }
    pieces
}

#[allow(dead_code)]
pub(crate) fn send(host: &crate::Graphics::Host::Host, number: u64) {
    let Some((copies, to_retire)) = take_queued(number) else {
        return;
    };
    host.copy_send(number, &copies);
    for buf in to_retire {
        crate::Graphics::Host::retire(buf);
    }
}
