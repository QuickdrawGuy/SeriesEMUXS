use super::*;

use std::collections::hash_map::Entry;
use std::sync::{Once, OnceLock};

pub(crate) const LARGE: u64 = 256 << 20;
const LARGE_SHIFT: u32 = LARGE.trailing_zeros();

pub(in crate::Graphics::Resources::Pieces) const TAIL: u64 = 1 << 20;

pub(in crate::Graphics::Resources::Pieces) const UNIT: u64 = 256;
const UNIT_SHIFT: u32 = UNIT.trailing_zeros();

pub(in crate::Graphics::Resources::Pieces) const UNITS: u32 = ((LARGE - TAIL) / UNIT) as u32;

pub(in crate::Graphics::Resources::Pieces) const OWN: u64 = LARGE / 2;

pub(in crate::Graphics::Resources::Pieces) const GEOMETRY_CHUNK: u64 = 1 << 20;

pub(in crate::Graphics::Resources::Pieces) const UPLOAD: u64 = 32 << 20;

pub(in crate::Graphics::Resources::Pieces) const OWN_UPLOAD: u64 = 8 << 20;

pub(in crate::Graphics::Resources::Pieces) const MOST_DEFAULT: u64 = 256 << 20;

pub(in crate::Graphics::Resources::Pieces) const MOST_SMALL_RAM: u64 = 128 << 20;

pub(in crate::Graphics::Resources::Pieces) const SMALL_RAM_THRESHOLD: u64 = 20 << 30;

#[inline(always)]
pub(in crate::Graphics::Resources::Pieces) fn upload_bound() -> u64 {
    static BOUND: OnceLock<u64> = OnceLock::new();
    *BOUND.get_or_init(init_upload_bound)
}

#[cold]
#[inline(never)]
fn init_upload_bound() -> u64 {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: POD struct initialized to zero with `dwLength` populated before the query.
    let mut mem: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    mem.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    // SAFETY: valid sized output pointer.
    if unsafe { GlobalMemoryStatusEx(&mut mem) } != 0
        && mem.ullTotalPhys > 0
        && mem.ullTotalPhys < SMALL_RAM_THRESHOLD
    {
        MOST_SMALL_RAM
    } else {
        MOST_DEFAULT
    }
}

pub(in crate::Graphics::Resources::Pieces) const REACH: usize = 1 << 16;
const REACH_SHIFT: u32 = REACH.trailing_zeros();

pub(in crate::Graphics::Resources::Pieces) static RANGE: [AtomicU64; 2] =
    [AtomicU64::new(0), AtomicU64::new(0)];

pub fn open(base: usize, len: usize) {
    let slots = (len as u64) >> LARGE_SHIFT;
    let total = slots << LARGE_SHIFT;
    RANGE[0].store(base as u64, Relaxed);
    RANGE[1].store(total, Relaxed);
    *SHADOWS.write().unwrap_or_else(|e| e.into_inner()) = vec![None; slots as usize];
    tracing::debug!(
        base = format_args!("{base:#x}"),
        len = format_args!("{total:#x}"),
        slots,
        "pieces: reserved streamed-buffer virtual slot range"
    );
}

#[cold]
pub fn not_reserved(len: usize) {
    tracing::warn!(
        len = format_args!("{len:#x}"),
        "pieces: virtual slot range reservation failed; streamed buffers fall back to title memory"
    );
}

#[inline(always)]
pub fn holds(at: u64, len: u64) -> bool {
    let _ = len;
    let base = RANGE[0].load(Relaxed);
    let size = RANGE[1].load(Relaxed);
    at.wrapping_sub(base) < size
}

pub(in crate::Graphics::Resources::Pieces) static CLASSES: [AtomicUsize; 2] =
    [AtomicUsize::new(0), AtomicUsize::new(0)];

pub fn classes(placed: usize, vertex: usize) {
    CLASSES[0].store(placed, Relaxed);
    CLASSES[1].store(vertex, Relaxed);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::Graphics::Resources::Pieces) enum Kind {
    Placed = 0,
    VertexCopy = 1,
    Other = 2,
}

#[inline(always)]
pub(in crate::Graphics::Resources::Pieces) fn kind_of(vtable: usize) -> Kind {
    if vtable == 0 {
        return Kind::Other;
    }
    if vtable == CLASSES[0].load(Relaxed) {
        Kind::Placed
    } else if vtable == CLASSES[1].load(Relaxed) {
        Kind::VertexCopy
    } else {
        Kind::Other
    }
}

pub(in crate::Graphics::Resources::Pieces) struct Piece {
    pub(in crate::Graphics::Resources::Pieces) id: u64,
    pub(in crate::Graphics::Resources::Pieces) slot: u32,
    pub(in crate::Graphics::Resources::Pieces) offset: u64,
    pub(in crate::Graphics::Resources::Pieces) len: u64,
    pub(in crate::Graphics::Resources::Pieces) system: usize,
    pub(in crate::Graphics::Resources::Pieces) used: usize,
    pub(in crate::Graphics::Resources::Pieces) object: usize,
    #[allow(dead_code)]
    pub(in crate::Graphics::Resources::Pieces) bind: u16,
    #[allow(dead_code)]
    pub(in crate::Graphics::Resources::Pieces) kind: Kind,
    pub(in crate::Graphics::Resources::Pieces) written: bool,
    pub(in crate::Graphics::Resources::Pieces) span: Option<crate::Graphics::Sparse::Span>,
}

impl Piece {
    #[inline(always)]
    pub(in crate::Graphics::Resources::Pieces) fn meets(&self, a: usize, b: usize) -> bool {
        self.system < b && a < self.system + self.used.max(1)
    }
}

pub(in crate::Graphics::Resources::Pieces) struct Buffer {
    pub(in crate::Graphics::Resources::Pieces) resource: ID3D12Resource,
    pub(in crate::Graphics::Resources::Pieces) slots: u32,
    pub(in crate::Graphics::Resources::Pieces) free: Option<BTreeMap<u32, u32>>,
    pub(in crate::Graphics::Resources::Pieces) sparse: Option<Arc<crate::Graphics::Sparse::Sparse>>,
}

pub(in crate::Graphics::Resources::Pieces) enum Rest {
    Units(u32, u32, u32, Option<crate::Graphics::Sparse::Span>),
    Own(u32),
}

pub(in crate::Graphics::Resources::Pieces) struct Upload {
    pub(in crate::Graphics::Resources::Pieces) buffer: ID3D12Resource,
    pub(in crate::Graphics::Resources::Pieces) data: *mut u8,
    pub(in crate::Graphics::Resources::Pieces) used: u64,
}

#[derive(Default)]
pub(in crate::Graphics::Resources::Pieces) struct State {
    pub(in crate::Graphics::Resources::Pieces) buffers: BTreeMap<u32, Buffer>,
    pub(in crate::Graphics::Resources::Pieces) taken: Vec<bool>,
    pub(in crate::Graphics::Resources::Pieces) pieces: BTreeMap<u64, Piece>,
    pub(in crate::Graphics::Resources::Pieces) by_system: HashMap<usize, Vec<u64>>,
    pub(in crate::Graphics::Resources::Pieces) by_object: HashMap<usize, u64>,
    pub(in crate::Graphics::Resources::Pieces) resting: VecDeque<(u64, Rest)>,
    pub(in crate::Graphics::Resources::Pieces) copies: Vec<crate::Graphics::Host::CopyUp>,
    pub(in crate::Graphics::Resources::Pieces) bytes: u64,
    pub(in crate::Graphics::Resources::Pieces) upload: Option<Upload>,
    pub(in crate::Graphics::Resources::Pieces) next_id: u64,
    pub(in crate::Graphics::Resources::Pieces) large_made: u64,
    pub(in crate::Graphics::Resources::Pieces) own_made: u64,
}

// SAFETY: D3D12 resources are free-threaded; mapped upload pointers are written
// exclusively while synchronized through `STATE` or dedicated single-owner cuts.
unsafe impl Send for State {}

pub(in crate::Graphics::Resources::Pieces) static STATE: Mutex<Option<State>> = Mutex::new(None);

pub(in crate::Graphics::Resources::Pieces) static DRAINED: Condvar = Condvar::new();

pub(in crate::Graphics::Resources::Pieces) static HAS_COPIES: AtomicBool = AtomicBool::new(false);

pub(in crate::Graphics::Resources::Pieces) static NEXT_REST: AtomicU64 = AtomicU64::new(u64::MAX);

#[derive(Default)]
pub(in crate::Graphics::Resources::Pieces) struct SettledDrops {
    #[allow(dead_code)]
    pub(in crate::Graphics::Resources::Pieces) buffers: Vec<Buffer>,
    #[allow(dead_code)]
    pub(in crate::Graphics::Resources::Pieces) shadows: Vec<Arc<Shadow>>,
}

#[inline]
pub(in crate::Graphics::Resources::Pieces) fn state()
-> std::sync::MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

pub(in crate::Graphics::Resources::Pieces) static SHADOWS: RwLock<Vec<Option<Arc<Shadow>>>> =
    RwLock::new(Vec::new());

#[inline(always)]
pub(in crate::Graphics::Resources::Pieces) fn slot_of(address: u64) -> u32 {
    ((address - RANGE[0].load(Relaxed)) >> LARGE_SHIFT) as u32
}

#[inline(always)]
pub(in crate::Graphics::Resources::Pieces) fn slot_address(slot: u32) -> u64 {
    RANGE[0].load(Relaxed) + (u64::from(slot) << LARGE_SHIFT)
}

impl State {
    #[inline]
    pub(in crate::Graphics::Resources::Pieces) fn at(&self, address: u64) -> Option<(&u64, &Piece)> {
        self.pieces
            .range(..=address)
            .next_back()
            .filter(|(a, p)| address < **a + p.len.max(UNIT))
    }

    pub(in crate::Graphics::Resources::Pieces) fn meeting(&self, a: usize, b: usize) -> Vec<u64> {
        if self.by_system.is_empty() {
            return Vec::new();
        }
        let part_lo = a >> REACH_SHIFT;
        let part_hi = (b.max(a + 1) - 1) >> REACH_SHIFT;
        let mut found = Vec::new();
        for part in part_lo..=part_hi {
            let Some(bucket) = self.by_system.get(&part) else {
                continue;
            };
            for &address in bucket {
                if self.pieces.get(&address).is_some_and(|p| p.meets(a, b)) {
                    found.push(address);
                }
            }
        }
        if found.len() > 1 {
            found.sort_unstable();
            found.dedup();
        }
        found
    }

    pub(in crate::Graphics::Resources::Pieces) fn settle(&mut self) -> SettledDrops {
        let mut dropped = SettledDrops::default();
        if self.resting.is_empty() {
            if NEXT_REST.load(Relaxed) != u64::MAX {
                NEXT_REST.store(u64::MAX, Release);
            }
            return dropped;
        }

        let finished = crate::Graphics::Host::submissions().1;
        let mut settled_count = 0u64;
        let mut retired_own: Vec<(u32, u32)> = Vec::new();

        while self.resting.front().is_some_and(|r| r.0 <= finished) {
            let Some((_, rest)) = self.resting.pop_front() else {
                break;
            };
            settled_count += 1;
            match rest {
                Rest::Units(slot, first, n, span) => {
                    if let Some(free) = self.buffers.get_mut(&slot).and_then(|b| b.free.as_mut()) {
                        give(free, first, n);
                    }
                    drop(span);
                }
                Rest::Own(slot) => {
                    if let Some(buf) = self.buffers.remove(&slot) {
                        let span_slots = buf.slots;
                        for s in slot..slot + span_slots {
                            self.taken[s as usize] = false;
                        }
                        retired_own.push((slot, span_slots));
                        dropped.buffers.push(buf);
                    }
                }
            }
        }

        if settled_count > 0 {
            add(SETTLED, settled_count);
        }

        // Batch all shadow removals under one `SHADOWS` write lock, then notify staging
        // after releasing the lock.
        if !retired_own.is_empty() {
            {
                let mut shadows = SHADOWS.write().unwrap_or_else(|e| e.into_inner());
                for &(slot, span_slots) in &retired_own {
                    for s in slot..slot + span_slots {
                        if let Some(entry) = shadows.get_mut(s as usize)
                            && let Some(old) = entry.take()
                        {
                            dropped.shadows.push(old);
                        }
                    }
                }
            }
            for &(slot, span_slots) in &retired_own {
                let start = slot_address(slot);
                crate::Graphics::Descriptor::Stage::changed(
                    start,
                    start + (u64::from(span_slots) << LARGE_SHIFT),
                );
            }
        }

        if self.resting.is_empty() && self.resting.capacity() > 256 {
            self.resting.shrink_to(64);
        }

        let next_front = self.resting.front().map_or(u64::MAX, |r| r.0);
        if NEXT_REST.load(Relaxed) != next_front {
            NEXT_REST.store(next_front, Release);
        }
        dropped
    }

    pub(in crate::Graphics::Resources::Pieces) fn free_slots(&self, n: u32) -> Option<u32> {
        let need = n as usize;
        if need == 1 {
            return self.taken.iter().position(|&used| !used).map(|i| i as u32);
        }
        if need == 0 {
            return self.taken.iter().position(|&used| used).map(|i| i as u32 + 1);
        }
        let mut pos = 0usize;
        while pos + need <= self.taken.len() {
            let rel_free = self.taken[pos..].iter().position(|&used| !used)?;
            let start = pos + rel_free;
            if start + need > self.taken.len() {
                return None;
            }
            match self.taken[start..start + need].iter().rposition(|&used| used) {
                None => return Some(start as u32),
                Some(last_used) => pos = start + last_used + 1,
            }
        }
        None
    }

    pub(in crate::Graphics::Resources::Pieces) fn new_buffer(
        &mut self,
        slots: u32,
        size: u64,
        large: bool,
    ) -> Option<u32> {
        if self.taken.is_empty() {
            self.taken = vec![false; (RANGE[1].load(Relaxed) >> LARGE_SHIFT) as usize];
        }
        let Some(slot) = self.free_slots(slots) else {
            add(NO_SLOT, 1);
            said_once(
                &SAID_SLOTS,
                "pieces: their address range is full; buffers made from now on are served from title memory (said once; counted)",
            );
            return None;
        };
        let host = crate::Graphics::Host::host()?;

        let sparse = if large {
            let sparse = crate::Graphics::Sparse::Sparse::new(
                size,
                GEOMETRY_CHUNK,
                windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_STATE_COMMON,
                crate::Graphics::Sparse::Class::Geometry,
            );
            if sparse.is_none() {
                crate::Graphics::Sparse::whole(crate::Graphics::Sparse::Class::Geometry);
            }
            sparse
        } else {
            None
        };
        let resource = match &sparse {
            Some(s) => {
                crate::Graphics::Host::note_buffer(
                    "streamed geometry's pieces, reserved",
                    s.resource(),
                    size,
                );
                Some(s.resource().clone())
            }
            None => host.uav_buffer(crate::Graphics::HostMemory::Pool::Geometry, size),
        };
        let Some(resource) = resource else {
            add(NO_BUFFER, 1);
            said_once(
                &SAID_BUFFER,
                "pieces: no buffer on the card for more pieces; buffers made from now on are served from title memory (said once; counted)",
            );
            return None;
        };

        let start = slot_address(slot);
        crate::Graphics::Host::name(&resource, || {
            format!(
                "pieces {start:#x}+{size:#x}, {}",
                if large { "large" } else { "a piece's own" }
            )
        });

        let mut shadow = Some(Arc::new(Shadow::pieces(resource.clone(), start, size)));
        {
            let mut shadows = SHADOWS.write().unwrap_or_else(|e| e.into_inner());
            for s in slot..slot + slots {
                self.taken[s as usize] = true;
                if let Some(entry) = shadows.get_mut(s as usize) {
                    *entry = if s + 1 == slot + slots {
                        shadow.take()
                    } else {
                        shadow.clone()
                    };
                }
            }
        }
        drop(shadow);
        crate::Graphics::Descriptor::Stage::changed(start, start + (u64::from(slots) << LARGE_SHIFT));

        let free = large.then(|| BTreeMap::from([(0, UNITS)]));
        self.buffers.insert(
            slot,
            Buffer {
                resource,
                slots,
                free,
                sparse,
            },
        );
        if large {
            self.large_made += 1;
            add(LARGE_MADE, 1);
        } else {
            self.own_made += 1;
            add(OWN_MADE, 1);
        }
        Some(slot)
    }

    pub(in crate::Graphics::Resources::Pieces) fn room(
        &mut self,
        len: u64,
    ) -> Option<(u32, u64, Option<crate::Graphics::Sparse::Span>)> {
        if len > OWN {
            let size = (len + TAIL).next_multiple_of(1 << 16);
            let slot = self.new_buffer(size.div_ceil(LARGE) as u32, size, false)?;
            return Some((slot, 0, None));
        }

        let n = (len >> UNIT_SHIFT) as u32;
        for (&slot, buf) in &mut self.buffers {
            let Some(free) = buf.free.as_mut() else {
                continue;
            };
            if let Some(first) = take_units(free, n) {
                let offset = u64::from(first) << UNIT_SHIFT;
                let span = match &buf.sparse {
                    Some(sparse) => match sparse.span(offset, len) {
                        Some(span) => Some(span),
                        None => {
                            give(free, first, n);
                            add(NO_BUFFER, 1);
                            return None;
                        }
                    },
                    None => None,
                };
                return Some((slot, offset, span));
            }
        }

        let slot = self.new_buffer(1, LARGE, true)?;
        let buf = self.buffers.get_mut(&slot)?;
        let free = buf.free.as_mut()?;
        let first = take_units(free, n)?;
        let offset = u64::from(first) << UNIT_SHIFT;
        let span = match &buf.sparse {
            Some(sparse) => match sparse.span(offset, len) {
                Some(span) => Some(span),
                None => {
                    give(free, first, n);
                    add(NO_BUFFER, 1);
                    return None;
                }
            },
            None => None,
        };
        Some((slot, offset, span))
    }

    pub(in crate::Graphics::Resources::Pieces) fn release(&mut self, address: u64) {
        let Some(p) = self.pieces.remove(&address) else {
            return;
        };
        crate::Graphics::Descriptor::Stage::left(address, address + p.len.max(1));

        let part_lo = p.system >> REACH_SHIFT;
        let part_hi = (p.system + p.used.max(1) - 1) >> REACH_SHIFT;
        for part in part_lo..=part_hi {
            if let Entry::Occupied(mut entry) = self.by_system.entry(part) {
                let bucket = entry.get_mut();
                let mut i = 0;
                while i < bucket.len() {
                    if bucket[i] == address {
                        bucket.swap_remove(i);
                    } else {
                        i += 1;
                    }
                }
                if bucket.is_empty() {
                    entry.remove();
                }
            }
        }

        if let Entry::Occupied(entry) = self.by_object.entry(p.object)
            && *entry.get() == address
        {
            entry.remove();
        }

        let started = crate::Graphics::Host::submissions().0;
        let own = self.buffers.get(&p.slot).is_some_and(|b| b.free.is_none());
        let rest = if own {
            Rest::Own(p.slot)
        } else {
            Rest::Units(
                p.slot,
                (p.offset >> UNIT_SHIFT) as u32,
                (p.len >> UNIT_SHIFT) as u32,
                p.span,
            )
        };
        let was_empty = self.resting.is_empty();
        self.resting.push_back((started, rest));
        if was_empty && NEXT_REST.load(Relaxed) != started {
            NEXT_REST.store(started, Release);
        }
    }

    #[inline]
    pub(in crate::Graphics::Resources::Pieces) fn cut(
        &mut self,
        len: u64,
        made: Option<Made>,
    ) -> Result<(Cut, Option<Made>), Want> {
        if len > OWN_UPLOAD {
            return match made {
                Some(Made::Own(buffer, data)) => Ok(((buffer, 0, data), None)),
                _ => Err(Want::Own(len)),
            };
        }
        let len16 = len.next_multiple_of(16);
        let spare = if self.upload.as_ref().is_none_or(|a| a.used + len16 > UPLOAD) {
            match made {
                Some(Made::Upload(a)) => self.upload.replace(a).map(Made::Upload),
                _ => return Err(Want::Upload),
            }
        } else {
            made
        };
        let a = self.upload.as_mut().ok_or(Want::Upload)?;
        let at = a.used;
        a.used += len16;
        // SAFETY: `at + len16 <= UPLOAD`, so `data.add(at)` stays within the mapped upload buffer.
        Ok((
            (a.buffer.clone(), at, unsafe { a.data.add(at as usize) }),
            spare,
        ))
    }
}

pub(in crate::Graphics::Resources::Pieces) enum Want {
    Own(u64),
    Upload,
}

pub(in crate::Graphics::Resources::Pieces) enum Made {
    Own(ID3D12Resource, *mut u8),
    Upload(Upload),
}

pub(in crate::Graphics::Resources::Pieces) type Cut = (ID3D12Resource, u64, *mut u8);

pub(in crate::Graphics::Resources::Pieces) fn make_upload(want: Want) -> Option<Made> {
    let host = crate::Graphics::Host::host()?;
    Some(match want {
        Want::Own(len) => {
            let (buffer, data) =
                host.upload_buffer(crate::Graphics::HostMemory::Pool::Upload, len)?;
            Made::Own(buffer, data)
        }
        Want::Upload => {
            let (buffer, data) =
                host.upload_buffer(crate::Graphics::HostMemory::Pool::Upload, UPLOAD)?;
            crate::Graphics::Host::name(&buffer, || "the pieces' upload memory".into());
            Made::Upload(Upload {
                buffer,
                data,
                used: 0,
            })
        }
    })
}

pub(in crate::Graphics::Resources::Pieces) fn upload(len: u64) -> Option<Cut> {
    // Dedicated large uploads do not touch `State`; bypass locking `STATE` completely.
    if len > OWN_UPLOAD {
        return match make_upload(Want::Own(len))? {
            Made::Own(buffer, data) => Some((buffer, 0, data)),
            Made::Upload(_) => None,
        };
    }

    let want = {
        let mut g = state();
        match g.get_or_insert_with(State::default).cut(len, None) {
            Ok((cut, _)) => return Some(cut),
            Err(want) => want,
        }
    };
    let made = make_upload(want)?;
    let (cut, spare) = {
        let mut g = state();
        let res = g.get_or_insert_with(State::default).cut(len, Some(made));
        drop(g);
        res.ok()?
    };
    drop(spare);
    Some(cut)
}

#[inline]
pub(in crate::Graphics::Resources::Pieces) fn take_units(
    free: &mut BTreeMap<u32, u32>,
    n: u32,
) -> Option<u32> {
    let (&first, &len) = free.iter().find(|&(_, &len)| len >= n)?;
    free.remove(&first);
    if len > n {
        free.insert(first + n, len - n);
    }
    Some(first)
}

#[inline]
pub(in crate::Graphics::Resources::Pieces) fn give(
    free: &mut BTreeMap<u32, u32>,
    first: u32,
    mut n: u32,
) {
    if let Some(right_len) = free.remove(&(first + n)) {
        n += right_len;
    }
    if let Some((&left_start, left_len)) = free.range_mut(..first).next_back()
        && left_start + *left_len == first
    {
        *left_len += n;
        return;
    }
    free.insert(first, n);
}

pub(in crate::Graphics::Resources::Pieces) static SAID_SLOTS: Once = Once::new();

pub(in crate::Graphics::Resources::Pieces) static SAID_BUFFER: Once = Once::new();

pub(in crate::Graphics::Resources::Pieces) static SAID_UPLOAD: Once = Once::new();

#[inline]
pub(in crate::Graphics::Resources::Pieces) fn said_once(once: &'static Once, text: &'static str) {
    if !once.is_completed() {
        log_said_once(once, text);
    }
}

#[cold]
#[inline(never)]
fn log_said_once(once: &'static Once, text: &'static str) {
    once.call_once(|| tracing::warn!("{text}"));
}