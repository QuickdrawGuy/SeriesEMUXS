use super::*;

pub(crate) struct Shadow {
    pub(crate) buffer: ID3D12Resource,

    pub(in crate::Graphics::Lighting::Shadow) host_shape: std::sync::OnceLock<(
        u64,
        windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_FLAGS,
    )>,
    pub(in crate::Graphics::Lighting::Shadow) data: *mut u8,
    pub(in crate::Graphics::Lighting::Shadow) gpu: u64,

    pub(in crate::Graphics::Lighting::Shadow) start: u64,
    pub(in crate::Graphics::Lighting::Shadow) len: u64,

    pub(in crate::Graphics::Lighting::Shadow) copied: Mutex<Vec<u64>>,

    pub(in crate::Graphics::Lighting::Shadow) watched: AtomicU8,

    pub(in crate::Graphics::Lighting::Shadow) pending: Mutex<Pending>,

    pub(in crate::Graphics::Lighting::Shadow) flights: Mutex<Flights>,

    pub(in crate::Graphics::Lighting::Shadow) before: Mutex<Option<Vec<u8>>>,

    pub(in crate::Graphics::Lighting::Shadow) used: AtomicU64,

    pub(in crate::Graphics::Lighting::Shadow) asked: [AtomicU64; 2],

    pub(in crate::Graphics::Lighting::Shadow) unsized_asks: AtomicU64,

    pub(in crate::Graphics::Lighting::Shadow) id: u64,

    pub(in crate::Graphics::Lighting::Shadow) card: Option<Card>,

    pub(in crate::Graphics::Lighting::Shadow) seen: AtomicU64,

    pub(in crate::Graphics::Lighting::Shadow) window: bool,

    pub(in crate::Graphics::Lighting::Shadow) mapped: bool,

    pub(in crate::Graphics::Lighting::Shadow) owned: bool,

    pub(in crate::Graphics::Lighting::Shadow) skip_taken: bool,

    pub(in crate::Graphics::Lighting::Shadow) taken: bool,

    pub(in crate::Graphics::Lighting::Shadow) pieces: bool,

    pub(in crate::Graphics::Lighting::Shadow) fed: bool,

    pub(in crate::Graphics::Lighting::Shadow) lines: Option<Lines>,
    pub(in crate::Graphics::Lighting::Shadow) slab: Option<crate::Graphics::OwnedSlab::Placed>,

    pub(in crate::Graphics::Lighting::Shadow) uploaded: Option<Arc<crate::Graphics::BufferObjects::Object>>,

    pub(in crate::Graphics::Lighting::Shadow) readback: Option<Arc<crate::Graphics::CopyBack::Readbacks::Readback>>,

    pub(in crate::Graphics::Lighting::Shadow) uma: Option<(windows::Win32::Graphics::Direct3D12::ID3D12Heap, u64, bool)>,

    pub(in crate::Graphics::Lighting::Shadow) held: crate::Graphics::Finals::Held,
}

pub(in crate::Graphics::Lighting::Shadow) struct Lines {
    pub(in crate::Graphics::Lighting::Shadow) heap: windows::Win32::Graphics::Direct3D12::ID3D12Heap,

    pub(in crate::Graphics::Lighting::Shadow) bytes: u64,

    pub(in crate::Graphics::Lighting::Shadow) made: Mutex<Vec<(u64, ID3D12Resource)>>,
}

pub(in crate::Graphics::Lighting::Shadow) struct Card {
    pub(in crate::Graphics::Lighting::Shadow) staging: ID3D12Resource,

    pub(in crate::Graphics::Lighting::Shadow) before: Mutex<Option<ID3D12Resource>>,

    pub(in crate::Graphics::Lighting::Shadow) dirty: Mutex<Vec<(usize, usize)>>,

    pub(in crate::Graphics::Lighting::Shadow) sent: Mutex<Vec<(usize, usize, u64)>>,

    pub(in crate::Graphics::Lighting::Shadow) size: u64,
}

pub(crate) static SMALL: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

pub(crate) static MERGE_SETTLES: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

pub(in crate::Graphics::Lighting::Shadow) const CARD_LEAST: u64 = 1 << 20;

pub(in crate::Graphics::Lighting::Shadow) const CARD_MOST: u64 = 1024 << 20;

pub(in crate::Graphics::Lighting::Shadow) fn total_physical_ram() -> u64 {
    static TOTAL: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *TOTAL.get_or_init(|| {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        // SAFETY: plain data filled by the Win32 call.
        let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
        m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        // SAFETY: sized structure.
        if unsafe { GlobalMemoryStatusEx(&mut m) } != 0 {
            m.ullTotalPhys
        } else {
            0
        }
    })
}

pub(in crate::Graphics::Lighting::Shadow) fn card_most_for(total_phys: u64, vram_budget: Option<u64>) -> u64 {
    const GIB: u64 = 1 << 30;
    const LOW_RAM: u64 = 20 << 30;
    const VRAM_6_5_GIB: u64 = (6 << 30) + (512 << 20);
    const VRAM_9_GIB: u64 = 9 * GIB;
    const LOW_CARD_MOST: u64 = 384 << 20;
    const TINY_VRAM_MOST: u64 = 256 << 20;

    let ram_cap = if total_phys != 0 && total_phys < LOW_RAM {
        LOW_CARD_MOST
    } else {
        CARD_MOST
    };
    let vram_cap = match vram_budget {
        Some(b) if b > 0 && b <= VRAM_6_5_GIB => TINY_VRAM_MOST,
        Some(b) if b > 0 && b <= VRAM_9_GIB => LOW_CARD_MOST,
        _ => CARD_MOST,
    };
    ram_cap.min(vram_cap)
}

pub(in crate::Graphics::Lighting::Shadow) static CARD_BYTES: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

pub(in crate::Graphics::Lighting::Shadow) static CARDED: Mutex<Vec<std::sync::Weak<Shadow>>> = Mutex::new(Vec::new());

pub(crate) static CARD_STATS: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];

pub(crate) fn card_stats() -> [u64; 10] {
    let mut out = [0u64; 10];
    for (i, stat) in CARD_STATS.iter().enumerate() {
        out[i] = stat.swap(0, Ordering::Relaxed);
    }
    out[7] = CARDED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .filter(|w| w.strong_count() > 0)
        .count() as u64;
    out[8] = CARD_BYTES[0].load(Ordering::Relaxed);
    out[9] = CARD_BYTES[1].load(Ordering::Relaxed);
    out
}

pub(crate) fn card_hash_bytes(size: u64) -> u64 {
    (size / PIECE as u64 + 2) * 16
}

pub(in crate::Graphics::Lighting::Shadow) fn card_for(size: u64) -> Option<ID3D12Resource> {
    let vram_budget = crate::Graphics::CardMemory::figures().map(|f| f.budget);
    let (least, most) = (CARD_LEAST, card_most_for(total_physical_ram(), vram_budget));
    if size < least || size >= 1 << 30 {
        return None;
    }
    let host = host()?;
    if !host.card_ready() {
        return None;
    }

    if !crate::Graphics::CardMemory::may_place(size) {
        return None;
    }
    if CARD_BYTES[0].fetch_add(size, Ordering::Relaxed) + size > most {
        CARD_BYTES[0].fetch_sub(size, Ordering::Relaxed);
        return None;
    }
    let buffer = host.uav_buffer(crate::Graphics::HostMemory::Pool::Copies, size);
    if buffer.is_none() {
        CARD_BYTES[0].fetch_sub(size, Ordering::Relaxed);
    }
    buffer
}

pub(in crate::Graphics::Lighting::Shadow) const WINDOW_MAPPED_MOST: u64 = 4096 << 20;

pub(in crate::Graphics::Lighting::Shadow) fn window_mapped_override() -> Option<u64> {
    static OVERRIDE: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
    *OVERRIDE.get_or_init(|| {
        let mb = crate::System::LaunchOptions::Var(crate::System::LaunchOptions::LaunchOption::WindowsBarMb)
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())?;
        let bytes = mb.min(16_384) << 20;
        tracing::info!(
            "shadow: mapped window cap {} MiB",
            bytes >> 20
        );
        Some(bytes)
    })
}

pub(in crate::Graphics::Lighting::Shadow) fn window_mapped_most_for(budget: Option<u64>) -> u64 {
    const GIB: u64 = 1 << 30;
    match budget {
        Some(b) if b <= 9 * GIB => 256 << 20,
        Some(b) if b <= 13 * GIB => 1024 << 20,
        Some(b) if b <= 18 * GIB => 1536 << 20,
        Some(_) => WINDOW_MAPPED_MOST,
        None => 1024 << 20,
    }
}

pub(in crate::Graphics::Lighting::Shadow) fn window_mapped_most() -> u64 {
    window_mapped_override()
        .unwrap_or_else(|| window_mapped_most_for(crate::Graphics::CardMemory::figures().map(|f| f.budget)))
}

pub(crate) static MAPPED: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

pub(crate) static MAPPED_READ: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

pub(in crate::Graphics::Lighting::Shadow) fn mapped_read(caller: usize, bytes: usize) {
    MAPPED_READ[caller].fetch_add(bytes as u64, Ordering::Relaxed);
}

pub(crate) static RACE: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];

pub(crate) fn race(kind: usize, what: impl FnOnce() -> String) {
    let n = RACE[kind].fetch_add(1, Ordering::Relaxed);
    static SAID: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];
    if kind != 6 && SAID[kind].fetch_add(1, Ordering::Relaxed) < 8 {
        tracing::warn!(
            kind,
            count = n + 1,
            "shader-written bytes at risk: {}",
            what()
        );
    }
}

pub(in crate::Graphics::Lighting::Shadow) fn window_mapped_for(size: u64) -> Option<(ID3D12Resource, *mut u8)> {
    let host = host()?;
    let room = crate::Graphics::CardMemory::may_place(size);
    let limit = window_mapped_most();
    if !room || MAPPED[0].fetch_add(size, Ordering::Relaxed) + size > limit {
        if room {
            MAPPED[0].fetch_sub(size, Ordering::Relaxed);
        }
        MAPPED[2].fetch_add(1, Ordering::Relaxed);
        return None;
    }
    let made = host.card_mapped_buffer_as(crate::Graphics::HostMemory::Pool::Copies, size, true);
    if made.is_none() {
        MAPPED[0].fetch_sub(size, Ordering::Relaxed);
    } else {
        MAPPED[1].fetch_add(1, Ordering::Relaxed);
    }
    made
}

pub(crate) fn card_dirty(sent_as: u64) -> Vec<(Arc<Shadow>, Vec<(usize, usize)>)> {
    let mut out = Vec::new();
    let mut carded = CARDED.lock().unwrap_or_else(|e| e.into_inner());
    let fetched = RELAY_FETCHED.load(Ordering::Acquire);
    carded.retain(|weak| {
        let Some(shadow) = weak.upgrade() else {
            return false;
        };
        let ranges = shadow
            .card
            .as_ref()
            .map(|c| {
                let mut dirty = c.dirty.lock().unwrap_or_else(|e| e.into_inner());
                let ranges = std::mem::take(&mut *dirty);
                let mut sent = c.sent.lock().unwrap_or_else(|e| e.into_inner());
                sent.retain(|s| s.2 > fetched);
                sent.extend(ranges.iter().map(|&(a, b)| (a, b, sent_as)));
                ranges
            })
            .unwrap_or_default();
        if !ranges.is_empty() {
            out.push((shadow, joined(ranges)));
        }
        true
    });
    out
}

pub(crate) fn joined(mut ranges: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    ranges.sort_unstable();
    let mut out: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
    for (from, to) in ranges {
        match out.last_mut() {
            Some(last) if from <= last.1 => last.1 = last.1.max(to),
            _ => out.push((from, to)),
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CardSpan {
    pub(crate) from: u32,
    pub(crate) to: u32,
    pub(crate) first: u32,
    pub(crate) pieces: u32,
    pub(crate) skew: u32,
}

pub(in crate::Graphics::Lighting::Shadow) fn card_span_of(start: usize, from: usize, to: usize) -> CardSpan {
    let pieces = pieces_of(start, from, to);
    CardSpan {
        from: from as u32,
        to: to as u32,
        first: pieces.start as u32,
        pieces: pieces.len() as u32,
        skew: (start % PIECE) as u32,
    }
}

pub(in crate::Graphics::Lighting::Shadow) fn card_piece_of(start: usize, len: usize, span: &CardSpan, i: u32) -> (usize, usize) {
    let (lo, hi) = piece_at(start, len, (span.first + i) as usize);
    (lo.max(span.from as usize), hi.min(span.to as usize))
}

pub(in crate::Graphics::Lighting::Shadow) static PREPARED: AtomicU64 = AtomicU64::new(0);

pub(crate) fn preparing(number: u64) {
    PREPARED.store(number, Ordering::Relaxed);
}

pub(in crate::Graphics::Lighting::Shadow) static RELAY_FETCHED: AtomicU64 = AtomicU64::new(0);

pub(crate) fn relay_fetched(number: u64) {
    RELAY_FETCHED.fetch_max(number, Ordering::AcqRel);
}

#[derive(Default)]
pub(in crate::Graphics::Lighting::Shadow) struct Pending {
    pub(in crate::Graphics::Lighting::Shadow) list: Vec<(usize, usize)>,
    pub(in crate::Graphics::Lighting::Shadow) set: std::collections::HashSet<(usize, usize)>,
    pub(in crate::Graphics::Lighting::Shadow) closed: std::collections::HashSet<(usize, usize)>,
}

impl Pending {
    pub(in crate::Graphics::Lighting::Shadow) fn contains(&self, range: &(usize, usize)) -> bool {
        self.set.contains(range)
    }

    pub(in crate::Graphics::Lighting::Shadow) fn push(&mut self, range: (usize, usize)) {
        if self.set.insert(range) {
            self.list.push(range);
        }
    }

    pub(in crate::Graphics::Lighting::Shadow) fn retain(&mut self, mut keep: impl FnMut(&(usize, usize)) -> bool) {
        let (set, closed) = (&mut self.set, &mut self.closed);
        self.list.retain(|r| {
            let kept = keep(r);
            if !kept {
                set.remove(r);
                closed.remove(r);
            }
            kept
        });
    }

    pub(in crate::Graphics::Lighting::Shadow) fn closed(&self, range: &(usize, usize)) -> bool {
        !self.closed.is_empty() && self.closed.contains(range)
    }
}

impl std::ops::Deref for Pending {
    type Target = [(usize, usize)];
    fn deref(&self) -> &[(usize, usize)] {
        &self.list
    }
}

#[derive(Default)]
pub(in crate::Graphics::Lighting::Shadow) struct Flights(pub(in crate::Graphics::Lighting::Shadow) std::collections::HashMap<(usize, usize), (u32, u64)>);

impl Flights {
    pub(in crate::Graphics::Lighting::Shadow) fn declare(&mut self, range: (usize, usize), number: u64) {
        let f = self.0.entry(range).or_insert((0, 0));
        if f.0 == 0 || f.1 != number {
            f.0 += 1;
            f.1 = number;
        }
    }

    pub(in crate::Graphics::Lighting::Shadow) fn done(&mut self, ranges: &[(usize, usize)]) -> Vec<(usize, usize)> {
        let mut free = Vec::new();
        for range in ranges {
            match self.0.get_mut(range) {
                Some(f) => {
                    f.0 = f.0.saturating_sub(1);
                    if f.0 == 0 {
                        self.0.remove(range);
                        free.push(*range);
                    }
                }

                None => free.push(*range),
            }
        }
        free
    }
}

pub(in crate::Graphics::Lighting::Shadow) fn merge_piece(
    now: &[u8],
    was: &[u8],
    title: &mut [u8],
    at: usize,
    runs: &mut Vec<(usize, usize)>,
) {
    for (a, n) in changed_runs(now, was) {
        let (card, title) = (&now[a..a + n], &mut title[a..a + n]);
        if title != card {
            title.copy_from_slice(card);
            runs.push((at + a, n));
        }
    }
}

pub(in crate::Graphics::Lighting::Shadow) fn store_runs(start: usize, bytes: &[u8], runs: &[(usize, usize)]) -> usize {
    let (Some(&(first, _)), Some(&(last, n))) = (runs.first(), runs.last()) else {
        return 0;
    };
    crate::Graphics::Watch::our_write(start + first, last + n - first, || {
        for &(a, n) in runs {
            crate::Graphics::Host::write_mapped((start + a) as *mut u8, bytes[a..a + n].as_ptr(), n);
        }
    });
    let stored: usize = runs.iter().map(|&(_, n)| n).sum();
    stored
}

pub(crate) fn outside(
    from: usize,
    to: usize,
    mut skip: Vec<(usize, usize)>,
) -> Vec<(usize, usize)> {
    skip.sort_unstable();
    let mut out = Vec::new();
    let mut at = from;
    for (a, b) in skip {
        if b <= at {
            continue;
        }
        if a >= to {
            break;
        }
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

pub(in crate::Graphics::Lighting::Shadow) static POOL: Mutex<Vec<Vec<u8>>> = Mutex::new(Vec::new());

pub(in crate::Graphics::Lighting::Shadow) fn pooled(n: usize) -> Vec<u8> {
    let mut pool = POOL.lock().unwrap_or_else(|e| e.into_inner());
    let most = n.saturating_mul(4).max(1 << 20);
    let fit = pool
        .iter()
        .enumerate()
        .filter(|(_, v)| v.capacity() >= n && v.capacity() <= most)
        .min_by_key(|(_, v)| v.capacity())
        .map(|(i, _)| i);
    let mut v = match fit {
        Some(i) => pool.swap_remove(i),
        None => Vec::with_capacity(n),
    };
    v.clear();
    v
}

pub(in crate::Graphics::Lighting::Shadow) fn snapshot_pool_kept_for(total_phys: u64) -> usize {
    const GIB: u64 = 1 << 30;
    if total_phys == 0 {
        return 256 << 20;
    }
    if total_phys < 20 * GIB {
        128 << 20
    } else if total_phys < 48 * GIB {
        256 << 20
    } else {
        512 << 20
    }
}

pub(in crate::Graphics::Lighting::Shadow) const SNAPSHOT_POOL_KEPT: usize = 64 << 20;

pub(in crate::Graphics::Lighting::Shadow) fn give_back(v: Vec<u8>) {
    let _ = snapshot_pool_kept_for(total_physical_ram());
    if v.capacity() == 0 || v.capacity() > SNAPSHOT_POOL_KEPT {
        return;
    }
    let dropped = {
        let mut pool = POOL.lock().unwrap_or_else(|e| e.into_inner());
        pool.push(v);
        pool.sort_by_key(|v| std::cmp::Reverse(v.capacity()));
        let mut dropped = if pool.len() > 8 {
            pool.drain(8..).collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        let mut total = 0usize;
        let mut i = 0;
        while i < pool.len() {
            let next = total.saturating_add(pool[i].capacity());
            if next <= SNAPSHOT_POOL_KEPT {
                total = next;
                i += 1;
            } else {
                dropped.push(pool.remove(i));
            }
        }
        dropped
    };
    drop(dropped);
}

pub(in crate::Graphics::Lighting::Shadow) const NOT_WATCHED: u8 = 2;

pub(in crate::Graphics::Lighting::Shadow) const DIFF_CHUNK: usize = 32;

pub(in crate::Graphics::Lighting::Shadow) fn first_difference(a: &[u8], b: &[u8]) -> Option<usize> {
    let len = a.len().min(b.len());
    let (a_chunks, a_tail) = a[..len].as_chunks::<DIFF_CHUNK>();
    let (b_chunks, b_tail) = b[..len].as_chunks::<DIFF_CHUNK>();
    let (offset, a, b) = match a_chunks.iter().zip(b_chunks).position(|(x, y)| x != y) {
        Some(i) => (i * DIFF_CHUNK, &a_chunks[i][..], &b_chunks[i][..]),
        None => (len - a_tail.len(), a_tail, b_tail),
    };
    a.iter()
        .zip(b)
        .position(|(x, y)| x != y)
        .map(|i| offset + i)
}
