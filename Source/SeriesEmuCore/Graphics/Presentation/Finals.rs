use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, RwLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Class {
    Streamed = 0,

    WcHeap = 1,
}


pub(crate) struct Final {
    pub(crate) start: usize,
    pub(crate) end: usize,

    pub(crate) generation: u64,
    pub(crate) class: Class,

    pub(crate) origin: usize,


}

static FINALS: RwLock<BTreeMap<usize, Arc<Final>>> = RwLock::new(BTreeMap::new());

static SPAN: [AtomicUsize; 2] = [AtomicUsize::new(usize::MAX), AtomicUsize::new(0)];
static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn finals() -> std::sync::RwLockReadGuard<'static, BTreeMap<usize, Arc<Final>>> {
    FINALS.read().unwrap_or_else(|e| e.into_inner())
}

fn finals_mut() -> std::sync::RwLockWriteGuard<'static, BTreeMap<usize, Arc<Final>>> {
    FINALS.write().unwrap_or_else(|e| e.into_inner())
}

#[inline]
pub(crate) fn touches(from: usize, to: usize) -> bool {
    from < to && from < SPAN[1].load(Relaxed) && to > SPAN[0].load(Relaxed)
}

fn overlapping(map: &BTreeMap<usize, Arc<Final>>, from: usize, to: usize) -> Vec<Arc<Final>> {
    let mut v: Vec<Arc<Final>> = map
        .range(..to)
        .rev()
        .take_while(|(_, f)| f.end > from)
        .map(|(_, f)| f.clone())
        .collect();
    v.reverse();
    v
}

pub(crate) fn in_class(class: Class, at: usize) -> bool {
    touches(at, at + 1)
        && overlapping(&finals(), at, at + 1)
            .iter()
            .any(|f| f.class == class)
}


#[derive(Clone, Copy)]
#[repr(u8)]
pub(crate) enum Ended {
    #[allow(dead_code)]
    Replaced,

    Released,

    ReleasedInMap,

    CopiedBack,

    Written,

    LockOpened,

    BufferReleased,

    Allocated,
}


fn end_in(map: &mut BTreeMap<usize, Arc<Final>>, from: usize, to: usize, why: Ended) {
    let gone = overlapping(map, from, to);
    for f in &gone {
        map.remove(&f.start);
    }
    gone_for(&gone, why);
}

fn gone_for(gone: &[Arc<Final>], why: Ended) {
    let _ = (gone, why);
}

pub(crate) fn end(from: usize, to: usize, why: Ended) {
    if !touches(from, to) {
        return;
    }
    let over = overlapping(&finals(), from, to);
    if over.is_empty() {
        return;
    }

    drop(over);
    end_in(&mut finals_mut(), from, to, why);
}

pub(crate) fn end_origin(class: Class, origin: usize, why: Ended) {
    if !touches(origin, usize::MAX) {
        return;
    }
    let mine = |map: &BTreeMap<usize, Arc<Final>>| -> Vec<usize> {
        map.range(origin..)
            .take_while(|(_, f)| f.class == class && f.origin == origin)
            .map(|(&start, _)| start)
            .collect()
    };
    if mine(&*finals()).is_empty() {
        return;
    }
    let mut map = finals_mut();
    let starts = mine(&*map);
    let gone: Vec<Arc<Final>> = starts.iter().filter_map(|s| map.remove(s)).collect();
    drop(map);
    gone_for(&gone, why);
}

pub(crate) fn make(
    class: Class,
    start: usize,
    end: usize,
    origin: usize,
    how: &'static str,
) -> u64 {
    let generation = GENERATION.fetch_add(1, Relaxed);
    let mut map = finals_mut();
    end_in(&mut map, start, end, Ended::Replaced);
    let _ = how;
    map.insert(
        start,
        Arc::new(Final {
            start,
            end,
            generation,
            class,
            origin,
        }),
    );
    SPAN[0].fetch_min(start, Relaxed);
    SPAN[1].fetch_max(end, Relaxed);
    generation
}

pub(crate) fn written(at: usize, len: usize, copy_back: bool) {
    if len == 0 {
        return;
    }
    let why = if copy_back {
        Ended::CopiedBack
    } else {
        Ended::Written
    };
    let to = at.saturating_add(len);
    end(at, to, why);
    if let Some(bound) = crate::Graphics::Streamed::alias(at) {
        end(bound, bound.saturating_add(len), why);
    }
}

pub(crate) fn remapped(at: usize, len: usize) {
    let _ = (at, len);
}

#[derive(Default)]
pub(crate) struct Held(Mutex<BTreeMap<usize, (u64, Vec<(usize, usize)>)>>);

impl Held {
    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<usize, (u64, Vec<(usize, usize)>)>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn mark(&self, f: &Final, a: usize, b: usize) {
        let mut held = self.lock();
        let entry = held
            .entry(f.start)
            .or_insert_with(|| (f.generation, Vec::new()));
        if entry.0 != f.generation {
            return;
        }
        let parts = &mut entry.1;
        parts.push((a, b));
        parts.sort_unstable();
        let mut joined: Vec<(usize, usize)> = Vec::with_capacity(parts.len());
        for &(x, y) in parts.iter() {
            match joined.last_mut() {
                Some(last) if x <= last.1 => last.1 = last.1.max(y),
                _ => joined.push((x, y)),
            }
        }
        *parts = joined;
    }

}

fn missing(parts: &[(usize, usize)], a: usize, b: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut at = a;
    for &(x, y) in parts {
        if y <= at {
            continue;
        }
        if x >= b {
            break;
        }
        if x > at {
            out.push((at, x));
        }
        at = at.max(y);
        if at >= b {
            break;
        }
    }
    if at < b {
        out.push((at, b));
    }
    out
}

#[derive(Clone, Copy)]
pub(crate) enum Path {
    Refresh,

    BySize,
}

pub(crate) fn refresh(
    held: &Held,
    from: usize,
    to: usize,
    path: Path,
    mut copy: impl FnMut(usize, usize) -> usize,
) -> Option<(Vec<(usize, usize)>, usize)> {
    if !touches(from, to) {
        return None;
    }
    let finals = overlapping(&finals(), from, to);
    if finals.is_empty() {
        return None;
    }
    let mut plain = Vec::new();
    let mut upload: Vec<(usize, usize, &Arc<Final>)> = Vec::new();
    {
        let mut h = held.lock();

        h.retain(|&start, (generation, _)| {
            !(from <= start && start < to)
                || finals
                    .iter()
                    .any(|f| f.start == start && f.generation == *generation)
        });
        let mut at = from;
        for f in &finals {
            let (a, b) = (f.start.max(from), f.end.min(to));
            if at < a {
                plain.push((at, a));
            }
            let entry = h
                .entry(f.start)
                .or_insert_with(|| (f.generation, Vec::new()));
            if entry.0 != f.generation {
                *entry = (f.generation, Vec::new());
            }
            let wanted = missing(&entry.1, a, b);
            upload.extend(wanted.into_iter().map(|(x, y)| (x, y, f)));
            at = b;
        }
        if at < to {
            plain.push((at, to));
        }
    }
    let mut copied = 0;
    for &(a, b, f) in &upload {
        copied += copy(a, b);
        held.mark(f, a, b);
    }
    let _ = path;
    Some((plain, copied))
}









