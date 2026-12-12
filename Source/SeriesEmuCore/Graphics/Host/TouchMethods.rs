use super::*;

impl Touch {
    pub(in crate::Graphics::Host) fn of(runs: &[&HostList], card: Option<&CardPlan>, noted: &PreludeNotes, from: u64) -> Touch {
        use std::sync::Arc;
        let mut t = Touch {
            from,
            ..Touch::default()
        };
        let add = |to: &mut FastMap<usize, Vec<(usize, usize)>>,
                   shadow: usize,
                   from: usize,
                   end: usize| {
            to.entry(shadow).or_default().push((from, end));
        };
        for list in runs {
            for (&key, n) in list.named.lock().unwrap_or_else(|e| e.into_inner()).iter() {
                t.textures
                    .entry(key)
                    .or_insert(TexUse {
                        write: false,
                        bracket: false,
                    })
                    .write |= n.write;
            }
            {
                let deferred = list.deferred();
                for step in &deferred.copies {
                    match step {
                        Step::Refresh(shadow, address, len, _)
                        | Step::Exact(shadow, address, len, _) => add(
                            &mut t.reads,
                            Arc::as_ptr(shadow) as usize,
                            *address,
                            *address + *len,
                        ),
                        Step::GpuWrite(shadow, address, len) => add(
                            &mut t.writes,
                            Arc::as_ptr(shadow) as usize,
                            *address,
                            *address + *len,
                        ),
                        _ => {}
                    }
                }
                for &key in deferred.copies_held.keys() {
                    t.held.insert(key);
                }
            }
            for (shadow, address, len) in list
                .card_declared
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
            {
                add(
                    &mut t.writes,
                    Arc::as_ptr(shadow) as usize,
                    *address,
                    *address + *len,
                );
            }
            for (shadow, address, len, from) in list
                .card_closed
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
            {
                add(
                    &mut t.writes,
                    Arc::as_ptr(shadow) as usize,
                    *address,
                    *address + *len,
                );
                add(
                    &mut t.steps,
                    Arc::as_ptr(from) as usize,
                    *address,
                    *address + *len,
                );
            }
            for &(shadow, from, end) in list
                .card_reads
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
            {
                add(&mut t.steps, shadow, from, end);
            }
        }

        for &key in &noted.moves {
            t.textures
                .entry(key)
                .or_insert(TexUse {
                    write: false,
                    bracket: false,
                })
                .bracket = true;
        }
        t.fills.extend(noted.read.iter().copied());
        if let Some(plan) = card {
            t.card
                .extend(plan.ranges.iter().map(|r| Arc::as_ptr(&r.shadow) as usize));
        }
        for ranges in t
            .reads
            .values_mut()
            .chain(t.writes.values_mut())
            .chain(t.steps.values_mut())
        {
            *ranges = crate::Graphics::Shadow::joined(std::mem::take(ranges));
        }
        t
    }

    pub(in crate::Graphics::Host) fn names(&self, shadow: usize) -> bool {
        self.held.contains(&shadow)
            || self.reads.contains_key(&shadow)
            || self.writes.contains_key(&shadow)
            || self.steps.contains_key(&shadow)
            || self.card.contains(&shadow)
            || self.fills.contains(&shadow)
    }
}

#[derive(Default)]
pub(in crate::Graphics::Host) struct Shared {
    pub(in crate::Graphics::Host) order: bool,

    pub(in crate::Graphics::Host) textures: bool,
    pub(in crate::Graphics::Host) ranges: bool,

    pub(in crate::Graphics::Host) held: bool,
}

pub(in crate::Graphics::Host) fn meet(a: &Touch, b: &Touch) -> Shared {
    let mut s = Shared::default();
    for (k, u) in &a.textures {
        let Some(v) = b.textures.get(k) else { continue };
        if u.write || v.write {
            s.order = true;
            s.textures = true;
        } else if u.bracket || v.bracket {
            s.order = true;
        }
    }
    for (x, y) in [(a, b), (b, a)] {
        for (k, w) in &x.writes {
            if y.reads.get(k).is_some_and(|r| ranges_meet(r, w))
                || y.writes.get(k).is_some_and(|r| ranges_meet(r, w))
            {
                s.order = true;
                s.ranges = true;
            }
            if y.steps.get(k).is_some_and(|r| ranges_meet(r, w))
                || y.card.contains(k)
                || y.fills.contains(k)
            {
                s.order = true;
            }
        }
        if x.fills.iter().any(|k| y.card.contains(k)) {
            s.order = true;
        }
    }
    if !a.card.is_empty() && !b.card.is_empty() {
        s.order = true;
    }
    s.held = a.held.iter().any(|k| b.names(*k)) || b.held.iter().any(|k| a.names(*k));
    s
}

pub(in crate::Graphics::Host) fn untold(t: &Touch, newest: &Touch) -> u32 {
    t.textures
        .iter()
        .filter(|(k, u)| u.bracket && !u.write && !newest.textures.contains_key(*k))
        .count() as u32
}

pub(in crate::Graphics::Host) fn bracketed(t: &Touch, f: &Touch, floor: u64) -> u32 {
    let into = floor > f.from;
    f.textures
        .iter()
        .filter(|(k, u)| u.bracket && (into || !u.write) && !t.textures.contains_key(*k))
        .count() as u32
}

pub(in crate::Graphics::Host) fn across(
    queue: usize,
    t: &Touch,
    flights: &[(u64, Option<&Touch>)],
    waited: u64,
    floor: u64,
) -> (u64, Option<(u64, [u32; 2])>) {
    let mut shared = 0;
    let mut pairs = [0u64; 3];
    let (mut latest, mut found) = (0, [0u32; 2]);
    for &(fence, other) in flights {
        let Some(other) = other else {
            shared = fence;
            continue;
        };
        let s = meet(t, other);
        if s.order {
            shared = fence;
        }
        for (n, on) in pairs.iter_mut().zip([s.textures, s.ranges, s.held]) {
            *n += u64::from(on);
        }
        if fence > waited {
            let n = bracketed(t, other, floor);
            if n > 0 {
                latest = fence;
                found[1] += n;
            }
        }
    }
    crate::Graphics::Queues::unordered(queue, pairs);
    if let Some(&(fence, Some(newest))) = flights.last()
        && fence > waited
    {
        let n = untold(t, newest);
        if n > 0 {
            latest = fence;
            found[0] = n;
        }
    }
    (shared, (latest > 0).then_some((latest, found)))
}

pub(in crate::Graphics::Host) fn ranges_meet(ranges: &[(usize, usize)], other: &[(usize, usize)]) -> bool {
    other.iter().any(|&(from, to)| touches(ranges, from, to))
}

#[allow(clippy::large_enum_variant)]
pub(in crate::Graphics::Host) enum Late {
    Run(Flight),

    Write(usize, crate::Graphics::Queue::Written, usize, u64),

    Signal(usize, u64),
}

pub(in crate::Graphics::Host) struct Line {
    pub(in crate::Graphics::Host) line: Vec<Late>,

    pub(in crate::Graphics::Host) written: Vec<(usize, usize)>,

    pub(in crate::Graphics::Host) by_copy: Vec<(usize, usize, usize)>,

    pub(in crate::Graphics::Host) lists: usize,

    pub(in crate::Graphics::Host) settling: bool,

    pub(in crate::Graphics::Host) poke: bool,

    pub(in crate::Graphics::Host) landed: Vec<(
        std::time::Instant,
        Vec<crate::Graphics::List::Detached>,
        Vec<usize>,
    )>,

    pub(in crate::Graphics::Host) in_hand: Vec<(usize, crate::Graphics::Queue::Written, usize)>,
}

// SAFETY: D3D12 objects (free-threaded) and host lists nothing records

unsafe impl Send for Line {}

pub(in crate::Graphics::Host) static LINE: Mutex<Line> = Mutex::new(Line {
    line: Vec::new(),
    written: Vec::new(),
    by_copy: Vec::new(),
    lists: 0,
    settling: false,
    poke: false,
    landed: Vec::new(),
    in_hand: Vec::new(),
});

pub(in crate::Graphics::Host) static LINE_MOVED: std::sync::Condvar = std::sync::Condvar::new();

pub(in crate::Graphics::Host) fn line() -> std::sync::MutexGuard<'static, Line> {
    LINE.lock().unwrap_or_else(|e| e.into_inner())
}

pub(in crate::Graphics::Host) const WHY_SYNC: usize = 2;

pub(in crate::Graphics::Host) const WHY_VALUE: usize = 4;

pub(in crate::Graphics::Host) const WHY_STALE: usize = 5;

pub(in crate::Graphics::Host) const WHY_READ: usize = 6;

pub(in crate::Graphics::Host) const WHY_RUN: usize = 7;

pub(in crate::Graphics::Host) const WHY_MOST: usize = 8;

pub(in crate::Graphics::Host) const WHY_FENCE: usize = 10;

pub(in crate::Graphics::Host) static LATE_STATS: [std::sync::atomic::AtomicU64; 18] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 18];

pub(in crate::Graphics::Host) static LATE_WAITED: [std::sync::atomic::AtomicU64; 11] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 11];

#[allow(clippy::type_complexity)]
pub(in crate::Graphics::Host) static IN_AIR: std::sync::RwLock<(Vec<(usize, usize)>, Vec<(usize, usize, usize)>)> =
    std::sync::RwLock::new((Vec::new(), Vec::new()));

pub(in crate::Graphics::Host) fn in_air_changed(written: &[(usize, usize)], by_copy: &[(usize, usize, usize)]) {
    let mut now = IN_AIR.write().unwrap_or_else(|e| e.into_inner());
    now.0.clear();
    now.0.extend_from_slice(written);
    now.1.clear();
    now.1.extend_from_slice(by_copy);
}

pub(crate) fn flights_write(from: usize, to: usize) -> bool {
    touches(
        &IN_AIR.read().unwrap_or_else(|e| e.into_inner()).0,
        from,
        to,
    )
}

pub(crate) fn flights_write_only(
    copy: &crate::Graphics::Shadow::Shadow,
    from: usize,
    to: usize,
) -> bool {
    let owner = copy as *const crate::Graphics::Shadow::Shadow as usize;
    let now = IN_AIR.read().unwrap_or_else(|e| e.into_inner());
    now.1
        .iter()
        .filter(|&&(_, a, b)| a < to && from < b)
        .all(|&(o, _, _)| o == owner)
}

pub(crate) fn fill_late() -> bool {
    late()
}

pub(in crate::Graphics::Host) static FILL_LATE: [std::sync::atomic::AtomicU64; 6] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 6];

pub(crate) fn copy_late() -> bool {
    late()
}

pub(crate) fn refresh_late() -> bool {
    late()
}

pub(in crate::Graphics::Host) struct CardCopy {
    pub(in crate::Graphics::Host) src: std::sync::Arc<crate::Graphics::Shadow::Shadow>,
    pub(in crate::Graphics::Host) from: u64,
    pub(in crate::Graphics::Host) dst: std::sync::Arc<crate::Graphics::Shadow::Shadow>,
    pub(in crate::Graphics::Host) to: u64,
    pub(in crate::Graphics::Host) len: u64,
}

pub(in crate::Graphics::Host) enum Planned {
    Copy(
        std::sync::Arc<crate::Graphics::Shadow::Shadow>,
        std::sync::Arc<crate::Graphics::Shadow::Shadow>,
        usize,
        usize,
        Vec<(std::sync::Arc<crate::Graphics::Shadow::Shadow>, usize, usize)>,
    ),

    Refresh(Vec<(std::sync::Arc<crate::Graphics::Shadow::Shadow>, usize, usize)>),

    Fill(
        std::sync::Arc<crate::Graphics::Shadow::Shadow>,
        ID3D12Resource,
        u64,
        u64,
        usize,
        usize,
        usize,
    ),

    Wait(usize, usize, usize),
}

pub(in crate::Graphics::Host) fn planned(step: &Step) -> bool {
    PLANNED.with(|p| {
        let p = p.borrow();
        !p.is_empty() && p.contains_key(&(step as *const Step as usize))
    })
}

pub(in crate::Graphics::Host) static CARD_ORDER: [std::sync::atomic::AtomicU64; 10] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 10];

pub(in crate::Graphics::Host) static RECHECK: [std::sync::atomic::AtomicU64; 9] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 9];
