use super::*;

pub fn make(object: usize, vtable: usize, system: usize, len: usize, bind: u16) -> Option<u64> {
    if RANGE[1].load(Relaxed) == 0 {
        return None;
    }
    if !crate::Graphics::Pager::in_arena(system, len.max(1)) {
        if let Some(s) = state().as_mut()
            && let Some(old) = s.by_object.get(&object).copied()
        {
            s.release(old);
            add(REMADE, 1);
        }
        return None;
    }
    let _zone = crate::Profiling::zone!("pieces: made");
    let kind = kind_of(vtable);
    let plen = (len as u64).max(1).next_multiple_of(UNIT);
    let (address, id, dropped) = {
        let mut g = state();
        let s = g.get_or_insert_with(State::default);
        let dropped = s.settle();

        if let Some(&old) = s.by_object.get(&object) {
            s.release(old);
            add(REMADE, 1);
        }
        let meeting = s.meeting(system, system + len.max(1));
        let over = !meeting.is_empty();
        if over {
            add(OVER_LIVE, 1);
            let twice: usize = meeting
                .iter()
                .filter_map(|a| s.pieces.get(a))
                .map(|p| {
                    (system + len)
                        .min(p.system + p.used)
                        .saturating_sub(system.max(p.system))
                })
                .max()
                .unwrap_or(0);
            add(OVER_BYTES, twice as u64);
        }
        let Some((slot, offset, span)) = s.room(plen) else {
            add(REFUSED, 1);
            drop(g);
            drop(dropped);
            return None;
        };
        let address = slot_address(slot) + offset;
        s.next_id += 1;
        let id = s.next_id;
        s.pieces.insert(
            address,
            Piece {
                id,
                slot,
                offset,
                len: plen,
                system,
                used: len,
                object,
                bind,
                kind,
                written: false,
                span,
            },
        );
        for part in system / REACH..=(system + len.max(1) - 1) / REACH {
            s.by_system.entry(part).or_default().push(address);
        }
        s.by_object.insert(object, address);
        (address, id, dropped)
    };
    drop(dropped);
    add(MADE + kind as usize, 1);
    go_up(address, id, system, len, 0);
    add(MADE_BYTES, len as u64);
    Some(address)
}

pub fn unmade(address: u64) {
    let mut g = state();
    if let Some(s) = g.as_mut() {
        s.release(address);
    }
}

pub fn ended(object: usize, system: usize) {
    if RANGE[1].load(Relaxed) == 0 {
        return;
    }
    let mut g = state();
    let Some(s) = g.as_mut() else { return };
    match s.by_object.get(&object).copied() {
        Some(address) => {
            s.release(address);
            add(ENDED, 1);
        }
        None if crate::Graphics::Pager::in_arena(system, 1) => add(ENDED_NO_PIECE, 1),
        None => {}
    }
}

pub(in crate::Graphics::Resources::Pieces) fn go_up(address: u64, id: u64, system: usize, len: usize, at: u64) {
    if len == 0 {
        return;
    }
    wait_for_room(len as u64);
    let upload = upload(len as u64);
    let Some((buffer, offset, data)) = upload else {
        add(NO_UPLOAD, 1);
        said_once(
            &SAID_UPLOAD,
            "pieces: no upload memory; a piece's bytes did not go up (said once; counted)",
        );
        release_room(len as u64);
        return;
    };
    // SAFETY: the upload memory cut for these `len` bytes.
    let into = unsafe { std::slice::from_raw_parts_mut(data, len) };
    if !crate::Graphics::Host::read_title(system as *const u8, into) {
        add(UNREADABLE, 1);
    }
    let mut g = state();
    let s = g.get_or_insert_with(State::default);
    let Some(to) = s
        .pieces
        .get(&address)
        .filter(|p| p.id == id)
        .and_then(|p| Some((s.buffers.get(&p.slot)?.resource.clone(), p.offset)))
    else {
        s.bytes = s.bytes.saturating_sub(len as u64);
        return;
    };
    let (to, offset_in) = to;
    s.copies.push(crate::Graphics::Host::CopyUp {
        class: crate::Graphics::Host::CopyClass::Pieces,
        to,
        from: buffer,
        offset,
        at: offset_in + at,
        len: len as u64,
    });
    HAS_COPIES.store(true, Release);
}

pub(in crate::Graphics::Resources::Pieces) fn wait_for_room(len: u64) {
    let bound = upload_bound();
    let mut g = state();
    let busy = |g: &Option<State>| {
        g.as_ref()
            .is_some_and(|s| s.bytes > 0 && s.bytes + len > bound)
    };
    if busy(&g) {
        add(WAITS, 1);
        let until = std::time::Instant::now() + std::time::Duration::from_secs(1);
        while busy(&g) {
            let left = until.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                add(WAIT_TIMEOUTS, 1);
                break;
            }
            g = DRAINED
                .wait_timeout(g, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }
    g.get_or_insert_with(State::default).bytes += len;
}

pub(in crate::Graphics::Resources::Pieces) fn release_room(len: u64) {
    if let Some(s) = state().as_mut() {
        s.bytes = s.bytes.saturating_sub(len);
    }
}

#[inline]
pub(in crate::Graphics::Resources::Pieces) fn take_can_skip(has_copies: bool, next_rest: u64, finished: u64) -> bool {
    !has_copies && next_rest > finished
}

pub(crate) fn take() -> Vec<crate::Graphics::Host::CopyUp> {
    if take_can_skip(
        HAS_COPIES.load(Acquire),
        NEXT_REST.load(Acquire),
        crate::Graphics::Host::submissions().1,
    ) {
        return Vec::new();
    }
    let (copies, had, dropped) = {
        let mut g = state();
        let Some(s) = g.as_mut() else {
            return Vec::new();
        };
        let dropped = s.settle();
        let copies = std::mem::take(&mut s.copies);
        HAS_COPIES.store(false, Release);
        let had = s.bytes;
        s.bytes = 0;
        (copies, had, dropped)
    };
    drop(dropped);
    if had != 0 {
        DRAINED.notify_all();
    }
    copies
}

pub(crate) fn filled(system: usize, len: usize) {
    if RANGE[1].load(Relaxed) == 0 || len == 0 {
        return;
    }
    let found: Vec<(u64, u64, usize, usize, u64)> = {
        let mut g = state();
        let Some(s) = g.as_mut() else { return };
        let (a, b) = (system, system + len);
        let meeting = s.meeting(a, b);
        meeting
            .into_iter()
            .filter_map(|address| {
                let p = s.pieces.get_mut(&address)?;
                let from = a.max(p.system);
                let to = b.min(p.system + p.used);
                (to > from).then(|| (address, p.id, from, to - from, (from - p.system) as u64))
            })
            .collect()
    };
    if found.is_empty() {
        add(FILLS_NO_PIECE, 1);
    }
    for (address, id, from, n, at) in found {
        go_up(address, id, from, n, at);
        add(FILLS, 1);
        add(FILL_BYTES, n as u64);
    }
}

pub(crate) fn released(system: usize, len: usize) {
    if RANGE[1].load(Relaxed) == 0 {
        return;
    }
    let mut g = state();
    let Some(s) = g.as_mut() else { return };
    for address in s.meeting(system, system + len.max(1)) {
        s.release(address);
        add(RELEASED, 1);
    }
}

#[track_caller]
pub(crate) fn answer(address: u64) -> Option<Arc<Shadow>> {
    if !holds(address, 1) {
        return None;
    }
    let shadow = SHADOWS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .get(slot_of(address) as usize)?
        .clone();
    shadow
}

pub fn system(address: u64) -> Option<u64> {
    if !holds(address, 1) {
        return None;
    }
    let g = state();
    let (a, p) = g.as_ref()?.at(address)?;
    Some(p.system as u64 + (address - a))
}

#[derive(Clone, Copy)]
pub(crate) enum Reader {
    Fill = 0,

    Constants = 1,

    Rects = 2,

    Header = 3,

    PackedIndices = 4,

    Map = 5,
}

pub(crate) fn readable(at: u64, len: u64, reader: Reader) -> u64 {
    if !holds(at, len) {
        return at;
    }
    let g = state();
    let Some((a, p)) = g.as_ref().and_then(|s| s.at(at)) else {
        add(READ_NO_PIECE, 1);
        return at;
    };
    add(READS + reader as usize, 1);
    if p.written {
        add(READS_WRITTEN + reader as usize, 1);
    }
    p.system as u64 + (at - a)
}

pub(crate) fn readable_unwritten(at: u64, len: u64, reader: Reader) -> Option<u64> {
    if !holds(at, len) {
        return Some(at);
    }
    let g = state();
    let Some((a, p)) = g.as_ref().and_then(|s| s.at(at)) else {
        add(READ_NO_PIECE, 1);
        return Some(at);
    };
    if p.written {
        return None;
    }
    add(READS + reader as usize, 1);
    Some(p.system as u64 + (at - a))
}

#[track_caller]
pub(crate) fn gpu_written(address: u64, len: u64) {
    let mut g = state();
    let Some(s) = g.as_mut() else { return };
    let Some(a) = s.at(address).map(|(a, _)| *a) else {
        add(WRITES_NO_PIECE, 1);
        return;
    };
    let Some(p) = s.pieces.get_mut(&a) else {
        return;
    };
    p.written = true;
    let _ = len;
}

#[derive(Clone, Copy)]
pub(crate) enum Refused {
    PostBuild = 0,

    ListWrite = 1,

    TitleCopy = 2,
}

pub(in crate::Graphics::Resources::Pieces) const REFUSALS: [&str; 3] = ["post-build sizes", "list writes", "title copies in memory"];

pub(crate) fn refused(what: Refused, at: u64, len: u64) {
    add(REFUSED_WRITES + what as usize, 1);
    static SAID: [std::sync::Once; 3] = [const { std::sync::Once::new() }; 3];
    SAID[what as usize].call_once(|| {
        tracing::warn!(
            at = format_args!("{at:#x}"),
            len,
            "pieces: a write of runtime own at a piece's address is refused ({}; said once per kind, counted)",
            REFUSALS[what as usize]
        )
    });
}

pub fn alias_source(object: usize, size: u64) -> Option<u64> {
    if RANGE[1].load(Relaxed) == 0 {
        return None;
    }
    let g = state();
    let s = g.as_ref()?;
    let Some(&address) = s.by_object.get(&object) else {
        add(ALIAS_NO_PIECE, 1);
        return None;
    };
    if s.at(address)
        .is_some_and(|(a, p)| address - a + size > p.len)
    {
        add(ALIAS_PAST_END, 1);
    }
    Some(address)
}

pub(crate) fn header(header: u64, vb: u64) {
    if !holds(vb, 1) {
        return;
    }
    let g = state();
    let Some(s) = g.as_ref() else { return };
    let same = match (s.at(header), s.at(vb)) {
        (Some((a, _)), Some((b, _))) => a == b,
        _ => false,
    };
    if !same {
        add(HEADER_OUTSIDE, 1);
    }
}

pub(in crate::Graphics::Resources::Pieces) mod At {
    pub(in crate::Graphics::Resources::Pieces) const MADE: usize = 0;
    pub(in crate::Graphics::Resources::Pieces) const MADE_BYTES: usize = 3;
    pub(in crate::Graphics::Resources::Pieces) const OVER_LIVE: usize = 5;
    pub(in crate::Graphics::Resources::Pieces) const REFUSED: usize = 6;
    pub(in crate::Graphics::Resources::Pieces) const NO_SLOT: usize = 7;
    pub(in crate::Graphics::Resources::Pieces) const NO_BUFFER: usize = 8;
    pub(in crate::Graphics::Resources::Pieces) const LARGE_MADE: usize = 9;
    pub(in crate::Graphics::Resources::Pieces) const OWN_MADE: usize = 10;
    pub(in crate::Graphics::Resources::Pieces) const RELEASED: usize = 11;
    pub(in crate::Graphics::Resources::Pieces) const SETTLED: usize = 12;
    pub(in crate::Graphics::Resources::Pieces) const FILLS: usize = 13;
    pub(in crate::Graphics::Resources::Pieces) const FILL_BYTES: usize = 14;
    pub(in crate::Graphics::Resources::Pieces) const FILLS_NO_PIECE: usize = 15;
    pub(in crate::Graphics::Resources::Pieces) const NO_UPLOAD: usize = 17;
    pub(in crate::Graphics::Resources::Pieces) const UNREADABLE: usize = 18;
    pub(in crate::Graphics::Resources::Pieces) const WAITS: usize = 19;
    pub(in crate::Graphics::Resources::Pieces) const WAIT_TIMEOUTS: usize = 20;
    pub(in crate::Graphics::Resources::Pieces) const READS: usize = 21;
    pub(in crate::Graphics::Resources::Pieces) const READS_WRITTEN: usize = 27;
    pub(in crate::Graphics::Resources::Pieces) const READ_NO_PIECE: usize = 33;
    pub(in crate::Graphics::Resources::Pieces) const WRITES_NO_PIECE: usize = 38;
    pub(in crate::Graphics::Resources::Pieces) const REFUSED_WRITES: usize = 39;
    pub(in crate::Graphics::Resources::Pieces) const ALIAS_NO_PIECE: usize = 44;
    pub(in crate::Graphics::Resources::Pieces) const ALIAS_PAST_END: usize = 45;
    pub(in crate::Graphics::Resources::Pieces) const HEADER_OUTSIDE: usize = 46;
    pub(in crate::Graphics::Resources::Pieces) const UPLOADED: usize = 48;
    pub(in crate::Graphics::Resources::Pieces) const UPLOADED_BYTES: usize = 49;
    pub(in crate::Graphics::Resources::Pieces) const REMADE: usize = 50;
    pub(in crate::Graphics::Resources::Pieces) const OVER_BYTES: usize = 51;
    pub(in crate::Graphics::Resources::Pieces) const ENDED: usize = 52;
    pub(in crate::Graphics::Resources::Pieces) const ENDED_NO_PIECE: usize = 53;
    pub(in crate::Graphics::Resources::Pieces) const COPY_WAITS: usize = 54;
    pub(in crate::Graphics::Resources::Pieces) const RECTS_GONE: usize = 55;
    pub(in crate::Graphics::Resources::Pieces) const COUNTS: usize = 56;
}

pub(in crate::Graphics::Resources::Pieces) static FRAME: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];

#[inline]
pub(in crate::Graphics::Resources::Pieces) fn add(i: usize, n: u64) {
    let _ = (i, n, &FRAME);
}

pub(crate) fn copies_waited() {
    add(COPY_WAITS, 1);
}

pub(crate) fn rects_gone() {
    add(RECTS_GONE, 1);
}

pub(crate) fn sent(copies: &[crate::Graphics::Host::CopyUp]) {
    add(UPLOADED, copies.len() as u64);
    add(UPLOADED_BYTES, copies.iter().map(|c| c.len).sum());
}

#[cfg(test)]
pub(in crate::Graphics::Resources::Pieces) mod Tests {
    use super::*;

    #[test]
    fn take_fast_path_skips_only_when_no_copies_and_no_ready_rest() {
        assert!(take_can_skip(false, u64::MAX, 0));
        assert!(take_can_skip(false, u64::MAX, 1_000_000));
        assert!(take_can_skip(false, 42, 41));
        assert!(!take_can_skip(false, 42, 42));
        assert!(!take_can_skip(false, 42, 100));
        assert!(!take_can_skip(true, u64::MAX, 0));
        assert!(!take_can_skip(true, 42, 10));
    }
}
