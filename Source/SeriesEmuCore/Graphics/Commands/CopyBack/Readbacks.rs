use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Acquire, Ordering::Relaxed, Ordering::Release};
use std::sync::{Arc, Mutex, RwLock};

use windows::Win32::Graphics::Direct3D12::*;

use crate::Graphics::Host::{Host, HostList};
use crate::Graphics::Shadow::Shadow;

macro_rules! once {
    ($($arg:tt)*) => {{
        static ONCE: std::sync::Once = std::sync::Once::new();
        if !ONCE.is_completed() {
            #[cold]
            #[inline(never)]
            fn emit(once: &'static std::sync::Once, f: impl FnOnce()) {
                once.call_once(f);
            }
            emit(&ONCE, || tracing::warn!($($arg)*));
        }
    }};
}

pub(crate) struct Readback {
    pub(crate) start: usize,
    pub(crate) len: usize,
    alive: Mutex<bool>,
    buffers: Mutex<Vec<(ID3D12Resource, u64)>>,
    in_air: Mutex<VecDeque<u64>>,
    landed_sent: AtomicU64,
    sent: AtomicU64,
    seq: AtomicU64,
    hash: Mutex<Option<[u8; 32]>>,
}

impl Readback {
    #[inline(always)]
    pub(crate) fn copy_made(&self, shadow: &Arc<Shadow>) {
        let _ = shadow;
    }

    fn buffer(&self, host: &Host, number: u64) -> Option<ID3D12Resource> {
        const MOST: usize = 4;
        let finished = crate::Graphics::Host::finished();
        let mut buffers = self.buffers.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(b) = buffers.iter_mut().find(|(_, used)| *used <= finished) {
            b.1 = number;
            return Some(b.0.clone());
        }
        let buffer = host.read_back_buffer(
            crate::Graphics::HostMemory::Pool::ReadBack,
            self.len as u64,
        )?;
        crate::Graphics::Host::name(&buffer, || {
            format!(
                "readback object {:#x}+{:#x}, copied back",
                self.start, self.len
            )
        });
        add(BUFFERS, 1);
        add(BUFFER_BYTES, self.len as u64);
        if buffers.len() < MOST {
            buffers.push((buffer.clone(), number));
        }
        Some(buffer)
    }
}

static OBJECTS: RwLock<BTreeMap<usize, Arc<Readback>>> = RwLock::new(BTreeMap::new());
static ANY: AtomicBool = AtomicBool::new(false);

#[inline(always)]
fn objects() -> std::sync::RwLockReadGuard<'static, BTreeMap<usize, Arc<Readback>>> {
    OBJECTS.read().unwrap_or_else(|e| e.into_inner())
}

#[inline(always)]
fn objects_mut() -> std::sync::RwLockWriteGuard<'static, BTreeMap<usize, Arc<Readback>>> {
    OBJECTS.write().unwrap_or_else(|e| e.into_inner())
}

const MADE: usize = 0;
const MADE_BYTES: usize = 2;
const RELEASED: usize = 4;
const OVER: usize = 5;
const WRITER_SUBMISSIONS: usize = 6;
const COPIES: usize = 7;
const COPY_BYTES: usize = 8;
const NO_BUFFER: usize = 9;
const NO_LIST: usize = 10;
const BUFFERS: usize = 11;
const BUFFER_BYTES: usize = 12;
const LANDED: usize = 13;
const LANDED_BYTES: usize = 14;
const LATENCY_FRAMES: usize = 15;
const LATENCY_MOST: usize = 16;
const GONE: usize = 17;
const NOT_MAPPED: usize = 18;
const READ_CURRENT: usize = 19;
const READ_IN_AIR: usize = 20;
const READ_NOTHING: usize = 23;
const READ_NEVER: usize = 24;
const WRITE_LOCKS: usize = 25;
const CLOSES: usize = 26;
const CLOSE_UNCHANGED: usize = 27;
const CPU_WRITES: usize = 28;
const CPU_WRITE_BYTES: usize = 29;
const CPU_WRITES_IN_AIR: usize = 30;
const CPU_WRITES_NO_COPY: usize = 31;
const CLOSE_NOT_JUDGED: usize = 32;
const N: usize = 41;

static EVER: [AtomicU64; N] = [const { AtomicU64::new(0) }; N];

#[inline(always)]
fn add(i: usize, n: u64) {
    EVER[i].fetch_add(n, Relaxed);
}

pub(crate) fn created(start: usize, len: usize, coherent: bool) {
    let rb = Arc::new(Readback {
        start,
        len,
        alive: Mutex::new(true),
        buffers: Mutex::default(),
        in_air: Mutex::default(),
        landed_sent: AtomicU64::new(0),
        sent: AtomicU64::new(0),
        seq: AtomicU64::new(0),
        hash: Mutex::new(None),
    });

    *rb.hash.lock().unwrap_or_else(|e| e.into_inner()) = title_hash(&rb);
    let end = start + len;
    let replaced = {
        let mut map = objects_mut();
        let over: Vec<usize> = map
            .range(..end)
            .rev()
            .take_while(|(s, r)| *s + r.len > start)
            .map(|(s, _)| *s)
            .collect();
        let mut replaced = Vec::with_capacity(over.len());
        for s in over {
            if let Some(old) = map.remove(&s) {
                replaced.push(old);
                add(OVER, 1);
            }
        }
        if replaced.is_empty() {
            map.insert(start, rb);
            ANY.store(true, Release);
            None
        } else {
            Some((rb, replaced))
        }
    };
    if let Some((rb, replaced)) = replaced {
        for old in replaced {
            *old.alive.lock().unwrap_or_else(|e| e.into_inner()) = false;
        }
        *rb.hash.lock().unwrap_or_else(|e| e.into_inner()) = title_hash(&rb);
        let mut map = objects_mut();
        map.insert(start, rb);
        ANY.store(true, Release);
    }
    add(MADE + usize::from(coherent), 1);
    add(MADE_BYTES + usize::from(coherent), len as u64);
    tracing::debug!(
        start = format_args!("{start:#x}"),
        len,
        heap = if coherent {
            "coherent"
        } else {
            "write-combined"
        },
        "a readback object: the GPU's, copied back behind its writers"
    );
}

#[inline]
pub(crate) fn at(start: usize) -> Option<Arc<Readback>> {
    if !ANY.load(Acquire) {
        return None;
    }
    objects().get(&start).cloned()
}

#[inline]
pub(crate) fn of(start: usize, len: usize) -> Option<Arc<Readback>> {
    at(start).filter(|r| r.len == len)
}

pub(crate) fn released(start: usize) -> bool {
    if !ANY.load(Acquire) {
        return false;
    }
    let rb = {
        let mut map = objects_mut();
        let Some(rb) = map.remove(&start) else {
            return false;
        };
        if map.is_empty() {
            ANY.store(false, Release);
        }
        rb
    };
    *rb.alive.lock().unwrap_or_else(|e| e.into_inner()) = false;
    add(RELEASED, 1);
    true
}

fn merge_ranges(ranges: &mut Vec<(usize, usize)>) {
    ranges.retain(|&(from, to)| from < to);
    if ranges.len() <= 1 {
        return;
    }
    ranges.sort_unstable();
    let mut out = 0;
    for i in 1..ranges.len() {
        let (from, to) = ranges[i];
        if from <= ranges[out].1 {
            ranges[out].1 = ranges[out].1.max(to);
        } else {
            out += 1;
            ranges[out] = (from, to);
        }
    }
    ranges.truncate(out + 1);
}

pub(super) struct Span {
    rb: Arc<Readback>,
    shadow: Arc<Shadow>,
    buffer: ID3D12Resource,
    ranges: Vec<(usize, usize)>,
}

pub(crate) struct Back {
    rb: Arc<Readback>,
    _shadow: Arc<Shadow>,
    buffer: ID3D12Resource,
    ranges: Vec<(usize, usize)>,
    frame: u64,
}

pub(super) fn copies(host: &Host, runs: &[&HostList], number: u64) -> Vec<Span> {
    if !ANY.load(Acquire) {
        return Vec::new();
    }
    let mut spans: Vec<(Arc<Shadow>, Arc<Readback>, Vec<(usize, usize)>)> = Vec::new();
    for run in runs {
        for (shadow, a, b) in run.readback_writes() {
            let Some(rb) = shadow.readback().cloned() else {
                continue;
            };
            let (from, to) = (
                a.max(rb.start) - rb.start,
                b.min(rb.start + rb.len).saturating_sub(rb.start),
            );
            if from >= to {
                continue;
            }
            match spans.iter_mut().find(|s| Arc::ptr_eq(&s.1, &rb)) {
                Some(s) => s.2.push((from, to)),
                None => spans.push((shadow, rb, vec![(from, to)])),
            }
        }
    }
    if spans.is_empty() {
        return Vec::new();
    }
    add(WRITER_SUBMISSIONS, 1);
    let mut out = Vec::with_capacity(spans.len());
    for (shadow, rb, mut ranges) in spans {
        merge_ranges(&mut ranges);
        if ranges.is_empty() {
            continue;
        }
        if !*rb.alive.lock().unwrap_or_else(|e| e.into_inner()) {
            continue;
        }
        let Some(buffer) = rb.buffer(host, number) else {
            add(NO_BUFFER, 1);
            continue;
        };
        out.push(Span {
            rb,
            shadow,
            buffer,
            ranges,
        });
    }
    out
}

pub(super) fn record(list: &ID3D12GraphicsCommandList, copies: &[Span]) {
    if copies.is_empty() {
        return;
    }
    // SAFETY: open command list; card and readback buffers live for the submission.
    unsafe {
        list.ResourceBarrier(&[D3D12_RESOURCE_BARRIER {
            Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
            ..Default::default()
        }]);
        for c in copies {
            for &(from, to) in &c.ranges {
                list.CopyBufferRegion(
                    &c.buffer,
                    from as u64,
                    &c.shadow.buffer,
                    from as u64,
                    (to - from) as u64,
                );
            }
        }
    }
}

#[inline]
pub(super) fn not_recorded(copies: &[Span]) {
    add(NO_LIST, copies.len() as u64);
}

pub(super) fn recorded(last: &HostList, copies: Vec<Span>, frame: u64) {
    if copies.is_empty() {
        return;
    }
    let mut backs = Vec::with_capacity(copies.len());
    let mut total_bytes = 0u64;
    let count = copies.len() as u64;
    for c in copies {
        let bytes: u64 = c.ranges.iter().map(|&(from, to)| (to - from) as u64).sum();
        total_bytes += bytes;
        c.rb.sent.fetch_add(1, Relaxed);
        c.rb.in_air
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(frame);
        backs.push(Back {
            rb: c.rb,
            _shadow: c.shadow,
            buffer: c.buffer,
            ranges: c.ranges,
            frame,
        });
    }
    add(COPIES, count);
    add(COPY_BYTES, total_bytes);
    last.defer_readback_backs(backs);
}

fn title_hash(rb: &Readback) -> Option<[u8; 32]> {
    const KEEP_CAP: usize = 4 << 20;
    thread_local! {
        static SCRATCH: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    SCRATCH.with(|s| {
        let mut s = s.borrow_mut();
        if s.len() < rb.len {
            s.resize(rb.len, 0);
        }
        let slice = &mut s[..rb.len];
        let out = crate::Graphics::Host::read_title(rb.start as *const u8, slice)
            .then(|| *blake3::hash(slice).as_bytes());
        if s.capacity() > KEEP_CAP {
            s.truncate(KEEP_CAP);
            s.shrink_to(KEEP_CAP);
        }
        out
    })
}

pub(crate) fn land(backs: Vec<Back>) {
    let _zone = crate::Profiling::zone!("copies back: readback objects land");
    let frame = crate::Graphics::Frame::current();
    for back in backs {
        let rb = &back.rb;
        rb.in_air
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop_front();
        let waited = frame.saturating_sub(back.frame);
        add(LATENCY_FRAMES, waited);
        EVER[LATENCY_MOST].fetch_max(waited, Relaxed);
        let alive = rb.alive.lock().unwrap_or_else(|e| e.into_inner());
        if !*alive {
            drop(alive);
            add(GONE, 1);
            continue;
        }
        let (Some(&(first, _)), Some(&(_, last))) = (back.ranges.first(), back.ranges.last())
        else {
            continue;
        };
        let mut data = std::ptr::null_mut();
        let read = D3D12_RANGE {
            Begin: first,
            End: last,
        };
        // SAFETY: readback buffer written by completed submission.
        if unsafe { back.buffer.Map(0, Some(&read), Some(&mut data)) }.is_err() || data.is_null() {
            drop(alive);
            add(NOT_MAPPED, 1);
            once!("a readback object's read-back buffer could not be mapped: not written");
            continue;
        }
        let mut total_bytes = 0u64;
        rb.seq.fetch_add(1, Relaxed);
        for &(from, to) in &back.ranges {
            let len = to - from;
            let at = rb.start + from;
            crate::Graphics::Watch::our_write(at, len, || {
                // SAFETY: `[from, to)` lies inside mapped `[first, last)`.
                crate::Graphics::Host::write_mapped(
                    at as *mut u8,
                    unsafe { data.cast::<u8>().add(from) },
                    len,
                );
            });
            total_bytes += len as u64;
        }
        // SAFETY: paired with `Map` above.
        unsafe { back.buffer.Unmap(0, None) };

        *rb.hash.lock().unwrap_or_else(|e| e.into_inner()) = title_hash(rb);
        rb.seq.fetch_add(1, Relaxed);
        rb.landed_sent.store(back.frame + 1, Relaxed);
        drop(alive);
        add(LANDED, 1);
        add(LANDED_BYTES, total_bytes);
    }
}

#[inline]
pub(crate) fn sent_up(rb: &Readback, bytes: &[u8]) {
    *rb.hash.lock().unwrap_or_else(|e| e.into_inner()) = Some(*blake3::hash(bytes).as_bytes());
    rb.seq.fetch_add(2, Relaxed);
}

#[cold]
#[inline(never)]
fn log_write_lock(start: usize, len: usize) {
    static SAID: std::sync::Once = std::sync::Once::new();
    if !SAID.is_completed() {
        SAID.call_once(|| {
            tracing::debug!(
                start = format_args!("{start:#x}"),
                len,
                "readback objects: a lock that may write on one (its close sends a CPU write up; said once; counted)"
            );
        });
    }
}

pub(crate) fn locked(rb: &Readback, read: bool) {
    if !read {
        add(WRITE_LOCKS, 1);
        log_write_lock(rb.start, rb.len);
        return;
    }
    let in_air = rb
        .in_air
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .front()
        .copied();
    let landed = rb.landed_sent.load(Relaxed);
    let frame = crate::Graphics::Frame::current();
    match (landed, in_air) {
        (0, None) => add(READ_NEVER, 1),
        (0, Some(_)) => add(READ_NOTHING, 1),
        (_, Some(_)) => {
            let age = frame.saturating_sub(landed - 1).clamp(1, 3);
            add(READ_IN_AIR + age as usize - 1, 1);
        }
        (_, None) => add(READ_CURRENT, 1),
    }
}

pub(crate) fn closing(rb: &Readback) {
    add(CLOSES, 1);
    let seq = rb.seq.load(Relaxed);
    let now = if (seq & 1) == 0 { title_hash(rb) } else { None };
    let Some(now) = now.filter(|_| rb.seq.load(Relaxed) == seq) else {
        add(CLOSE_NOT_JUDGED, 1);
        return;
    };
    if *rb.hash.lock().unwrap_or_else(|e| e.into_inner()) == Some(now) {
        add(CLOSE_UNCHANGED, 1);
        return;
    }
    add(CPU_WRITES, 1);
    add(CPU_WRITE_BYTES, rb.len as u64);
    if !rb
        .in_air
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_empty()
    {
        add(CPU_WRITES_IN_AIR, 1);
    }
    if !crate::Graphics::Shadow::readback_written(rb.start as u64) {
        add(CPU_WRITES_NO_COPY, 1);
    }
}

#[cfg(test)]
mod Tests {
    use super::merge_ranges;

    #[test]
    fn merge_ranges_preserves_disjoint_gaps() {
        let mut ranges = vec![(64, 96), (0, 16), (128, 160)];
        merge_ranges(&mut ranges);
        assert_eq!(ranges, vec![(0, 16), (64, 96), (128, 160)]);
    }

    #[test]
    fn merge_ranges_coalesces_adjacent_overlapping_and_contained() {
        let mut ranges = vec![
            (32, 64),
            (0, 16),
            (16, 32),
            (48, 80),
            (10, 20),
            (128, 144),
            (132, 140),
        ];
        merge_ranges(&mut ranges);
        assert_eq!(ranges, vec![(0, 80), (128, 144)]);
    }

    #[test]
    fn merge_ranges_discards_empty_and_inverted() {
        let mut ranges = vec![(16, 16), (32, 12), (4, 8), (8, 8)];
        merge_ranges(&mut ranges);
        assert_eq!(ranges, vec![(4, 8)]);

        let mut only_empty = vec![(0, 0), (10, 5)];
        merge_ranges(&mut only_empty);
        assert!(only_empty.is_empty());
    }
}
