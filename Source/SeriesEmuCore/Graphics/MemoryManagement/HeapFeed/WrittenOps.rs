use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    WriteBack,

    Flip,

    TransientRelease,

    TransientKick,

    TransientRetired,

    Material,

    RecordPool,

    InstanceLists,

    Layer,
}

pub(in crate::Graphics::MemoryManagement::HeapFeed) const EVENTS: usize = 9;

pub(in crate::Graphics::MemoryManagement::HeapFeed) static HOOKED: AtomicBool = AtomicBool::new(false);

pub(in crate::Graphics::MemoryManagement::HeapFeed) static NOT_FED: AtomicBool = AtomicBool::new(false);

pub fn hooked() {
    HOOKED.store(true, Ordering::Relaxed);
}

pub fn on() -> bool {
    HOOKED.load(Ordering::Relaxed) && !NOT_FED.load(Ordering::Acquire)
}

pub(crate) fn feeding(start: u64, len: u64) -> bool {
    if NOT_FED.load(Ordering::Acquire) {
        return false;
    }
    if made() {
        return true;
    }
    if !HOOKED.load(Ordering::Relaxed) {
        refused(
            start,
            len,
            "the heap events' hooks, app statements that a range of the heap is written, are not all in \
             for this build (`apps/SeriesEmu` `heap_events`)",
        );
        return false;
    }
    if !crate::Graphics::TitleViews::shown(start as usize, len as usize) {
        refused(
            start,
            len,
            "the runtime's views do not show all of its memory",
        );
        return false;
    }
    true
}

pub(crate) fn refused(start: u64, len: u64, why: &str) {
    if !NOT_FED.swap(true, Ordering::AcqRel) {
        tracing::warn!(
            "app graphics heap {start:#x}+{len:#x} is not fed, its buffers have host copies of their own: {why}"
        );
    }
}

pub(crate) fn made() -> bool {
    RANGE[1].load(Ordering::Acquire) != 0
}

pub(crate) fn beside(start: u64, len: u64) {
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| {
        tracing::warn!(
            "app graphics heap: a title buffer {start:#x}+{len:#x} outside the fed heap's range has a host copy of its own (said once)"
        )
    });
}

#[derive(Clone, Copy, Debug)]
pub struct Region {
    pub name: &'static str,
    pub from: usize,
    pub to: usize,
}

pub(in crate::Graphics::MemoryManagement::HeapFeed) struct Queued {
    pub(in crate::Graphics::MemoryManagement::HeapFeed) buffer: ID3D12Resource,
    pub(in crate::Graphics::MemoryManagement::HeapFeed) offset: u64,
    pub(in crate::Graphics::MemoryManagement::HeapFeed) arena: Option<usize>,
    pub(in crate::Graphics::MemoryManagement::HeapFeed) at: u64,
    pub(in crate::Graphics::MemoryManagement::HeapFeed) len: u64,
}

pub(in crate::Graphics::MemoryManagement::HeapFeed) struct Heap {
    pub(in crate::Graphics::MemoryManagement::HeapFeed) start: usize,
    pub(in crate::Graphics::MemoryManagement::HeapFeed) end: usize,

    pub(in crate::Graphics::MemoryManagement::HeapFeed) shadow: Arc<Shadow>,
}

pub(in crate::Graphics::MemoryManagement::HeapFeed) struct Feed {
    pub(in crate::Graphics::MemoryManagement::HeapFeed) heap: Option<Heap>,
    pub(in crate::Graphics::MemoryManagement::HeapFeed) queued: Vec<Queued>,
    pub(in crate::Graphics::MemoryManagement::HeapFeed) staging: Staging,

    pub(in crate::Graphics::MemoryManagement::HeapFeed) cards_own: Vec<(usize, usize)>,



}

pub(in crate::Graphics::MemoryManagement::HeapFeed) static FEED: Mutex<Feed> = Mutex::new(Feed {
    heap: None,
    queued: Vec::new(),
    staging: Staging::new("upload memory of the fed graphics heap", uploads_made),
    cards_own: Vec::new(),
});

pub(in crate::Graphics::MemoryManagement::HeapFeed) static TRANSIENT: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

pub fn transient_pool(range: (usize, usize)) {
    TRANSIENT[0].store(range.0 as u64, Ordering::Relaxed);
    TRANSIENT[1].store(range.1 as u64, Ordering::Relaxed);
}

pub(in crate::Graphics::MemoryManagement::HeapFeed) fn feed() -> std::sync::MutexGuard<'static, Feed> {
    FEED.lock().unwrap_or_else(|e| e.into_inner())
}

pub(in crate::Graphics::MemoryManagement::HeapFeed) static RANGE: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

pub(in crate::Graphics::MemoryManagement::HeapFeed) static QUEUED: AtomicBool = AtomicBool::new(false);

pub(in crate::Graphics::MemoryManagement::HeapFeed) static COUNTS: [AtomicU64; 2 * EVENTS + 6] = [const { AtomicU64::new(0) }; 2 * EVENTS + 6];

pub(in crate::Graphics::MemoryManagement::HeapFeed) const REFUSED: usize = 2 * EVENTS;

pub(in crate::Graphics::MemoryManagement::HeapFeed) const DROPPED: usize = 2 * EVENTS + 2;

pub(in crate::Graphics::MemoryManagement::HeapFeed) const FAULTED: usize = 2 * EVENTS + 4;

pub(in crate::Graphics::MemoryManagement::HeapFeed) const HELD_US: usize = 2 * EVENTS + 5;

pub(in crate::Graphics::MemoryManagement::HeapFeed) fn count(at: usize, n: u64) {
    COUNTS[at].fetch_add(n, Ordering::Relaxed);
}

pub(in crate::Graphics::MemoryManagement::HeapFeed) static MADE: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

pub(in crate::Graphics::MemoryManagement::HeapFeed) fn uploads_made(arena: bool, bytes: u64) {
    let i = usize::from(!arena);
    MADE[i].fetch_add(1, Ordering::Relaxed);
    MADE[2 + i].fetch_add(bytes, Ordering::Relaxed);
}

pub(in crate::Graphics::MemoryManagement::HeapFeed) fn take(src: usize, dst: *mut u8, len: usize) {
    if crate::Graphics::SafeCopy::copy_known(src as *const u8, dst, len) {
        return;
    }
    count(FAULTED, 1);
    // SAFETY: `dst` is mapped upload memory of `len` bytes, written only

    let into = unsafe { std::slice::from_raw_parts_mut(dst, len) };
    if !crate::Graphics::Host::read_title(src as *const u8, into) {
        into.fill(0);
    }
}

impl Feed {
    pub(in crate::Graphics::MemoryManagement::HeapFeed) fn queue(
        &mut self,
        start: usize,
        from: usize,
        to: usize,
        made: &mut Option<Made>,
    ) -> Result<(), Want> {
        let len = (to - from) as u64;
        let Piece {
            buffer,
            offset,
            data,
            arena,
        } = self.staging.cut_from(len, made)?;

        take(from, data, to - from);
        self.queued.push(Queued {
            buffer,
            offset,
            arena,
            at: (from - start) as u64,
            len,
        });
        QUEUED.store(true, Ordering::Release);
        Ok(())
    }
}

pub(in crate::Graphics::MemoryManagement::HeapFeed) fn no_upload_memory() {
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| {
        tracing::warn!("the fed graphics heap: no upload memory; a range did not go up (said once)")
    });
}

pub(crate) fn fill(shadow: &Arc<Shadow>) -> bool {
    let (start, len) = shadow.span();
    let (start, end) = (start as usize, (start + len) as usize);
    let mut made: Option<Made> = None;
    loop {
        let mut feed = feed();
        if feed.heap.is_some() {
            drop(feed);
            drop(made);
            return false;
        }
        if let Err(want) = feed.queue(start, start, end, &mut made) {
            drop(feed);
            drop(made.take());
            match want.make() {
                Some(m) => {
                    made = Some(m);
                    continue;
                }
                None => {
                    no_upload_memory();
                    return false;
                }
            }
        }
        feed.heap = Some(Heap {
            start,
            end,
            shadow: shadow.clone(),
        });

        let _ = FED.set(shadow.clone());
        RANGE[0].store(start as u64, Ordering::Release);
        RANGE[1].store(end as u64, Ordering::Release);
        drop(feed);
        drop(made);
        tracing::info!(
            "app graphics heap {start:#x}+{len:#x}: one buffer in the card's memory, fed from title memory at the \
             title's announcements through the copy queue; nothing compared, nothing fetched back, no guards"
        );
        return true;
    }
}

pub(crate) fn holding(start: u64, len: u64) -> Option<Arc<Shadow>> {
    holds(start, len)
        .then(|| feed().heap.as_ref().map(|h| h.shadow.clone()))
        .flatten()
}

pub(crate) fn holds(at: u64, len: u64) -> bool {
    let end = RANGE[1].load(Ordering::Acquire);
    end != 0 && at >= RANGE[0].load(Ordering::Acquire) && at.saturating_add(len) <= end
}

pub(in crate::Graphics::MemoryManagement::HeapFeed) static FED: OnceLock<Arc<Shadow>> = OnceLock::new();

pub(crate) fn copy_holding(at: u64, len: u64) -> Option<&'static Arc<Shadow>> {
    if !holds(at, len) {
        return None;
    }
    FED.get()
}

pub(crate) fn card_buffer() -> Option<(ID3D12Resource, u64, u64)> {
    let feed = feed();
    let heap = feed.heap.as_ref()?;
    Some((
        heap.shadow.buffer.clone(),
        heap.start as u64,
        (heap.end - heap.start) as u64,
    ))
}

pub(in crate::Graphics::MemoryManagement::HeapFeed) fn outside(from: usize, to: usize, skip: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut at = from;
    for &(a, b) in skip.iter().filter(|&&(a, b)| a < to && b > from) {
        if a > at {
            out.push((at, a));
        }
        at = at.max(b);
    }
    if at < to {
        out.push((at, to));
    }
    out
}

pub fn written(address: usize, len: usize, event: Event) {
    if len == 0 || !on() {
        return;
    }
    let end = address.saturating_add(len);

    let (start, stop) = (
        RANGE[0].load(Ordering::Acquire) as usize,
        RANGE[1].load(Ordering::Acquire) as usize,
    );
    if stop != 0 && (address >= stop || end <= start) {
        return;
    }

    let mut at = address;
    let mut made: Option<Made> = None;

    let mut refused = false;
    loop {
        let mut feed = feed();
        let held = std::time::Instant::now();
        let Some(heap) = &feed.heap else {
            drop(feed);
            drop(made);
            count(DROPPED, 1);
            count(DROPPED + 1, len as u64);
            return;
        };
        let (start, from, to) = (heap.start, at.max(heap.start), end.min(heap.end));

        let mut wanted: Option<(Want, usize)> = None;
        if from < to {
            let pieces = outside(from, to, &feed.cards_own);
            let mut kept = 0;
            for (a, b) in pieces {
                match feed.queue(start, a, b, &mut made) {
                    Ok(()) => {
                        kept += b - a;
                        count(2 * event as usize, 1);
                        count(2 * event as usize + 1, (b - a) as u64);
                    }
                    Err(want) => {
                        wanted = Some((want, a));
                        break;
                    }
                }
            }

            let passed = wanted.as_ref().map_or(to, |w| w.1) - from;
            if kept < passed {
                if !refused {
                    count(REFUSED, 1);
                    refused = true;
                }
                count(REFUSED + 1, (passed - kept) as u64);
            }
        }
        drop(feed);
        count(HELD_US, held.elapsed().as_micros() as u64);

        drop(made.take());
        let Some((want, a)) = wanted else { return };
        match want.make() {
            Some(m) => made = Some(m),
            None => {
                no_upload_memory();
                return;
            }
        }
        at = a;
    }
}

pub(crate) fn layer_wrote(at: usize, len: usize) {
    let (start, end) = (
        RANGE[0].load(Ordering::Acquire) as usize,
        RANGE[1].load(Ordering::Acquire) as usize,
    );
    if end != 0 && at < end && at.saturating_add(len) > start {
        written(at, len, Event::Layer);
    }
}

pub fn cards_own(ranges: &[(usize, usize)]) {
    let mut own: Vec<(usize, usize)> = ranges.iter().copied().filter(|&(a, b)| a < b).collect();
    own.sort_unstable();
    let mut joined: Vec<(usize, usize)> = Vec::with_capacity(own.len());
    for (a, b) in own {
        match joined.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => joined.push((a, b)),
        }
    }
    feed().cards_own = joined;
}

pub fn regions(named: &[Region]) {
    let _ = named;
}

pub fn flipped() {
}

pub(crate) fn line(frames: f64) {
    let c: [u64; 2 * EVENTS + 6] = std::array::from_fn(|i| COUNTS[i].swap(0, Ordering::Relaxed));
    if !made() {
        return;
    }
    let n = |v: u64| v as f64 / frames;
    let mb = |v: u64| v as f64 / 1e6 / frames;
    let e = |event: Event| (n(c[2 * event as usize]), mb(c[2 * event as usize + 1]));
    let [w, f, r, k, t, m, p, i, l] = [
        Event::WriteBack,
        Event::Flip,
        Event::TransientRelease,
        Event::TransientKick,
        Event::TransientRetired,
        Event::Material,
        Event::RecordPool,
        Event::InstanceLists,
        Event::Layer,
    ]
    .map(e);
    tracing::debug!(
        "the fed graphics heap per frame: copies queued (MB) at cache write-backs {:.1} ({:.2}), the frame heaps' flip \
         {:.1} ({:.2}), transient releases {:.1} ({:.2}), transient kicks {:.1} ({:.2}), retired transient pages still held at an \
         enqueue {:.1} ({:.2}), the material constants {:.1} \
         ({:.2}), the record pool {:.1} ({:.2}), views' instance lists {:.1} ({:.2}), writes of ours {:.1} ({:.2}); ranges refused in the card's own \
         memory {:.2} ({:.3} MB), dropped before \
         the card buffer was made {:.2} ({:.3} MB); the feed's lock held by announcements {:.0} microseconds; reads of \
         title memory that faulted {:.2}",
        w.0,
        w.1,
        f.0,
        f.1,
        r.0,
        r.1,
        k.0,
        k.1,
        t.0,
        t.1,
        m.0,
        m.1,
        p.0,
        p.1,
        i.0,
        i.1,
        l.0,
        l.1,
        n(c[REFUSED]),
        mb(c[REFUSED + 1]),
        n(c[DROPPED]),
        mb(c[DROPPED + 1]),
        n(c[HELD_US]),
        n(c[FAULTED]),
    );
    lie_line(frames);
}

pub(in crate::Graphics::MemoryManagement::HeapFeed) static LIE: [AtomicU64; 10] = [const { AtomicU64::new(0) }; 10];

pub(in crate::Graphics::MemoryManagement::HeapFeed) const LIE_NEAR: u64 = 64;

pub(in crate::Graphics::MemoryManagement::HeapFeed) const LIE_CLOSE: u64 = 4096;

pub(in crate::Graphics::MemoryManagement::HeapFeed) fn lie(queued: &[Queued]) {
    let mut order: Vec<&Queued> = queued.iter().collect();
    order.sort_unstable_by_key(|q| q.at);
    let mut counts = [0u64; 10];
    (counts[0], counts[1]) = (1, order.len() as u64);

    let mut reach: Option<&Queued> = None;
    for q in order {
        if let Some(r) = reach {
            let end = r.at + r.len;
            match q.at.checked_sub(end) {
                None => counts[2] += 1,
                Some(0) => {
                    counts[3] += 1;
                    counts[4] += u64::from(q.buffer == r.buffer && q.offset == r.offset + r.len);
                }
                Some(gap) if gap <= LIE_NEAR => {
                    (counts[5], counts[6]) = (counts[5] + 1, counts[6] + gap)
                }
                Some(gap) if gap <= LIE_CLOSE => {
                    (counts[7], counts[8]) = (counts[7] + 1, counts[8] + gap)
                }
                Some(_) => counts[9] += 1,
            }
            if q.at + q.len <= end {
                continue;
            }
        }
        reach = Some(q);
    }
    for (sum, n) in LIE.iter().zip(counts) {
        sum.fetch_add(n, Ordering::Relaxed);
    }
}
