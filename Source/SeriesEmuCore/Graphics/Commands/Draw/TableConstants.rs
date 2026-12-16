use super::*;

#[derive(Clone, Copy)]
pub(in crate::Graphics::Commands::Draw) struct Reads<'a> {
    pub(in crate::Graphics::Commands::Draw) named: &'a [Option<ResourceType>],
    pub(in crate::Graphics::Commands::Draw) bits: &'a [u64],
    pub(in crate::Graphics::Commands::Draw) picks: &'a [u32],
}

impl Reads<'_> {
    #[inline(always)]
    pub(in crate::Graphics::Commands::Draw) fn names(&self, k: u32) -> bool {
        self.named.get(k as usize).is_some_and(Option::is_some)
    }

    #[inline(always)]
    pub(in crate::Graphics::Commands::Draw) fn has(&self, k: u32) -> bool {
        self.names(k) || (!self.picks.is_empty() && self.picks.binary_search(&k).is_ok())
    }
}

#[derive(Default)]
pub(in crate::Graphics::Commands::Draw) struct SlotTable {
    pub(in crate::Graphics::Commands::Draw) table: u64,
    pub(in crate::Graphics::Commands::Draw) described: Described,
    pub(in crate::Graphics::Commands::Draw) built: Box<Built>,
}

impl SlotTable {
    #[inline(always)]
    pub(in crate::Graphics::Commands::Draw) fn forget(&mut self) {
        self.table = 0;
        self.described = Described::None;
        self.built.made = false;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub(in crate::Graphics::Commands::Draw) enum Own {
    None = 0,
    View = 1,
    Refused = 2,
    Place = 3,
}

pub(in crate::Graphics::Commands::Draw) const OWN_SHIFT: u32 = 30;
pub(in crate::Graphics::Commands::Draw) const OWED: u32 = 1 << 29;
pub(in crate::Graphics::Commands::Draw) const LASTS_SHIFT: u32 = 27;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub(in crate::Graphics::Commands::Draw) enum Lasts {
    Counts = 0,
    Opening = 1,
    List = 2,
}

impl Lasts {
    #[inline(always)]
    pub(in crate::Graphics::Commands::Draw) fn of(entry: u32) -> Lasts {
        match (entry >> LASTS_SHIFT) & 3 {
            1 => Lasts::Opening,
            2 => Lasts::List,
            _ => Lasts::Counts,
        }
    }
}

impl Own {
    #[inline(always)]
    pub(in crate::Graphics::Commands::Draw) fn of(entry: u32) -> Own {
        match entry >> OWN_SHIFT {
            1 => Own::View,
            2 => Own::Refused,
            3 => Own::Place,
            _ => Own::None,
        }
    }
}

pub(in crate::Graphics::Commands::Draw) struct Entry {
    pub(in crate::Graphics::Commands::Draw) word: u32,
    pub(in crate::Graphics::Commands::Draw) owed: bool,
    pub(in crate::Graphics::Commands::Draw) lasts: Lasts,
    pub(in crate::Graphics::Commands::Draw) own: Own,
}

#[derive(Clone, Copy)]
pub(in crate::Graphics::Commands::Draw) enum At {
    Slot(u8),
    Persistent(u32),
}

pub(in crate::Graphics::Commands::Draw) struct Placed {
    pub(in crate::Graphics::Commands::Draw) slot: u8,
    pub(in crate::Graphics::Commands::Draw) source: Source,
    pub(in crate::Graphics::Commands::Draw) len: usize,
    pub(in crate::Graphics::Commands::Draw) chunk: usize,
    pub(in crate::Graphics::Commands::Draw) offset: u64,
}

#[derive(Clone, Copy)]
pub(in crate::Graphics::Commands::Draw) enum Source {
    Table(At),
    Own(usize),
}

#[derive(Default)]
pub(in crate::Graphics::Commands::Draw) struct Seen {
    pub(in crate::Graphics::Commands::Draw) live: u64,
    pub(in crate::Graphics::Commands::Draw) list: u64,
    pub(in crate::Graphics::Commands::Draw) refresh: u64,
    pub(in crate::Graphics::Commands::Draw) textures: u64,
    pub(in crate::Graphics::Commands::Draw) opened: u64,
    pub(in crate::Graphics::Commands::Draw) named: Bits,
    pub(in crate::Graphics::Commands::Draw) read: Bits,
    pub(in crate::Graphics::Commands::Draw) write: Bits,
    pub(in crate::Graphics::Commands::Draw) texture: Bits,
    pub(in crate::Graphics::Commands::Draw) owned_read: Bits,
    pub(in crate::Graphics::Commands::Draw) owned_write: Bits,
    pub(in crate::Graphics::Commands::Draw) object_read: Bits,
    pub(in crate::Graphics::Commands::Draw) buffers_emptied: u64,
    pub(in crate::Graphics::Commands::Draw) textures_emptied: u64,
    pub(in crate::Graphics::Commands::Draw) objects_emptied: u64,
}

#[derive(Clone, Copy)]
pub(in crate::Graphics::Commands::Draw) enum Steady {
    Read,
    Any,
    Held { writes: bool },
    Object,
    Texture,
}

impl Steady {
    #[inline(always)]
    pub(in crate::Graphics::Commands::Draw) fn lasts(self) -> Lasts {
        match self {
            Steady::Read | Steady::Any | Steady::Texture => Lasts::Counts,
            Steady::Held { .. } => Lasts::List,
            Steady::Object => Lasts::Opening,
        }
    }
}

impl Seen {
    #[inline]
    pub(in crate::Graphics::Commands::Draw) fn clear(&mut self) {
        (self.live, self.list, self.refresh, self.textures) = (0, 0, 0, 0);
        self.named.clear();
        self.empty_list_bits();
    }

    #[inline]
    pub(in crate::Graphics::Commands::Draw) fn empty_list_bits(&mut self) {
        self.read.clear();
        self.write.clear();
        self.texture.clear();
        self.owned_read.clear();
        self.owned_write.clear();
        self.object_read.clear();
        self.buffers_emptied += 1;
        self.textures_emptied += 1;
        self.objects_emptied += 1;
    }

    #[inline]
    pub(in crate::Graphics::Commands::Draw) fn begin(&mut self, list: &HostList, live: u64) {
        if self.live != live {
            self.clear();
            self.live = live;
        }
        let id = list.id();
        if self.list != id {
            self.list = id;
            self.empty_list_bits();
            self.refresh = list.refresh_key().1;
            self.textures = list.texture_writes();
        }
    }

    #[inline]
    pub(in crate::Graphics::Commands::Draw) fn ready(
        &mut self,
        list: &HostList,
        n: usize,
        kind: ResourceType,
        texture: bool,
    ) -> Option<Lasts> {
        if texture {
            (kind == ResourceType::Srv && {
                self.textures_now(list);
                self.texture.test(n)
            })
            .then_some(Lasts::Counts)
        } else if kind == ResourceType::Uav {
            if self.owned_write.test(n) {
                return Some(Lasts::List);
            }
            self.refreshes_now(list);
            self.write.test(n).then_some(Lasts::Counts)
        } else {
            if self.owned_read.test(n) {
                return Some(Lasts::List);
            }
            if self.object_read.test(n) {
                return Some(Lasts::Opening);
            }
            self.refreshes_now(list);
            self.read.test(n).then_some(Lasts::Counts)
        }
    }

    #[inline]
    pub(in crate::Graphics::Commands::Draw) fn made_ready(
        &mut self,
        list: &HostList,
        n: usize,
        steady: Steady,
    ) {
        match steady {
            Steady::Held { writes } => {
                self.owned_read.set(n);
                if writes {
                    self.owned_write.set(n);
                }
            }
            Steady::Object => self.object_read.set(n),
            Steady::Read | Steady::Any => {
                self.refreshes_now(list);
                self.read.set(n);
                if matches!(steady, Steady::Any) {
                    self.textures_now(list);
                    self.write.set(n);
                    self.texture.set(n);
                }
            }
            Steady::Texture => {
                self.textures_now(list);
                self.texture.set(n);
            }
        }
    }

    #[inline]
    pub(in crate::Graphics::Commands::Draw) fn refreshes_now(&mut self, list: &HostList) {
        let epoch = list.refresh_key().1;
        if epoch != self.refresh {
            self.refresh = epoch;
            self.read.clear();
            self.write.clear();
            self.buffers_emptied += 1;
        }
    }

    #[inline]
    pub(in crate::Graphics::Commands::Draw) fn textures_now(&mut self, list: &HostList) {
        let writes = list.texture_writes();
        if writes != self.textures {
            self.textures = writes;
            self.texture.clear();
            self.textures_emptied += 1;
        }
    }

    #[inline]
    pub(in crate::Graphics::Commands::Draw) fn objects_now(&mut self) {
        let opened = crate::Graphics::BufferObjects::opened();
        if opened != self.opened {
            self.opened = opened;
            self.object_read.clear();
            self.objects_emptied += 1;
        }
    }
}

#[derive(Clone, Copy)]
pub(in crate::Graphics::Commands::Draw) enum Sight {
    Table,
    Carried,
    Fallback,
    Made,
    First,
    Repeat,
}

#[inline(always)]
#[allow(unused_variables)]
pub(in crate::Graphics::Commands::Draw) fn count_view(sight: Sight) {}

#[derive(Default)]
pub(in crate::Graphics::Commands::Draw) struct Bits {
    pub(in crate::Graphics::Commands::Draw) words: Vec<u64>,
    pub(in crate::Graphics::Commands::Draw) set: Vec<u32>,
}

impl Bits {
    #[inline(always)]
    pub(in crate::Graphics::Commands::Draw) fn test(&self, n: usize) -> bool {
        self.words
            .get(n >> 6)
            .is_some_and(|w| (w & (1u64 << (n & 63))) != 0)
    }

    #[inline]
    pub(in crate::Graphics::Commands::Draw) fn set(&mut self, n: usize) {
        let at = n >> 6;
        if at >= self.words.len() {
            self.words.resize(at + 1, 0);
        }
        if self.words[at] == 0 {
            self.set.push(at as u32);
        }
        self.words[at] |= 1u64 << (n & 63);
    }

    #[inline]
    pub(in crate::Graphics::Commands::Draw) fn clear(&mut self) {
        for at in self.set.drain(..) {
            self.words[at as usize] = 0;
        }
    }
}

pub(in crate::Graphics::Commands::Draw) const SINGLES_AT_ONCE: u32 = 16;

pub(in crate::Graphics::Commands::Draw) const LIST_MOST: u32 = 1 << 14;

#[inline(always)]
pub(in crate::Graphics::Commands::Draw) fn entries_in(
    heap: &crate::Graphics::Descriptor::Heap,
    table: u64,
) -> u32 {
    u32::try_from(heap.end().saturating_sub(table).div_ceil(32)).unwrap_or(u32::MAX)
}

#[inline]
pub(in crate::Graphics::Commands::Draw) fn piece_constants(
    list: &HostList,
    address: u64,
    size: u32,
) -> Option<Constants> {
    let from = crate::Graphics::Pieces::readable_unwritten(
        address,
        u64::from(size),
        crate::Graphics::Pieces::Reader::Constants,
    )?;
    let (buffer, offset, _, to) = list.scratch_view(u64::from(size))?;
    // SAFETY: `size` bytes of list scratch memory owned by the list.
    let into = unsafe { std::slice::from_raw_parts_mut(to, size as usize) };
    if !crate::Graphics::Host::read_title(from as *const u8, into) {
        return None;
    }
    Some(Constants::At(buffer.to_owned(), offset))
}

pub(in crate::Graphics::Commands::Draw) enum Constants {
    InHeap(u32),
    At(ID3D12Resource, u64),
}

#[cold]
#[inline(never)]
fn log_card_constant_copy(
    reason: &str,
    address: u64,
    size: u32,
    start: u64,
    len: u64,
) {
    static NAMED: std::sync::Mutex<Vec<u64>> = std::sync::Mutex::new(Vec::new());
    let mut named = NAMED.lock().unwrap_or_else(|e| e.into_inner());
    let page = address >> 16;
    if named.len() < 32 && !named.contains(&page) {
        named.push(page);
        tracing::debug!(
            "constant view: copied on the card ({reason}): title {address:#x}, {size} bytes, {:#x} bytes into \
             the copy of {start:#x}+{len:#x}",
            address - start,
        );
    }
}

pub(in crate::Graphics::Commands::Draw) fn table_constants(
    list: &HostList,
    host: &crate::Graphics::Descriptor::Host::HostHeap,
    memo: &mut Memo,
    address: u64,
    size: u32,
) -> Option<Constants> {
    let size_u64 = u64::from(size);
    let aligned_size = size_u64.next_multiple_of(256);

    if crate::Graphics::HeapFeed::holds(address, size_u64)
        && let Some(shadow) = memo.find(address, size_u64, Asker::Constants)
        && shadow.fed()
    {
        if let Some(units) = host.heap_view(address, size) {
            shadow.refresh(
                list,
                address,
                size_u64,
                Ask::sized(Who::TableCbv, size_u64),
            );
            return Some(Constants::InHeap(units));
        }
        if shadow.room(address) >= aligned_size
            && let Some(offset) = shadow.offset_in(address).filter(|&at| (at & 255) == 0)
        {
            shadow.refresh(
                list,
                address,
                size_u64,
                Ask::sized(Who::TableCbv, size_u64),
            );
            return Some(Constants::At(shadow.buffer.clone(), offset));
        }
    }

    let on_card = |shadow: &std::sync::Arc<crate::Graphics::Shadow::Shadow>| {
        shadow.refresh(
            list,
            address,
            size_u64,
            Ask::sized(Who::TableCbv, size_u64),
        );
        let gpu = shadow.gpu(address);
        let reason = if (gpu & 255) != 0 {
            if shadow.pieces_buffer()
                && let Some(at) = piece_constants(list, address, size)
            {
                return Some(at);
            }
            "not on 256 bytes of the host buffer"
        } else if shadow.room(address) < aligned_size {
            "no room for the view in the host buffer"
        } else if let Some(offset) = shadow.offset_in(address).filter(|&at| (at & 255) == 0) {
            return Some(Constants::At(shadow.buffer.clone(), offset));
        } else {
            "not on 256 bytes of the host buffer's own bytes"
        };

        let (start, len) = shadow.span();
        log_card_constant_copy(reason, address, size, start, len);
        list.card_constants_at(shadow, address, size_u64)
            .map(|(buffer, at)| Constants::At(buffer, at))
    };

    if crate::Graphics::Host::late()
        && crate::Graphics::Host::flights_write(address as usize, address as usize + size as usize)
        && let Some(shadow) = memo.find(address, size_u64, Asker::Constants)
        && !shadow.writes_stay()
        && crate::Graphics::Host::flights_write_only(
            &shadow,
            address as usize,
            address as usize + size as usize,
        )
        && let Some(at) = on_card(&shadow)
    {
        return Some(at);
    }
    if (crate::Graphics::Regions::owned(address as usize, size as usize)
        || crate::Graphics::Pieces::holds(address, size_u64))
        && let Some(shadow) = memo.find(address, size_u64, Asker::Constants)
        && shadow.owned()
        && let Some(at) = on_card(&shadow)
    {
        return Some(at);
    }
    if crate::Graphics::Regions::touches_owned(address as usize, size as usize) {
        crate::Graphics::Regions::refused(
            crate::Graphics::Regions::Refused::Constants,
            address as usize,
            size as usize,
        );
    }
    let (buffer, offset, _, to) = list.scratch_view(size_u64)?;
    list.defer_fill(
        to,
        address as *const u8,
        size as usize,
        crate::Graphics::Host::StepFrom::FillTable,
    );
    Some(Constants::At(buffer.to_owned(), offset))
}

pub(in crate::Graphics::Commands::Draw) static DRAWN: AtomicU64 = AtomicU64::new(0);

#[inline(always)]
pub(crate) fn drawn() -> u64 {
    DRAWN.load(Ordering::Relaxed)
}

#[inline(always)]
pub(crate) fn take_dropped() -> u64 {
    DROPPED.swap(0, Ordering::Relaxed)
}

#[inline(always)]
pub(crate) fn dropped_now() -> u64 {
    DROPPED.load(Ordering::Relaxed)
}

pub(in crate::Graphics::Commands::Draw) type RootSlot =
    (u32, Option<std::sync::Arc<crate::Graphics::Shadow::Shadow>>);

pub(crate) static HEAP_BUFFER_PASSES: AtomicU64 = AtomicU64::new(0);

pub(crate) static HEAP_BUFFER_MICROS: AtomicU64 = AtomicU64::new(0);

pub(crate) static HEAP_PASS_VIEWS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

pub(crate) static HEAP_PASS_WHY: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

pub(in crate::Graphics::Commands::Draw) struct Picked {
    pub(in crate::Graphics::Commands::Draw) copy:
        Option<(std::sync::Arc<crate::Graphics::Shadow::Shadow>, u64, u64)>,
    pub(in crate::Graphics::Commands::Draw) watch: (u64, u64),
    pub(in crate::Graphics::Commands::Draw) entry: Option<u32>,
}

#[derive(Default)]
pub(in crate::Graphics::Commands::Draw) struct Picks {
    pub(in crate::Graphics::Commands::Draw) passes: u64,
    pub(in crate::Graphics::Commands::Draw) seq: u64,
    pub(in crate::Graphics::Commands::Draw) ended: u64,
    pub(in crate::Graphics::Commands::Draw) slots: crate::Graphics::Host::FastMap<u32, Picked>,
    pub(in crate::Graphics::Commands::Draw) by_entry: std::collections::BTreeSet<(u32, u32)>,
    pub(in crate::Graphics::Commands::Draw) by_watch:
        std::collections::BTreeMap<(u64, u64), std::collections::BTreeSet<u32>>,
    pub(in crate::Graphics::Commands::Draw) max_watch_len: u64,
    pub(in crate::Graphics::Commands::Draw) spans: crate::Graphics::Host::FastMap<usize, Span>,
    pub(in crate::Graphics::Commands::Draw) views: u32,
}

pub(in crate::Graphics::Commands::Draw) struct Span {
    pub(in crate::Graphics::Commands::Draw) shadow: std::sync::Arc<crate::Graphics::Shadow::Shadow>,
    pub(in crate::Graphics::Commands::Draw) from: std::collections::BTreeMap<u64, u32>,
    pub(in crate::Graphics::Commands::Draw) to: std::collections::BTreeMap<u64, u32>,
}

pub(in crate::Graphics::Commands::Draw) static HEAP_PICKS: std::sync::Mutex<
    Option<std::collections::HashMap<usize, Picks>>,
> = std::sync::Mutex::new(None);

pub(crate) fn forget_heap(host: &crate::Graphics::Descriptor::Host::HostHeap) {
    let gone = {
        let mut guard = HEAP_PICKS.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .as_mut()
            .and_then(|kept| kept.remove(&(std::ptr::from_ref(host) as usize)))
    };
    drop(gone);
}
