use super::*;

#[derive(Debug, Clone, Default)]
pub(in crate::Graphics::Commands::Draw) enum Root {
    #[default]
    None,

    Table(u64),
    Constants(Vec<u32>),

    View(u64, u64),
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct VertexView {
    pub(in crate::Graphics::Commands::Draw) address: u64,
    pub(in crate::Graphics::Commands::Draw) size: u32,
    pub(in crate::Graphics::Commands::Draw) stride: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct IndexView {
    pub(in crate::Graphics::Commands::Draw) address: u64,
    pub(in crate::Graphics::Commands::Draw) size: u32,
    pub(in crate::Graphics::Commands::Draw) format: u32,
}

pub(in crate::Graphics::Commands::Draw) const DEPTH_WRITE: u32 = 0x10;

pub(in crate::Graphics::Commands::Draw) const DEPTH_READ: u32 = 0x20;

pub(crate) const BAKE_PIXEL_SHADERS: &[&str] = &[
    "c0a7fe77b1862e10",
    "0d1575a396dfe513",
    "b7cfd8dda91ebb6b",
    "280967ad158cee0b",
    "fa455c8a3c32577b",
    "fcee612943c008e0",
    "d126bcae5d5d8d26",
    "a467d848ace5810d",
    "8992ac65c3b6b5eb",
    "f9b6e2728e0628b0",
    "1b86ffadd1d70850",
    "8919e24c5ce2816a",
    "2a0d503ba0532798",
];

pub(crate) const BAKE_GEOMETRY_SHADERS: &[&str] = &[
    "089d6271be6650ef",
    "d4111a6e6ea49d91",
];

pub(crate) fn is_bake_shader_hash(hash: &str) -> bool {
    BAKE_PIXEL_SHADERS.contains(&hash) || BAKE_GEOMETRY_SHADERS.contains(&hash)
}

#[derive(Clone, Copy)]
pub(in crate::Graphics::Commands::Draw) enum Quad {
    Whole,

    Pixels(u32, bool),
}

#[derive(Default)]
pub(crate) struct State {
    pub(in crate::Graphics::Commands::Draw) pipeline: usize,

    pub(in crate::Graphics::Commands::Draw) heaps: [usize; 2],
    pub(in crate::Graphics::Commands::Draw) graphics: Vec<Root>,
    pub(in crate::Graphics::Commands::Draw) compute: Vec<Root>,
    pub(in crate::Graphics::Commands::Draw) vertex: [VertexView; 32],
    pub(in crate::Graphics::Commands::Draw) index: IndexView,

    pub(in crate::Graphics::Commands::Draw) targets: Vec<usize>,
    pub(in crate::Graphics::Commands::Draw) depth: usize,

    pub(in crate::Graphics::Commands::Draw) targets_key: u64,

    pub(in crate::Graphics::Commands::Draw) depth_state: u32,

    pub(in crate::Graphics::Commands::Draw) targets_noted: Option<((u64, u64), u32)>,

    pub(in crate::Graphics::Commands::Draw) topology: u32,

    pub(in crate::Graphics::Commands::Draw) topology_set: bool,
    pub(in crate::Graphics::Commands::Draw) target_handles: Vec<u64>,
    pub(in crate::Graphics::Commands::Draw) depth_handle: u64,
    pub(in crate::Graphics::Commands::Draw) targets_set: bool,

    pub(in crate::Graphics::Commands::Draw) target_views: Vec<crate::Graphics::Descriptor::RtvRecord>,
    pub(in crate::Graphics::Commands::Draw) depth_view: Option<crate::Graphics::Descriptor::RtvRecord>,
    pub(in crate::Graphics::Commands::Draw) viewports: Vec<D3D12_VIEWPORT>,
    pub(in crate::Graphics::Commands::Draw) scissors: Vec<RECT>,
    pub(in crate::Graphics::Commands::Draw) blend: Option<[f32; 4]>,
    pub(in crate::Graphics::Commands::Draw) stencil: Option<u32>,
    pub(in crate::Graphics::Commands::Draw) depth_bounds: Option<[f32; 2]>,

    pub(in crate::Graphics::Commands::Draw) quad_mask: Option<u64>,

    pub(in crate::Graphics::Commands::Draw) quad_classed: Option<(usize, Quad)>,

    pub(in crate::Graphics::Commands::Draw) quad_bits: u32,



    pub(in crate::Graphics::Commands::Draw) host_pipeline: usize,

    pub(in crate::Graphics::Commands::Draw) host_roots: [usize; 2],

    pub(in crate::Graphics::Commands::Draw) sent: Sent,
    pub(in crate::Graphics::Commands::Draw) host_heaps: [usize; 2],

    pub(in crate::Graphics::Commands::Draw) heap_tables: [(u64, u64); 2],

    /// fast heap tables: the last answers of the two heap tables
    /// (`crate::gfx::renderfast`).
    pub(in crate::Graphics::Commands::Draw) fast_tables: [crate::Graphics::RenderFast::Cached; 2],

    pub(in crate::Graphics::Commands::Draw) dynamic: Vec<(usize, u32, u32)>,

    pub(in crate::Graphics::Commands::Draw) held: Vec<HeldResource>,

    pub(in crate::Graphics::Commands::Draw) live: crate::Graphics::Descriptor::Stage::Live,

    pub(in crate::Graphics::Commands::Draw) seen: Seen,

    pub(in crate::Graphics::Commands::Draw) root_uav_slots: crate::Graphics::Host::FastMap<(usize, u64, u64), RootSlot>,

    pub(in crate::Graphics::Commands::Draw) clear_uav_slots: Vec<(usize, usize, i32, u32, u32)>,

    pub(in crate::Graphics::Commands::Draw) table_slots: [Vec<SlotTable>; 2],

    pub(in crate::Graphics::Commands::Draw) persistent: Vec<Box<Built>>,

    pub(in crate::Graphics::Commands::Draw) lent: Option<Box<Built>>,

    pub(in crate::Graphics::Commands::Draw) singles: (usize, Vec<u32>),

    pub(in crate::Graphics::Commands::Draw) list_views: crate::Graphics::Host::FastMap<(usize, usize), u32>,
    /// Recent transient tables of this list, graphics and compute
    /// ([`RecentFills`]).
    pub(in crate::Graphics::Commands::Draw) recent: [RecentFills; 2],

    pub(in crate::Graphics::Commands::Draw) tables_gone: bool,

    pub(in crate::Graphics::Commands::Draw) upload_blocks: Vec<UploadBlock>,

    pub(in crate::Graphics::Commands::Draw) part: u64,

    pub(in crate::Graphics::Commands::Draw) scratch: Scratch,

    pub(in crate::Graphics::Commands::Draw) memo: Memo,

    pub(in crate::Graphics::Commands::Draw) input_vertex: Option<InputKey>,
    pub(in crate::Graphics::Commands::Draw) input_index: Option<InputKey>,

    pub(in crate::Graphics::Commands::Draw) input_copies: Vec<(bool, std::sync::Arc<crate::Graphics::Shadow::Shadow>, u64, u64)>,
}

pub(in crate::Graphics::Commands::Draw) type InputKey = ((u64, u64), u64, u64, u32);

pub(in crate::Graphics::Commands::Draw) struct HeldResource(#[allow(dead_code)] pub(in crate::Graphics::Commands::Draw) ID3D12Resource);

// SAFETY: D3D12 resources are free-threaded.
unsafe impl Send for HeldResource {}

#[derive(Clone, Copy)]
pub(in crate::Graphics::Commands::Draw) enum Asker {
    Vertex,
    Index,
    RootCbv,
    ViewBias,
    Constants,
    Indirect,

    #[allow(dead_code)]
    TableView,

    RootSrv,
}

impl Asker {
}

pub(in crate::Graphics::Commands::Draw) struct PutTimer(pub(in crate::Graphics::Commands::Draw) u64);

impl Drop for PutTimer {
    fn drop(&mut self) {
        crate::Graphics::CpuCost::ended(crate::Graphics::CpuCost::PUT, self.0);
    }
}

pub(in crate::Graphics::Commands::Draw) const MEMO_SLOTS: usize = 64;

#[derive(Default)]
pub(in crate::Graphics::Commands::Draw) struct Memo {
    pub(in crate::Graphics::Commands::Draw) slots: Vec<Option<(u64, u64, std::sync::Arc<crate::Graphics::Shadow::Shadow>)>>,

    pub(in crate::Graphics::Commands::Draw) filled: usize,

    pub(in crate::Graphics::Commands::Draw) seq: u64,
    pub(in crate::Graphics::Commands::Draw) frame: u64,
}

impl Memo {
    pub(in crate::Graphics::Commands::Draw) fn clear(&mut self) {
        if self.filled > 0 {
            self.slots.iter_mut().for_each(|s| *s = None);
            self.filled = 0;
        }
    }

    #[track_caller]
    pub(in crate::Graphics::Commands::Draw) fn find(
        &mut self,
        address: u64,
        len: u64,
        asker: Asker,
    ) -> Option<std::sync::Arc<crate::Graphics::Shadow::Shadow>> {
        let _ = asker;

        if let Some(fed) = crate::Graphics::HeapFeed::copy_holding(address, len) {
            return Some(fed.clone());
        }

        let seq = crate::Graphics::Descriptor::Stage::seq();
        let frame = crate::Graphics::Frame::current();
        if seq != self.seq || frame != self.frame {
            self.clear();
            self.seq = seq;
            self.frame = frame;
        }
        if self.slots.is_empty() {
            self.slots.resize_with(MEMO_SLOTS, || None);
        }
        let h = (address ^ address >> 17 ^ len.rotate_left(29)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let i = (h >> 58) as usize % MEMO_SLOTS;
        if let Some((a, l, shadow)) = &self.slots[i]
            && *a == address
            && *l == len
        {
            shadow.used_again();
            return Some(shadow.clone());
        }
        let found = crate::Graphics::Shadow::find(address, len);
        if let Some(shadow) = &found {
            if self.slots[i].is_none() {
                self.filled += 1;
            }
            self.slots[i] = Some((address, len, shadow.clone()));
        }
        found
    }
}

/// The per-dispatch lists a stage's tables are built into, kept across
/// dispatches so building one allocates nothing.
pub(in crate::Graphics::Commands::Draw) struct Lists<'a> {
    pub(in crate::Graphics::Commands::Draw) words: &'a mut Vec<u32>,
    pub(in crate::Graphics::Commands::Draw) starts: &'a mut Vec<Placed>,
    pub(in crate::Graphics::Commands::Draw) selected: &'a mut Vec<u32>,
    pub(in crate::Graphics::Commands::Draw) twins: &'a mut Vec<(u32, View, View)>,
    pub(in crate::Graphics::Commands::Draw) viewed: &'a mut Vec<(u32, ResourceType)>,
    pub(in crate::Graphics::Commands::Draw) kinds: &'a mut Vec<Option<ResourceType>>,
}

#[derive(Default)]
pub(in crate::Graphics::Commands::Draw) struct Scratch {
    pub(in crate::Graphics::Commands::Draw) values: Vec<u32>,

    pub(in crate::Graphics::Commands::Draw) made: Vec<(u8, u32)>,

    pub(in crate::Graphics::Commands::Draw) addresses: Vec<u64>,
    pub(in crate::Graphics::Commands::Draw) constants: Vec<u32>,

    pub(in crate::Graphics::Commands::Draw) rtvs: Vec<D3D12_CPU_DESCRIPTOR_HANDLE>,

    pub(in crate::Graphics::Commands::Draw) words: Vec<u32>,
    pub(in crate::Graphics::Commands::Draw) starts: Vec<Placed>,
    pub(in crate::Graphics::Commands::Draw) selected: Vec<u32>,

    pub(in crate::Graphics::Commands::Draw) twins: Vec<(u32, View, View)>,
    pub(in crate::Graphics::Commands::Draw) viewed: Vec<(u32, ResourceType)>,
    pub(in crate::Graphics::Commands::Draw) kinds: Vec<Option<ResourceType>>,
}

impl Scratch {
    pub(in crate::Graphics::Commands::Draw) fn clear(&mut self) {
        use crate::Graphics::Host::Reuse;
        let Scratch {
            values,
            made,
            addresses,
            constants,
            rtvs,
            words,
            starts,
            selected,
            twins,
            viewed,
            kinds,
        } = self;
        values.reuse();
        made.reuse();
        addresses.reuse();
        constants.reuse();
        rtvs.reuse();
        words.reuse();
        starts.reuse();
        selected.reuse();
        twins.reuse();
        viewed.reuse();
        kinds.reuse();
    }
}

pub(in crate::Graphics::Commands::Draw) struct UploadBlock {
    pub(in crate::Graphics::Commands::Draw) start: u64,
    pub(in crate::Graphics::Commands::Draw) len: u64,

    pub(in crate::Graphics::Commands::Draw) copy: Option<(ID3D12Resource, u64, u64)>,
}

impl Drop for State {
    fn drop(&mut self) {
        for &(heap, first, n) in &self.dynamic {
            crate::Graphics::Descriptor::release_dynamic(heap, first, n);
        }
    }
}

impl State {
    pub(crate) fn tables_done(&mut self) {
        self.memo.clear();
        self.input_vertex = None;
        self.input_index = None;
        self.input_copies.clear();

        self.live.end();
        if self.tables_gone && self.dynamic.is_empty() {
            return;
        }
        if self.tables_gone {
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| {
                tracing::warn!("descriptor tables: a list ran again after they were given back")
            });
        }
        for (heap, first, n) in self.dynamic.drain(..) {
            crate::Graphics::Descriptor::release_dynamic(heap, first, n);
        }
        self.held.clear();
        self.root_uav_slots.clear();
        self.clear_uav_slots.clear();

        self.table_slots
            .iter_mut()
            .flatten()
            .for_each(|s| s.built.made = false);
        self.persistent.iter_mut().for_each(|b| b.made = false);
        self.singles.1.clear();
        self.list_views.clear();
        self.recent.iter_mut().for_each(RecentFills::clear);
        self.tables_gone = true;
    }
}

#[derive(Default)]
pub(in crate::Graphics::Commands::Draw) struct Built {
    pub(in crate::Graphics::Commands::Draw) made: bool,

    /// The change-log stamp and the count of unnamed placements its entries
    /// were resolved against, so a later resolve can tell whether one of them
    /// could have changed the descriptor it produced.
    pub(in crate::Graphics::Commands::Draw) seq: u64,
    pub(in crate::Graphics::Commands::Draw) other: u64,

    pub(in crate::Graphics::Commands::Draw) part: u64,
    pub(in crate::Graphics::Commands::Draw) list: u64,
    pub(in crate::Graphics::Commands::Draw) live: u64,
    pub(in crate::Graphics::Commands::Draw) heap: usize,
    pub(in crate::Graphics::Commands::Draw) writes: u64,

    pub(in crate::Graphics::Commands::Draw) counts: Counts,

    pub(in crate::Graphics::Commands::Draw) count: u32,

    pub(in crate::Graphics::Commands::Draw) entries: Vec<u32>,

    pub(in crate::Graphics::Commands::Draw) owed: u32,
    pub(in crate::Graphics::Commands::Draw) owing: Vec<u64>,

    pub(in crate::Graphics::Commands::Draw) at: Vec<u16>,

    pub(in crate::Graphics::Commands::Draw) words: Vec<u32>,

    pub(in crate::Graphics::Commands::Draw) bytes: Vec<u32>,

    pub(in crate::Graphics::Commands::Draw) chunk: usize,
    pub(in crate::Graphics::Commands::Draw) offset: u64,

    pub(in crate::Graphics::Commands::Draw) prior: bool,
    pub(in crate::Graphics::Commands::Draw) layout: u64,
    pub(in crate::Graphics::Commands::Draw) records: Vec<Option<[u64; 4]>>,

    pub(in crate::Graphics::Commands::Draw) before: Vec<u32>,
    pub(in crate::Graphics::Commands::Draw) before_bytes: Vec<u32>,

    pub(in crate::Graphics::Commands::Draw) found: Vec<u64>,
}

/// A transient table built earlier in this list ([`State::recent`]), kept so
/// a later fill of the same layout at another root slot is resolved entry by
/// entry against it, as against its own slot's last fill: an entry whose
/// record is the same is carried, every other one resolved anew. Recorded
/// 10 Dec: of ~16 500 transient tables a frame, ~4 700 had nothing before
/// them at their slot and resolved every entry.
#[derive(Default)]
pub(in crate::Graphics::Commands::Draw) struct RecentFill {
    pub(in crate::Graphics::Commands::Draw) valid: bool,
    pub(in crate::Graphics::Commands::Draw) layout: u64,
    pub(in crate::Graphics::Commands::Draw) part: u64,
    pub(in crate::Graphics::Commands::Draw) list: u64,
    pub(in crate::Graphics::Commands::Draw) live: u64,
    pub(in crate::Graphics::Commands::Draw) heap: usize,
    pub(in crate::Graphics::Commands::Draw) counts: Counts,
    pub(in crate::Graphics::Commands::Draw) count: u32,
    pub(in crate::Graphics::Commands::Draw) seq: u64,
    pub(in crate::Graphics::Commands::Draw) other: u64,
    pub(in crate::Graphics::Commands::Draw) chunk: usize,
    pub(in crate::Graphics::Commands::Draw) offset: u64,
    pub(in crate::Graphics::Commands::Draw) entries: Vec<u32>,
    pub(in crate::Graphics::Commands::Draw) bytes: Vec<u32>,
    pub(in crate::Graphics::Commands::Draw) words: Vec<u32>,
    pub(in crate::Graphics::Commands::Draw) at: Vec<u16>,
    pub(in crate::Graphics::Commands::Draw) records: Vec<Option<[u64; 4]>>,
}

pub(in crate::Graphics::Commands::Draw) const RECENT_FILLS: usize = 8;

#[derive(Default)]
pub(in crate::Graphics::Commands::Draw) struct RecentFills {
    pub(in crate::Graphics::Commands::Draw) fills: Vec<RecentFill>,
    pub(in crate::Graphics::Commands::Draw) next: usize,
}

impl RecentFills {
    pub(in crate::Graphics::Commands::Draw) fn clear(&mut self) {
        for f in &mut self.fills {
            f.valid = false;
        }
    }

    pub(in crate::Graphics::Commands::Draw) fn find(&self, layout: u64, part: u64, list: u64, live: u64, heap: usize, moved: u64) -> Option<usize> {
        self.fills.iter().position(|f| {
            f.valid
                && f.layout == layout
                && f.part == part
                && f.list == list
                && f.live == live
                && f.heap == heap
                && f.counts.moved == moved
        })
    }

    /// Makes `built` hold fill `i` as if it were its slot's last build.
    pub(in crate::Graphics::Commands::Draw) fn load(&self, i: usize, built: &mut Built) {
        let f = &self.fills[i];
        built.layout = f.layout;
        built.part = f.part;
        built.list = f.list;
        built.live = f.live;
        built.heap = f.heap;
        built.counts = f.counts;
        built.count = f.count;
        built.seq = f.seq;
        built.other = f.other;
        built.chunk = f.chunk;
        built.offset = f.offset;
        built.entries.clone_from(&f.entries);
        built.bytes.clone_from(&f.bytes);
        built.words.clone_from(&f.words);
        built.at.clone_from(&f.at);
        built.records.clone_from(&f.records);
    }

    pub(in crate::Graphics::Commands::Draw) fn note(&mut self, built: &Built) {
        if self.fills.len() < RECENT_FILLS {
            self.fills.push(RecentFill::default());
        }
        let i = self.next % self.fills.len();
        self.next = (i + 1) % RECENT_FILLS;
        // The same layout noted again replaces its older fill.
        let i = self
            .fills
            .iter()
            .position(|f| {
                f.valid
                    && f.layout == built.layout
                    && f.list == built.list
                    && f.live == built.live
                    && f.part == built.part
            })
            .unwrap_or(i);
        let f = &mut self.fills[i];
        f.valid = true;
        f.layout = built.layout;
        f.part = built.part;
        f.list = built.list;
        f.live = built.live;
        f.heap = built.heap;
        f.counts = built.counts;
        f.count = built.count;
        f.seq = built.seq;
        f.other = built.other;
        f.chunk = built.chunk;
        f.offset = built.offset;
        f.entries.clone_from(&built.entries);
        f.bytes.clone_from(&built.bytes);
        f.words.clone_from(&built.words);
        f.at.clone_from(&built.at);
        f.records.clone_from(&built.records);
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::Graphics::Commands::Draw) struct Counts {
    pub(in crate::Graphics::Commands::Draw) moved: u64,
    pub(in crate::Graphics::Commands::Draw) buffers: u64,
    pub(in crate::Graphics::Commands::Draw) textures: u64,
    pub(in crate::Graphics::Commands::Draw) objects: u64,
}
