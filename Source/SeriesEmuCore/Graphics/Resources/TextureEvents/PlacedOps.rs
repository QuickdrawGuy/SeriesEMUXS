use super::*;

use std::sync::atomic::AtomicBool;

static HAS_LACKING: AtomicBool = AtomicBool::new(false);

pub(in crate::Graphics::Resources::TextureEvents) fn with_runs<R>(
    address: u64,
    size: usize,
    runs: &[(u64, u64)],
    reader: Reader,
    f: impl FnOnce(&[u8]) -> R,
) -> (R, u64) {
    const READ_CAP_KEEP: usize = 16 << 20;
    READ.with(|read| {
        let mut read = read.borrow_mut();
        if read.len() < size {
            read.resize(size, 0);
        }
        let bytes = &mut read[..size];
        let mut missing = 0u64;
        for &(at, len) in runs {
            let (at, len) = (at as usize, len as usize);
            let Some(piece) = bytes.get_mut(at..at + len) else {
                continue;
            };
            let from = address + at as u64;
            if !crate::Graphics::Host::read_title(from as *const u8, piece) {
                add(UNREADABLE + reader as usize, 1);
                if filled_on() {
                    missing += (len as u64).saturating_sub(
                        crate::Graphics::Texture::mapped_bytes(from as *const u8, len),
                    );
                }
                piece.fill(0);
                crate::Graphics::Host::copy_mapped(
                    piece.as_mut_ptr(),
                    from as *const u8,
                    len,
                    false,
                );
            }
        }
        let out = f(bytes);
        if read.capacity() > READ_CAP_KEEP {
            read.truncate(READ_CAP_KEEP);
            read.shrink_to(READ_CAP_KEEP);
        }
        (out, missing)
    })
}

pub(in crate::Graphics::Resources::TextureEvents) fn complete_from(
    address: u64,
    shape: &Shape,
) -> u32 {
    let there = |pieces: &[(u64, u64)]| {
        pieces.iter().all(|&(at, len)| {
            crate::Graphics::Texture::mapped_bytes((address + at) as *const u8, len as usize) >= len
        })
    };
    (shape.held..shape.layout.desc.mips.max(shape.held + 1))
        .find(|&level| match runs(&shape.layout, level) {
            Some(pieces) => there(&pieces),
            None => level == shape.held && there(&shape.runs),
        })
        .unwrap_or(NONE_THERE)
}

#[cold]
#[inline(never)]
fn init_filled_on() -> bool {
    let on = Err::<String, std::env::VarError>(std::env::VarError::NotPresent).map_or(true, |v| {
        !matches!(
            v.trim(),
            "0" | "false" | "off" | "no" | "FALSE" | "OFF" | "NO"
        )
    });
    tracing::info!(
        on,
        "textures: views start at the first level whose bytes are there"
    );
    on
}

#[inline(always)]
pub(in crate::Graphics::Resources::TextureEvents) fn filled_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(init_filled_on)
}

#[inline(always)]
pub(in crate::Graphics::Resources::TextureEvents) fn shown_from(
    held: u32,
    present: u32,
    end: u32,
) -> u32 {
    if filled_on() {
        shown_from_levels(held, present, end)
    } else {
        held
    }
}

#[inline(always)]
pub(in crate::Graphics::Resources::TextureEvents) fn shown_from_levels(
    held: u32,
    present: u32,
    end: u32,
) -> u32 {
    if present > held && present < end {
        present
    } else {
        held
    }
}

pub(crate) const NEVER_READ: u32 = u32::MAX;

pub(crate) const NONE_THERE: u32 = u32::MAX - 1;

pub(in crate::Graphics::Resources::TextureEvents) const WATCH_FRAMES: u64 = 2;

pub(in crate::Graphics::Resources::TextureEvents) const WATCH_MOST: usize = 256;

pub(in crate::Graphics::Resources::TextureEvents) static LACKING: Mutex<BTreeSet<u64>> =
    Mutex::new(BTreeSet::new());

static WATCH_CURSOR: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Resources::TextureEvents) fn select_lacking_batch(
    lacking: &BTreeSet<u64>,
    cursor: &AtomicU64,
    limit: usize,
) -> Vec<u64> {
    use std::ops::Bound::{Excluded, Unbounded};

    if lacking.is_empty() || limit == 0 {
        cursor.store(0, Relaxed);
        return Vec::new();
    }
    let start = cursor.load(Relaxed);
    let mut batch = Vec::with_capacity(limit.min(lacking.len()));
    if start != 0 {
        for &addr in lacking.range((Excluded(start), Unbounded)) {
            batch.push(addr);
            if batch.len() == limit {
                break;
            }
        }
    }
    if batch.len() < limit {
        for &addr in lacking.iter() {
            if start != 0 && addr > start {
                break;
            }
            batch.push(addr);
            if batch.len() == limit {
                break;
            }
        }
    }
    let next = if batch.len() < lacking.len() {
        batch.last().copied().unwrap_or(0)
    } else {
        0
    };
    cursor.store(next, Relaxed);
    batch
}

pub(in crate::Graphics::Resources::TextureEvents) static FILLED: [AtomicU64; 3] =
    [const { AtomicU64::new(0) }; 3];

pub(in crate::Graphics::Resources::TextureEvents) static FILLED_REMAKES: Mutex<BTreeSet<u64>> =
    Mutex::new(BTreeSet::new());

pub(in crate::Graphics::Resources::TextureEvents) static FILLED_REMAKES_COUNT: AtomicUsize =
    AtomicUsize::new(0);

#[inline]
pub(crate) fn take_filled_remake(handle: u64) -> bool {
    if FILLED_REMAKES_COUNT.load(Relaxed) == 0 {
        return false;
    }
    let mut set = FILLED_REMAKES.lock().unwrap_or_else(|e| e.into_inner());
    let hit = set.remove(&handle);
    if hit {
        FILLED_REMAKES_COUNT.store(set.len(), Relaxed);
    }
    hit
}

#[inline(always)]
pub(in crate::Graphics::Resources::TextureEvents) fn lacking()
-> std::sync::MutexGuard<'static, BTreeSet<u64>> {
    LACKING.lock().unwrap_or_else(|e| e.into_inner())
}

#[cold]
#[inline(never)]
fn log_filled_read(reads: u64, address: u64, held: u32, first_with_bytes: u32) {
    tracing::info!(
        reads,
        remade = FILLED[1].load(Relaxed),
        read_again = FILLED[2].load(Relaxed),
        address = format_args!("{address:#x}"),
        held,
        first_with_bytes,
        "textures: a read found levels without bytes; its views start at the first level with bytes"
    );
}

pub(in crate::Graphics::Resources::TextureEvents) fn filled_read(late: &Late, before: u32) {
    let (held, end) = (late.shape.held, late.shape.base + late.shape.levels);
    let now = late.hosted.present.load(Relaxed);
    if now != held {
        {
            let mut l = lacking();
            l.insert(late.address);
            HAS_LACKING.store(true, std::sync::atomic::Ordering::Release);
        }
        let n = FILLED[0].fetch_add(1, Relaxed) + 1;
        if n.is_power_of_two() {
            log_filled_read(n, late.address, held, now);
        }
    }
    if shown_from_levels(held, before, end) == shown_from_levels(held, now, end) {
        return;
    }
    let slots = shown_slots(late.address);
    crate::Graphics::Descriptor::Stage::left(late.address, late.address + 1);
    FILLED[1].fetch_add(slots.len() as u64, Relaxed);
    with_queue(|q| q.remakes.extend(slots));
}

pub(in crate::Graphics::Resources::TextureEvents) fn filled_watch() {
    if !HAS_LACKING.load(std::sync::atomic::Ordering::Acquire) {
        return;
    }
    static LAST: AtomicU64 = AtomicU64::new(0);
    let frame = crate::Graphics::Frame::current();
    let last = LAST.load(Relaxed);
    if frame < last + WATCH_FRAMES
        || LAST
            .compare_exchange(last, frame, Relaxed, Relaxed)
            .is_err()
    {
        return;
    }
    let addresses: Vec<u64> = {
        let l = lacking();
        if l.is_empty() {
            HAS_LACKING.store(false, std::sync::atomic::Ordering::Release);
            WATCH_CURSOR.store(0, Relaxed);
            return;
        }
        select_lacking_batch(&l, &WATCH_CURSOR, WATCH_MOST)
    };
    let mut done = Vec::new();
    for address in addresses {
        let Some((shape, hosted)) = with_registry(|r| {
            r.entries
                .get(&address)
                .map(|e| (e.shape.clone(), e.hosted.clone()))
        }) else {
            done.push(address);
            continue;
        };
        let present = hosted.present.load(Relaxed);
        if present == shape.held {
            done.push(address);
            continue;
        }
        if present == NEVER_READ || hosted.queued.load(Relaxed) > 0 {
            continue;
        }
        if complete_from(address, &shape) >= present {
            continue;
        }
        let _one = EVENT.lock().unwrap_or_else(|e| e.into_inner());
        with_registry(|r| {
            if !r
                .entries
                .get(&address)
                .is_some_and(|e| Arc::ptr_eq(&e.hosted, &hosted))
            {
                return;
            }
            FILLED[2].fetch_add(1, Relaxed);
            hosted.queued.fetch_add(1, Relaxed);
            let late = Late::new(hosted.clone(), shape.clone(), address);
            with_queue(|q| {
                q.uploads.push(Pending {
                    late: late.clone(),
                    frame,
                })
            });
            send_late(&late);
        });
    }
    if !done.is_empty() {
        let mut l = lacking();
        for address in done {
            l.remove(&address);
        }
        if l.is_empty() {
            HAS_LACKING.store(false, std::sync::atomic::Ordering::Release);
        }
    }
}

pub(crate) fn placed(view: &View) {
    let View::Placed(false, resource, desc) = view else {
        return;
    };

    let _zone = crate::Profiling::zone!("texture events: a view placed");
    let _one = EVENT.lock().unwrap_or_else(|e| e.into_inner());
    let address = address(desc);

    if address == 0 {
        add(NO_MEMORY, 1);
        return;
    }

    if crate::Graphics::Mips::is_handle(address) {
        return;
    }

    if crate::Graphics::Pager::in_arena(address as usize, 1) {
        crate::Graphics::Mips::arena_texture(address, true, resource);
    }
    let key = crate::Graphics::Resource::placed_desc_key(resource);
    let first = crate::Graphics::Resource::first_mip(desc);
    let serial = SERIAL.fetch_add(1, Relaxed);
    let Some(shape) = shape(&key, first, false) else {
        add(NO_LAYOUT, 1);
        with_registry(|r| r.unplace(address));
        told(address);
        return;
    };
    let (kind, refill) = with_registry(|r| {
        let found = match r.entries.get(&address) {
            Some(e) if e.key == key && e.first == first => (AGAIN, Some(e.hosted.clone())),
            Some(e) if e.key == key => (LEVELS, None),
            Some(_) => (OTHER, None),
            None => (NEW, None),
        };
        let has_overlap = r
            .meeting(address, address + shape.len.max(1))
            .into_iter()
            .any(|a| a != address && r.entries.contains_key(&a));
        if has_overlap {
            add(OVERLAPS, 1);
        }
        found
    });
    add(EVENTS + kind, 1);
    let refilled = refill.is_some();
    let hosted = match refill {
        Some(h) => h,
        None => match Hosted::make(&shape, kind) {
            Some(h) => Arc::new(h),
            None => {
                add(REFUSED, 1);
                with_registry(|r| r.unplace(address));
                told(address);
                return;
            }
        },
    };
    if shape.footprints(&hosted.desc).is_none() {
        add(REFUSED, 1);
        with_registry(|r| r.unplace(address));
        told(address);
        return;
    }

    let hash = None;
    let frame = crate::Graphics::Frame::current();
    with_registry(|r| {
        if !refilled {
            hosted.enter();
            let replaced = r.entries.insert(
                address,
                Entry {
                    key,
                    first,
                    serial,
                    kind,
                    shape: shape.clone(),
                    hosted: hosted.clone(),
                    mip_id: None,
                    hash,
                    frame,
                },
            );
            if let Some(old) = replaced {
                old.hosted.leave();
            }
            told(address);
        } else if let Some(e) = r.entries.get_mut(&address)
            && Arc::ptr_eq(&e.hosted, &hosted)
        {
            (e.hash, e.frame, e.serial, e.kind) = (hash, frame, serial, kind);
        }

        hosted.queued.fetch_add(1, Relaxed);
        let late = Late::new(hosted, shape, address);
        with_queue(|q| {
            q.uploads.push(Pending {
                late: late.clone(),
                frame,
            })
        });
        let _zone = crate::Profiling::zone!("texture events: the placement handed to the reader");
        send_late(&late);
    });
}

#[inline]
pub(crate) fn slot_writing(handle: u64, key: u64) {
    with_registry(|r| {
        r.forget_creation_slot(handle);
        r.written.insert(handle, key);
    });
}

#[inline]
pub(crate) fn slot_written(handle: u64) {
    with_queue(|q| q.mirrors.push(handle));
}

#[inline]
pub(crate) fn left(view: &View) {
    if let View::Placed(false, resource, desc) = view
        && resource[0] != BUFFER
    {
        match crate::Graphics::Resource::object_at(address(desc)) {
            Some(crate::Graphics::Resource::ObjectAt::HostWritten) => add(LEFT_HOST_WRITTEN, 1),
            Some(crate::Graphics::Resource::ObjectAt::Created) => add(LEFT_CREATED, 1),
            None => {}
        }
    }
}

#[inline]
pub(in crate::Graphics::Resources::TextureEvents) fn told(address: u64) {
    crate::Graphics::Descriptor::Stage::changed(address, address + 1);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Miss {
    NoEntry,
    Other,
    NoMemory,
    Creation,
}

#[inline]
pub(crate) fn lookup(view: &View) -> Result<(Arc<Hosted>, [u32; 10]), Miss> {
    with_registry(|r| find(r, view)).take()
}

pub(crate) struct Found {
    pub(in crate::Graphics::Resources::TextureEvents) texture:
        Result<(Arc<Hosted>, [u32; 10]), Miss>,
    pub(in crate::Graphics::Resources::TextureEvents) miss: Option<usize>,
    pub(in crate::Graphics::Resources::TextureEvents) clamped: bool,
}

impl Found {
    #[inline(always)]
    pub(in crate::Graphics::Resources::TextureEvents) fn none(
        miss: Miss,
        count: Option<usize>,
    ) -> Found {
        Found {
            texture: Err(miss),
            miss: count,
            clamped: false,
        }
    }

    #[inline]
    pub(crate) fn take(self) -> Result<(Arc<Hosted>, [u32; 10]), Miss> {
        if self.clamped {
            add(CLAMPED, 1);
        }
        if let Some(count) = self.miss {
            add(count, 1);
        }
        self.texture
    }
}

pub(in crate::Graphics::Resources::TextureEvents) fn find(r: &Registry, view: &View) -> Found {
    let View::Placed(false, resource, desc) = view else {
        return Found::none(Miss::Other, None);
    };
    let address = address(desc);
    if address == 0 {
        return Found::none(Miss::NoMemory, None);
    }
    let key = crate::Graphics::Resource::placed_desc_key(resource);
    let e = match r.entries.get(&address) {
        Some(e) if e.key == key => e,
        Some(_) => return Found::none(Miss::Other, Some(NO_TEXTURE_OTHER)),
        None if crate::Graphics::Mips::is_handle(address) => {
            return Found::none(Miss::Creation, Some(CREATION_NULL));
        }
        None => return Found::none(Miss::NoEntry, Some(NO_TEXTURE_NONE)),
    };
    let clamped = e.first != crate::Graphics::Resource::first_mip(desc);
    let Ok(mut words) = <[u32; 10]>::try_from(&desc[..10]) else {
        return Found {
            texture: Err(Miss::Other),
            miss: None,
            clamped,
        };
    };
    let held = shown_from(
        e.shape.held,
        e.hosted.present.load(Relaxed),
        e.shape.base + e.shape.levels,
    );

    if held > 0 && !from_level(&mut words, e.shape.base, held, e.shape.levels) && e.shape.held > 0 {
        return Found {
            texture: Err(Miss::Other),
            miss: Some(NO_TEXTURE_OTHER),
            clamped,
        };
    }
    Found {
        texture: Ok((e.hosted.clone(), words)),
        miss: None,
        clamped,
    }
}

#[inline]
pub(in crate::Graphics::Resources::TextureEvents) fn from_level(
    w: &mut [u32; 10],
    base: u32,
    held: u32,
    levels: u32,
) -> bool {
    let clamp_at = match w[1] {
        2 | 8 | 9 => 6,
        3 | 10 => 8,
        4 => 7,
        5 => 9,
        _ => return false,
    };
    let levels = levels.max(1);
    let (first, count) = (w[4], w[5]);
    let host_first = first.max(held).saturating_sub(base).min(levels - 1);
    w[5] = if count == u32::MAX {
        u32::MAX
    } else {
        first
            .saturating_add(count)
            .saturating_sub(base)
            .saturating_sub(host_first)
            .clamp(1, levels - host_first)
    };
    w[4] = host_first;
    let clamp = f32::from_bits(w[clamp_at]);
    w[clamp_at] = (clamp - base as f32).max(0.0).to_bits();
    true
}

#[inline]
pub(crate) fn unshown(handle: u64) {
    with_registry(|r| r.forget_shown(handle));
}

#[inline]
pub(crate) fn not_shown(handle: u64) {
    with_registry(|r| r.forget_slot(handle));
    not_held(handle);
}

#[inline]
pub(crate) fn not_held(handle: u64) {
    if HOLDING.load(Relaxed) > 0
        && let Some(h) = held().remove(&handle)
    {
        HOLDING.fetch_sub(1, Relaxed);
        h.given_up(GAVE_UP_OTHER_VIEW);
    }
}

pub(in crate::Graphics::Resources::TextureEvents) struct Shown {
    pub(in crate::Graphics::Resources::TextureEvents) address: u64,
    pub(in crate::Graphics::Resources::TextureEvents) key: [u32; 14],
    pub(in crate::Graphics::Resources::TextureEvents) view: [u32; 10],
    pub(in crate::Graphics::Resources::TextureEvents) mip_id:
        Option<crate::Graphics::Mips::MipIdentity>,
}

#[inline]
pub(in crate::Graphics::Resources::TextureEvents) fn is_same_mip_texture(
    address: u64,
    new_mip_id: Option<crate::Graphics::Mips::MipIdentity>,
    shown: &Shown,
) -> bool {
    crate::Graphics::Mips::is_handle(address)
        && (shown.address == address || (new_mip_id.is_some() && shown.mip_id == new_mip_id))
}

pub(in crate::Graphics::Resources::TextureEvents) const SHOWED_SAME: usize = 0;
pub(in crate::Graphics::Resources::TextureEvents) const SHOWED_NOTHING: usize = 1;
pub(in crate::Graphics::Resources::TextureEvents) const SHOWED_COPIED: usize = 2;
pub(in crate::Graphics::Resources::TextureEvents) const SHOWED_OTHER: usize = 3;
pub(in crate::Graphics::Resources::TextureEvents) const SHOWED_IN_PLACE: usize = 4;
pub(in crate::Graphics::Resources::TextureEvents) const SHOWED_MOVED: usize = 5;

pub(in crate::Graphics::Resources::TextureEvents) const GAVE_UP_NOTHING: usize = 0;
pub(in crate::Graphics::Resources::TextureEvents) const GAVE_UP_OTHER: usize = 1;
pub(in crate::Graphics::Resources::TextureEvents) const GAVE_UP_OTHER_VIEW: usize = 2;
pub(in crate::Graphics::Resources::TextureEvents) const GAVE_UP_NO_TEXTURE: usize = 3;
pub(in crate::Graphics::Resources::TextureEvents) const GAVE_UP_REVERTED: usize = 4;
pub(in crate::Graphics::Resources::TextureEvents) const GAVE_UP_NOT_MADE: usize = 5;

pub(in crate::Graphics::Resources::TextureEvents) struct Held {
    pub(in crate::Graphics::Resources::TextureEvents) key: u64,
    pub(in crate::Graphics::Resources::TextureEvents) hosted: Arc<Hosted>,
    #[allow(dead_code)]
    pub(in crate::Graphics::Resources::TextureEvents) started: u64,
    #[allow(dead_code)]
    pub(in crate::Graphics::Resources::TextureEvents) frame: u64,
    pub(in crate::Graphics::Resources::TextureEvents) due: bool,
    pub(in crate::Graphics::Resources::TextureEvents) nothing: bool,
}

impl Held {
    #[inline(always)]
    pub(in crate::Graphics::Resources::TextureEvents) fn flipped(&self) {
        add(FLIPS, 1);
    }

    #[inline(always)]
    pub(in crate::Graphics::Resources::TextureEvents) fn given_up(&self, why: usize) {
        add(GIVEN_UP + why, 1);
    }
}

pub(in crate::Graphics::Resources::TextureEvents) static HELD: Mutex<BTreeMap<u64, Held>> =
    Mutex::new(BTreeMap::new());
