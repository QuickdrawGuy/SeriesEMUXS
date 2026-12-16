use super::*;

use std::sync::atomic::{AtomicBool, Ordering::Acquire, Ordering::Release};

pub const HANDLE: u64 = 1 << 62;

#[inline(always)]
pub const fn is_handle(value: u64) -> bool
{
    (value & HANDLE) != 0
}

pub(in crate::Graphics::Resources::Mips) const INDEX_BITS: u32 = 24;
pub(in crate::Graphics::Resources::Mips) const GENERATION_BITS: u32 = 16;
pub(crate) const RECORD_BITS: u32 = INDEX_BITS + GENERATION_BITS;
pub(in crate::Graphics::Resources::Mips) const RECORD_MASK: u64 = (1 << RECORD_BITS) - 1;

#[inline(always)]
pub(in crate::Graphics::Resources::Mips) const fn handle_of(index: u32, generation: u16) -> u64
{
    HANDLE | ((generation as u64) << INDEX_BITS) | (index as u64)
}

#[inline(always)]
pub(in crate::Graphics::Resources::Mips) const fn parts(value: u64) -> Option<(u32, u16)>
{
    if !is_handle(value) || (value & !(HANDLE | RECORD_MASK)) != 0
    {
        return None;
    }
    Some((
        (value & ((1 << INDEX_BITS) - 1)) as u32,
        (value >> INDEX_BITS) as u16,
    ))
}

#[inline(always)]
pub(crate) const fn to_record(value: u64) -> u64
{
    match parts(value)
    {
        Some(_) => value & RECORD_MASK,
        None => value & ((1 << INDEX_BITS) - 1),
    }
}

#[inline(always)]
pub(crate) const fn from_record(bits: u64) -> u64
{
    HANDLE | (bits & RECORD_MASK)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind
{
    Whole,
    InPlace,
}

#[derive(Clone, Copy, Debug)]
pub struct Range
{
    pub kind: Kind,
    pub texinfo: usize,
    pub class: u64,
    pub desc: [u32; 14],
    pub first: u32,
    pub size: u64,
    pub cpu_read: bool,
    pub shifted: bool,
    pub content: Option<Content>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Content
{
    pub path: u32,
    pub index: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MipIdentity
{
    Content(u32, u32),
    Texinfo(usize),
}

impl MipIdentity
{
    #[inline(always)]
    pub(crate) fn of_range(range: &Range) -> Option<Self>
    {
        range
            .content
            .map(|c| Self::Content(c.path, c.index))
            .or_else(|| (range.texinfo != 0).then_some(Self::Texinfo(range.texinfo)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::Graphics::Resources::Mips) struct Name
{
    pub(in crate::Graphics::Resources::Mips) path: u32,
    pub(in crate::Graphics::Resources::Mips) index: u32,
    pub(in crate::Graphics::Resources::Mips) first: u32,
}

pub(in crate::Graphics::Resources::Mips) type Hashes = BTreeMap<(u32, u32), (u64, Kind, bool)>;

pub(in crate::Graphics::Resources::Mips) struct Change
{
    pub(in crate::Graphics::Resources::Mips) id: u64,
    pub(in crate::Graphics::Resources::Mips) first: u32,
    pub(in crate::Graphics::Resources::Mips) new: (u32, u32),
    pub(in crate::Graphics::Resources::Mips) shape: Option<Arc<Shape>>,
    pub(in crate::Graphics::Resources::Mips) hosted: Option<Arc<Hosted>>,
    pub(in crate::Graphics::Resources::Mips) open: u32,
    pub(in crate::Graphics::Resources::Mips) issued: bool,
    pub(in crate::Graphics::Resources::Mips) read_failed: bool,
    pub(in crate::Graphics::Resources::Mips) done: BTreeSet<(u32, u32)>,
    pub(in crate::Graphics::Resources::Mips) cpu_slices: BTreeMap<u32, Vec<u8>>,
    pub(in crate::Graphics::Resources::Mips) name: Option<Name>,
    pub(in crate::Graphics::Resources::Mips) found: bool,
    pub(in crate::Graphics::Resources::Mips) found_hashes: Option<Arc<Hashes>>,
    pub(in crate::Graphics::Resources::Mips) hashes: Hashes,
}

pub(in crate::Graphics::Resources::Mips) struct Record
{
    pub(in crate::Graphics::Resources::Mips) range: Range,
    pub(in crate::Graphics::Resources::Mips) key: [u32; 14],
    pub(in crate::Graphics::Resources::Mips) shown: Option<(u32, Arc<Shape>, Arc<Hosted>)>,
    pub(in crate::Graphics::Resources::Mips) shown_name: Option<Name>,
    pub(in crate::Graphics::Resources::Mips) shown_hashes: Option<Arc<Hashes>>,
    pub(in crate::Graphics::Resources::Mips) changes: VecDeque<Change>,
    pub(in crate::Graphics::Resources::Mips) next_change: u64,
    pub(in crate::Graphics::Resources::Mips) cpu_image: Option<CpuImage>,
    pub(in crate::Graphics::Resources::Mips) loaded: Option<Box<Loading>>,
}

pub(in crate::Graphics::Resources::Mips) struct Buffer
{
    pub(in crate::Graphics::Resources::Mips) handle: u64,
    pub(in crate::Graphics::Resources::Mips) change: Option<u64>,
    pub(in crate::Graphics::Resources::Mips) offset: u64,
    pub(in crate::Graphics::Resources::Mips) memory: Arc<Memory>,
    pub(in crate::Graphics::Resources::Mips) landed: BTreeMap<usize, usize>,
    pub(in crate::Graphics::Resources::Mips) covered: usize,
    pub(in crate::Graphics::Resources::Mips) failed: bool,
    pub(in crate::Graphics::Resources::Mips) check: Option<Box<Check>>,
}

pub(in crate::Graphics::Resources::Mips) struct Memory
{
    pub(in crate::Graphics::Resources::Mips) at: *mut u8,
    pub(in crate::Graphics::Resources::Mips) len: usize,
}

/*Heap buffer written by storage workers and read after completion*/
unsafe impl Send for Memory {}
unsafe impl Sync for Memory {}

impl Memory
{
    #[inline]
    pub(in crate::Graphics::Resources::Mips) fn zeroed(len: usize) -> Arc<Memory>
    {
        let at = Box::into_raw(vec![0u8; len].into_boxed_slice()).cast::<u8>();
        Arc::new(Memory { at, len })
    }

    #[inline(always)]
    pub(in crate::Graphics::Resources::Mips) unsafe fn bytes(&self) -> &[u8]
    {
        unsafe { std::slice::from_raw_parts(self.at, self.len) }
    }
}

impl Drop for Memory
{
    #[inline]
    fn drop(&mut self)
    {
        drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(self.at, self.len)) });
    }
}

pub struct Hold
{
    pub(in crate::Graphics::Resources::Mips) memory: Arc<Memory>,
    pub(in crate::Graphics::Resources::Mips) from: usize,
    pub(in crate::Graphics::Resources::Mips) len: usize,
}

pub(in crate::Graphics::Resources::Mips) struct Check
{
    pub(in crate::Graphics::Resources::Mips) name: Name,
    pub(in crate::Graphics::Resources::Mips) key: [u32; 14],
    pub(in crate::Graphics::Resources::Mips) kind: Kind,
    pub(in crate::Graphics::Resources::Mips) shifted: bool,
    pub(in crate::Graphics::Resources::Mips) first: u32,
    pub(in crate::Graphics::Resources::Mips) new: (u32, u32),
    pub(in crate::Graphics::Resources::Mips) shape: Arc<Shape>,
    pub(in crate::Graphics::Resources::Mips) hosted: Arc<Hosted>,
    pub(in crate::Graphics::Resources::Mips) expected: Option<Arc<Hashes>>,
}

pub(in crate::Graphics::Resources::Mips) struct Slot
{
    pub(in crate::Graphics::Resources::Mips) generation: u16,
    pub(in crate::Graphics::Resources::Mips) record: Option<Record>,
}

#[derive(Default)]
pub(in crate::Graphics::Resources::Mips) struct Mips
{
    pub(in crate::Graphics::Resources::Mips) slots: Vec<Slot>,
    pub(in crate::Graphics::Resources::Mips) free: VecDeque<u32>,
    pub(in crate::Graphics::Resources::Mips) buffers: BTreeMap<usize, Buffer>,
    pub(in crate::Graphics::Resources::Mips) store: Store,
}

pub(in crate::Graphics::Resources::Mips) static MIPS: Mutex<Option<Mips>> = Mutex::new(None);

#[inline]
pub(in crate::Graphics::Resources::Mips) fn with_mips<R>(f: impl FnOnce(&mut Mips) -> R) -> R
{
    let mut g = MIPS.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(Mips::default))
}

pub(in crate::Graphics::Resources::Mips) static BUFFERS: AtomicU64 = AtomicU64::new(0);

pub(crate) enum Op
{
    Upload
    {
        into: Arc<Hosted>,
        buffer: ID3D12Resource,
        copies: Vec<(u32, D3D12_PLACED_SUBRESOURCE_FOOTPRINT)>,
    },
    Copy
    {
        from: Arc<Hosted>,
        into: Arc<Hosted>,
        subresources: Vec<(u32, u32)>,
    },
    Shows
    {
        handle: u64,
        hosted: Arc<Hosted>,
    },
}

/*D3D12 resources are free-threaded*/
unsafe impl Send for Op {}

pub(in crate::Graphics::Resources::Mips) static OPS: Mutex<Vec<Op>> = Mutex::new(Vec::new());
pub(in crate::Graphics::Resources::Mips) static OPS_NONEMPTY: AtomicBool = AtomicBool::new(false);

#[inline]
pub(in crate::Graphics::Resources::Mips) fn queue(ops: impl IntoIterator<Item = Op>)
{
    let mut guard = OPS.lock().unwrap_or_else(|e| e.into_inner());
    let before = guard.len();
    guard.extend(ops);
    if guard.len() > before
    {
        OPS_NONEMPTY.store(true, Release);
    }
}

#[inline]
pub(crate) fn take() -> Vec<Op>
{
    if !OPS_NONEMPTY.load(Acquire)
    {
        return Vec::new();
    }
    let mut guard = OPS.lock().unwrap_or_else(|e| e.into_inner());
    OPS_NONEMPTY.store(false, Release);
    std::mem::take(&mut *guard)
}

#[inline(always)]
pub(in crate::Graphics::Resources::Mips) fn record(
    m: &mut Mips,
    handle: u64,
) -> Result<&mut Record, usize>
{
    record_in(&mut m.slots, handle)
}

#[inline]
pub(in crate::Graphics::Resources::Mips) fn record_in(
    slots: &mut [Slot],
    handle: u64,
) -> Result<&mut Record, usize>
{
    let (index, generation) = parts(handle).ok_or(UNKNOWN)?;
    if generation == 0
    {
        return Err(UNKNOWN);
    }
    let slot = slots.get_mut(index as usize).ok_or(UNKNOWN)?;
    if slot.generation != generation
    {
        return Err(STALE);
    }
    slot.record.as_mut().ok_or(STALE)
}

pub(in crate::Graphics::Resources::Mips) fn open_change(
    store: &mut Store,
    r: &mut Record,
    first: u32,
    new: (u32, u32),
)
{
    let shape = crate::Graphics::TextureEvents::handle_shape(&r.key, first);
    let name = r.range.content.filter(|_| !r.range.cpu_read).map(|c| Name {
        path: c.path,
        index: c.index,
        first,
    });
    let found = match (&shape, name)
    {
        (Some(_), Some(name)) => store.find(name, &r.key, r.range.texinfo),
        _ => None,
    };
    let (hosted, found, foundHashes) = match found
    {
        Some((hosted, hashes)) => (Some(hosted), true, hashes),
        None => (shape.as_deref().and_then(Hosted::for_handle), false, None),
    };
    if shape.is_none()
    {
        premise(PLACE, || {
            format!(
                "the layout library knows no console layout of texinfo {:#x}'s description (class {:#x}): its levels \
                 are not uploaded",
                r.range.texinfo, r.range.class
            )
        });
    }
    let id = r.next_change;
    r.next_change += 1;
    r.changes.push_back(Change {
        id,
        first,
        new,
        shape,
        hosted,
        open: 0,
        issued: false,
        read_failed: false,
        done: BTreeSet::new(),
        cpu_slices: BTreeMap::new(),
        name,
        found,
        found_hashes: foundHashes,
        hashes: Hashes::new(),
    });
}

#[inline]
pub(in crate::Graphics::Resources::Mips) fn levels_of(r: &Record) -> u32
{
    crate::Graphics::TextureEvents::handle_shape(&r.key, 0).map_or(0, |s| s.layout().desc.mips)
}

pub fn hand_out(range: &Range) -> u64
{
    add(
        if range.kind == Kind::Whole { HANDED_WHOLE } else { HANDED_IN_PLACE },
        1,
    );
    let key = crate::Graphics::Resource::placed_desc_key(&range.desc);
    if range.content.is_none() && !range.cpu_read
    {
        let texinfo = range.texinfo;
        premise(KEPT_UNNAMED, || {
            format!("texinfo {texinfo:#x} handed out with no name: its textures are not kept")
        });
    }
    let mut record = Record {
        range: *range,
        key,
        shown: None,
        shown_name: None,
        shown_hashes: None,
        changes: VecDeque::new(),
        next_change: 0,
        cpu_image: None,
        loaded: None,
    };
    let mips = levels_of(&record);
    with_mips(|m| {
        open_change(
            &mut m.store,
            &mut record,
            range.first,
            (range.first, mips.max(range.first)),
        );
        let handle = insert(m, record);
        if handle != HANDLE
        {
            crate::Graphics::TextureEvents::handle_created(handle);
        }
        handle
    })
}

pub(in crate::Graphics::Resources::Mips) fn insert(m: &mut Mips, record: Record) -> u64
{
    let index = match m.free.pop_front()
    {
        Some(i) => i,
        None if m.slots.len() < (1 << INDEX_BITS) =>
        {
            m.slots.push(Slot {
                generation: 1,
                record: None,
            });
            m.slots.len() as u32 - 1
        }
        None =>
        {
            premise(UNKNOWN, || {
                "every handle index is in use: a handle of no record is handed out".into()
            });
            let _ = let_go(&mut m.store, &record);
            return HANDLE;
        }
    };
    let slot = &mut m.slots[index as usize];
    slot.record = Some(record);
    handle_of(index, slot.generation)
}

#[inline]
pub(in crate::Graphics::Resources::Mips) fn mip_record(
    m: &mut Mips,
    handle: u64,
) -> Result<&mut Record, usize>
{
    record(m, handle).and_then(|r| {
        if r.loaded.is_some()
        {
            Err(OTHER_KIND)
        }
        else
        {
            Ok(r)
        }
    })
}

pub(in crate::Graphics::Resources::Mips) fn free(m: &mut Mips, handle: u64)
{
    let Some((index, _)) = parts(handle) else
    {
        return;
    };
    let Some(slot) = m.slots.get_mut(index as usize) else
    {
        return;
    };
    slot.record = None;
    slot.generation = slot.generation.wrapping_add(1).max(1);
    m.free.push_back(index);
    crate::Graphics::TextureEvents::handle_released(handle);
}

pub fn set_levels(handle: u64, first: u32) -> Option<u32>
{
    with_mips(|m| {
        let r = match record_in(&mut m.slots, handle)
        {
            Ok(r) if r.loaded.is_none() => r,
            Ok(_) =>
            {
                premise(OTHER_KIND, || format!("set_levels({handle:#x}, {first})"));
                return None;
            }
            Err(kind) =>
            {
                premise(kind, || format!("set_levels({handle:#x}, {first})"));
                return None;
            }
        };

        let before = r
            .changes
            .iter()
            .rev()
            .find(|c| !c.read_failed)
            .map(|c| c.first)
            .or_else(|| r.shown.as_ref().map(|(first, ..)| *first))
            .unwrap_or_else(|| levels_of(r));
        add(if first < before { GROWN } else { SHRUNK }, 1);
        let end = before.max(first);
        open_change(&mut m.store, r, first, (first, end));
        Some(end)
    })
}

#[inline]
pub fn wants_reads(handle: u64) -> bool
{
    with_mips(|m| match mip_record(m, handle)
    {
        Ok(r) => kept_check() || !r.changes.back().is_some_and(|c| !c.issued && c.found),
        Err(_) => true,
    })
}

#[inline(always)]
pub fn not_read(len: u64)
{
    add(READS_SAVED, 1);
    add(READ_BYTES_SAVED, len);
}

pub fn read_into(handle: u64, offset: u64, len: u64) -> *mut u8
{
    if len == 0
    {
        return std::ptr::NonNull::<u8>::dangling().as_ptr();
    }
    add(READS, 1);
    add(READ_BYTES, len);

    /*Allocate and zero outside the global MIPS lock*/
    let memory = Memory::zeroed(len as usize);
    let at = memory.at;

    with_mips(|m| {
        let mut check = None;
        let change = match mip_record(m, handle)
        {
            Err(kind) =>
            {
                premise(kind, || {
                    format!("read_into({handle:#x}, {offset:#x}, {len:#x})")
                });
                None
            }
            Ok(r) =>
            {
                if offset.saturating_add(len) > r.range.size
                {
                    let size = r.range.size;
                    premise(PLACE, || {
                        format!(
                            "a read {offset:#x}+{len:#x} of handle {handle:#x} runs past its range of {size:#x} bytes"
                        )
                    });
                }
                let (key, kind, shifted) = (r.key, r.range.kind, r.range.shifted);
                match r.changes.back_mut().filter(|c| !c.issued)
                {
                    Some(c) if c.found =>
                    {
                        if let (true, Some(name), Some(shape), Some(hosted)) =
                            (kept_check(), c.name, c.shape.as_ref(), c.hosted.as_ref())
                        {
                            check = Some(Box::new(Check {
                                name,
                                key,
                                kind,
                                shifted,
                                first: c.first,
                                new: c.new,
                                shape: Arc::clone(shape),
                                hosted: Arc::clone(hosted),
                                expected: c.found_hashes.clone(),
                            }));
                        }
                        else
                        {
                            premise(KEPT_READ, || {
                                format!(
                                    "read_into({handle:#x}, {offset:#x}, {len:#x}) of a change answered from the store"
                                )
                            });
                        }
                        None
                    }
                    Some(c) =>
                    {
                        c.open += 1;
                        Some(c.id)
                    }
                    None =>
                    {
                        premise(NO_CHANGE, || {
                            format!(
                                "read_into({handle:#x}, {offset:#x}, {len:#x}) with no change open"
                            )
                        });
                        None
                    }
                }
            }
        };

        m.buffers.insert(
            at as usize,
            Buffer {
                handle,
                change,
                offset,
                memory,
                landed: BTreeMap::new(),
                covered: 0,
                failed: false,
                check,
            },
        );
        BUFFERS.fetch_add(1, Relaxed);
        at
    })
}
