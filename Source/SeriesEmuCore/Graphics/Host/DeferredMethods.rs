use super::*;

pub(in crate::Graphics::Host) enum Step {
    Copy(usize, usize, usize, StepFrom),

    Fill(usize, usize, usize, StepFrom),

    Refresh(
        std::sync::Arc<crate::Graphics::Shadow::Shadow>,
        usize,
        usize,
        Ask,
    ),

    Run(Box<dyn Fn() + Send>),

    Host(Box<dyn Fn() + Send>),

    HostRead(usize, usize, Box<dyn Fn() + Send>),

    GpuWrite(std::sync::Arc<crate::Graphics::Shadow::Shadow>, usize, usize),

    Exact(
        std::sync::Arc<crate::Graphics::Shadow::Shadow>,
        usize,
        usize,
        Ask,
    ),
}

#[derive(Default)]
pub(in crate::Graphics::Host) struct Deferred {
    pub(in crate::Graphics::Host) copies: Vec<Step>,
    pub(in crate::Graphics::Host) uploads: Vec<ID3D12Resource>,

    pub(in crate::Graphics::Host) upload_bytes: u64,

    pub(in crate::Graphics::Host) kept: Vec<windows::core::IUnknown>,

    pub(in crate::Graphics::Host) kept_ids: FastSet<usize>,

    pub(in crate::Graphics::Host) copies_held: FastMap<usize, std::sync::Arc<crate::Graphics::Shadow::Shadow>>,

    pub(in crate::Graphics::Host) held: Vec<Box<dyn std::any::Any + Send>>,

    pub(in crate::Graphics::Host) refreshed: FastSet<(usize, usize, usize)>,

    pub(in crate::Graphics::Host) textures: FastSet<usize>,

    pub(in crate::Graphics::Host) writes: Vec<(usize, crate::Graphics::Queue::Written, usize)>,

    pub(in crate::Graphics::Host) backs: Vec<(ID3D12Resource, usize, [usize; 3])>,

    pub(in crate::Graphics::Host) wrote: FastMap<usize, std::sync::Arc<crate::Graphics::Resource::HostTexture>>,

    pub(in crate::Graphics::Host) texture_backs: Vec<crate::Graphics::CopyBack::Back>,

    pub(in crate::Graphics::Host) readbacks: Vec<(std::sync::Arc<crate::Graphics::Shadow::Shadow>, usize, usize)>,

    pub(in crate::Graphics::Host) readback_backs: Vec<crate::Graphics::CopyBack::Readbacks::Back>,

    pub(in crate::Graphics::Host) budget_zeroed: bool,

    pub(in crate::Graphics::Host) indirect_used: u64,

    pub(in crate::Graphics::Host) open_uses: Vec<std::sync::Arc<crate::Graphics::BufferObjects::Object>>,

    pub(in crate::Graphics::Host) at_close: crate::Graphics::FillClose::AtClose,



    pub(in crate::Graphics::Host) ends_at_write: bool,
}

impl Deferred {
    pub(in crate::Graphics::Host) fn hold_upload(&mut self, buffer: ID3D12Resource, size: u64) {
        ALIVE[6].fetch_add(1, Ordering::Relaxed);
        ALIVE[7].fetch_add(size, Ordering::Relaxed);
        self.upload_bytes += size;
        self.uploads.push(buffer);
    }
}

impl Deferred {
    pub(in crate::Graphics::Host) fn clear(&mut self) {
        let Deferred {
            copies,
            uploads,
            upload_bytes,
            kept,
            kept_ids,
            copies_held,
            held,
            refreshed,
            textures,
            writes,
            backs,
            wrote,
            texture_backs,
            readbacks,
            readback_backs,
            budget_zeroed,
            indirect_used,
            open_uses,
            at_close,
            ends_at_write,
        } = self;
        ALIVE[6].fetch_sub(uploads.len() as u64, Ordering::Relaxed);
        ALIVE[7].fetch_sub(*upload_bytes, Ordering::Relaxed);
        copies.reuse();
        uploads.reuse();
        *upload_bytes = 0;
        kept.reuse();
        kept_ids.reuse();
        copies_held.reuse();
        held.reuse();
        refreshed.reuse();
        textures.reuse();
        writes.reuse();
        backs.reuse();
        wrote.reuse();
        texture_backs.reuse();
        readbacks.reuse();
        readback_backs.reuse();
        *budget_zeroed = false;
        *indirect_used = 0;
        open_uses.reuse();
        at_close.reuse();
        *ends_at_write = false;
    }
}

pub(crate) const KEEP_BYTES: usize = 256 << 10;

pub(crate) type FastHash = std::hash::BuildHasherDefault<crate::Graphics::Descriptor::Stage::KeyHasher>;

pub(crate) type FastMap<K, V> = std::collections::HashMap<K, V, FastHash>;

pub(crate) type FastSet<K> = std::collections::HashSet<K, FastHash>;

pub(crate) trait Reuse {
    fn reuse(&mut self);
}

impl<T> Reuse for Vec<T> {
    fn reuse(&mut self) {
        if self.capacity().saturating_mul(std::mem::size_of::<T>()) > KEEP_BYTES {
            *self = Vec::new();
        } else {
            self.clear();
        }
    }
}

impl<K, V, S: Default> Reuse for std::collections::HashMap<K, V, S> {
    fn reuse(&mut self) {
        if self
            .capacity()
            .saturating_mul(std::mem::size_of::<(K, V)>())
            > KEEP_BYTES
        {
            *self = Self::default();
        } else {
            self.clear();
        }
    }
}

impl<K, S: Default> Reuse for std::collections::HashSet<K, S> {
    fn reuse(&mut self) {
        if self.capacity().saturating_mul(std::mem::size_of::<K>()) > KEEP_BYTES {
            *self = Self::default();
        } else {
            self.clear();
        }
    }
}

impl Drop for Deferred {
    fn drop(&mut self) {
        ALIVE[6].fetch_sub(self.uploads.len() as u64, Ordering::Relaxed);
        ALIVE[7].fetch_sub(self.upload_bytes, Ordering::Relaxed);
    }
}

pub(crate) fn late() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| None::<std::ffi::OsString>.is_none())
}

pub(in crate::Graphics::Host) static RELAY_MOVED: std::sync::Condvar = std::sync::Condvar::new();

pub(in crate::Graphics::Host) static LINE_LANDED: std::sync::Condvar = std::sync::Condvar::new();

pub(in crate::Graphics::Host) static QUEUE_ORDER: Mutex<u64> = Mutex::new(0);

pub(in crate::Graphics::Host) struct FetchMark {
    pub(in crate::Graphics::Host) fence: ID3D12Fence,
    pub(in crate::Graphics::Host) value: u64,
    pub(in crate::Graphics::Host) told: u64,
}

// SAFETY: a D3D12 fence (free-threaded).
unsafe impl Send for FetchMark {}

pub(in crate::Graphics::Host) static RELAY_FETCH: Mutex<Option<FetchMark>> = Mutex::new(None);

pub(in crate::Graphics::Host) static RELAY_STATS: [std::sync::atomic::AtomicU64; 5] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 5];

pub(in crate::Graphics::Host) static INFLIGHT_STATS: [std::sync::atomic::AtomicU64; 4] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 4];

pub(crate) fn fallback_fetched_mark(inflight: bool, after: u64, landed: Option<u64>) -> u64 {
    match (inflight, landed) {
        (false, _) => after,
        (true, Some(landed)) => landed.min(after),
        (true, None) => 0,
    }
}

pub(crate) fn inflight_raise(landed: u32, k: u32) -> u32 {
    let next = k.wrapping_add(1);
    if (next.wrapping_sub(landed) as i32) > 0 {
        next
    } else {
        landed
    }
}

pub(in crate::Graphics::Host) fn inflight_tickets_landed(plans: &[&CardPlan]) {
    let mut work = CARD_WORK.lock().unwrap_or_else(|e| e.into_inner());
    let Some(work) = work.as_mut() else {
        return;
    };
    let dwords = (work.differs.2 / 4) as usize;
    let Some(inflight) = work.inflight.as_mut() else {
        return;
    };
    // SAFETY: the mapping of the tickets; these plans' fetches have run.
    let table =
        unsafe { std::slice::from_raw_parts((inflight.table.1 as *const u32).add(1), dwords) };
    for plan in plans.iter().filter(|p| p.inflight) {
        for r in plan.ranges.iter().filter(|r| r.compared) {
            for p in 0..r.span.pieces {
                if let Some(&k) = table.get((r.at + p) as usize)
                    && k != INFLIGHT_NONE
                {
                    inflight.landed = inflight_raise(inflight.landed, k);
                }
            }
        }
    }

    if let Some(last) = plans.iter().map(|p| p.sent_as).max() {
        inflight.brought.retain(|b| b.3 > last);
    }
}

pub(in crate::Graphics::Host) fn landable(line: &[Option<(usize, u64)>], completed: [u64; 2]) -> usize {
    line.iter()
        .position(|f| f.is_some_and(|(q, f)| f > completed[q]))
        .unwrap_or(line.len())
}

pub(in crate::Graphics::Host) fn flagged_pieces(flags: &[(usize, u32, bool)]) -> std::collections::HashSet<(usize, u32)> {
    flags.iter().filter(|f| f.2).map(|f| (f.0, f.1)).collect()
}

pub(in crate::Graphics::Host) fn late_most() -> usize {
    static OVERRIDE: OnceLock<Option<usize>> = OnceLock::new();
    if let Some(n) = *OVERRIDE.get_or_init(|| {
        let parsed = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            
            .ok()
            .and_then(|v| v.trim().parse::<usize>().ok())?;
        let clamped = parsed.clamp(64, 1024);
        tracing::info!(
            lists = clamped,
            "flights: max in-flight lists overridden"
        );
        Some(clamped)
    }) {
        return n;
    }
    if crate::Graphics::DlssFrameGen::generated_each() > 0 {
        256
    } else {
        512
    }
}

pub(in crate::Graphics::Host) type Declared = (
    std::sync::Arc<crate::Graphics::Shadow::Shadow>,
    Vec<(usize, usize)>,
);

pub(in crate::Graphics::Host) type Closed = (
    std::sync::Arc<crate::Graphics::Shadow::Shadow>,
    Vec<(usize, usize)>,
    std::sync::Arc<crate::Graphics::Shadow::Shadow>,
);

pub(in crate::Graphics::Host) fn closed_ranges(runs: &[&HostList]) -> Vec<Closed> {
    let mut out: Vec<Closed> = Vec::new();
    for list in runs {
        for (copy, address, len, from) in list
            .card_closed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
        {
            let range = (*address, *address + *len);
            match out.iter_mut().find(|(c, _, f)| {
                std::sync::Arc::ptr_eq(c, copy) && std::sync::Arc::ptr_eq(f, from)
            }) {
                Some((_, ranges, _)) => {
                    if !ranges.contains(&range) {
                        ranges.push(range);
                    }
                }
                None => out.push((copy.clone(), vec![range], from.clone())),
            }
        }
    }
    out
}

pub(in crate::Graphics::Host) fn closed_in_line(closed: &[Closed]) -> impl Iterator<Item = (usize, usize, usize)> + '_ {
    closed.iter().flat_map(|(_, ranges, from)| {
        ranges
            .iter()
            .map(move |&(a, b)| (std::sync::Arc::as_ptr(from) as usize, a, b))
    })
}

pub(in crate::Graphics::Host) fn release(flight: &Flight) {
    let mut all: Vec<Declared> = flight.back.clone();
    for (shadow, ranges, _) in &flight.closed {
        match all
            .iter_mut()
            .find(|(s, _)| std::sync::Arc::ptr_eq(s, shadow))
        {
            Some((_, list)) => {
                for range in ranges {
                    if list.contains(range) {
                        let number = flight.number;
                        crate::Graphics::Shadow::race(1, || {
                            format!(
                                "flight {number}: {range:x?} both written and closed, or closed twice"
                            )
                        });
                    } else {
                        list.push(*range);
                    }
                }
            }
            None => all.push((shadow.clone(), ranges.clone())),
        }
    }
    for (shadow, ranges) in &all {
        shadow.copy_back_done(ranges);
    }
}

pub(in crate::Graphics::Host) struct Sent {
    pub(in crate::Graphics::Host) number: u64,

    pub(in crate::Graphics::Host) queue: usize,
    pub(in crate::Graphics::Host) fence: u64,
    pub(in crate::Graphics::Host) card: Option<CardPlan>,
    pub(in crate::Graphics::Host) back: Vec<Declared>,

    pub(in crate::Graphics::Host) closed: Vec<Closed>,

    pub(in crate::Graphics::Host) backs: Vec<(usize, usize)>,

    pub(in crate::Graphics::Host) writes: Vec<(usize, crate::Graphics::Queue::Written, usize, u64)>,

    pub(in crate::Graphics::Host) touch: Option<Box<Touch>>,

    pub(in crate::Graphics::Host) layers: Vec<crate::Graphics::CardZones::Layer>,

    pub(in crate::Graphics::Host) sent_at: crate::Graphics::CardZones::Sending,
}

pub(in crate::Graphics::Host) struct Flight {
    pub(in crate::Graphics::Host) number: u64,

    pub(in crate::Graphics::Host) queue: usize,
    pub(in crate::Graphics::Host) fence: u64,
    pub(in crate::Graphics::Host) lists: Vec<crate::Graphics::List::Detached>,
    pub(in crate::Graphics::Host) order: Vec<usize>,
    pub(in crate::Graphics::Host) card: Option<CardPlan>,
    pub(in crate::Graphics::Host) back: Vec<Declared>,
    pub(in crate::Graphics::Host) closed: Vec<Closed>,
    pub(in crate::Graphics::Host) backs: Vec<(usize, usize)>,

    pub(in crate::Graphics::Host) touch: Option<Box<Touch>>,

    pub(in crate::Graphics::Host) layers: Vec<crate::Graphics::CardZones::Layer>,

    pub(in crate::Graphics::Host) sent_at: crate::Graphics::CardZones::Sending,
}

#[derive(Default)]
pub(in crate::Graphics::Host) struct PreludeNotes {
    pub(in crate::Graphics::Host) moves: Vec<usize>,
    pub(in crate::Graphics::Host) read: Vec<usize>,
}

#[derive(Clone, Copy)]
pub(in crate::Graphics::Host) struct TexUse {
    pub(in crate::Graphics::Host) write: bool,

    pub(in crate::Graphics::Host) bracket: bool,
}

#[derive(Default)]
pub(in crate::Graphics::Host) struct Touch {
    pub(in crate::Graphics::Host) textures: FastMap<usize, TexUse>,

    pub(in crate::Graphics::Host) reads: FastMap<usize, Vec<(usize, usize)>>,
    pub(in crate::Graphics::Host) writes: FastMap<usize, Vec<(usize, usize)>>,

    pub(in crate::Graphics::Host) steps: FastMap<usize, Vec<(usize, usize)>>,

    pub(in crate::Graphics::Host) held: FastSet<usize>,

    pub(in crate::Graphics::Host) card: FastSet<usize>,

    pub(in crate::Graphics::Host) fills: FastSet<usize>,

    pub(in crate::Graphics::Host) from: u64,
}
