#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::Graphics::ComObjects::{self, E_INVALIDARG, HRESULT, Iid, Object, QUERY_HEAP, Table, This, guid};
use crate::Graphics::Resource::PAGEABLE_IIDS;

const HEAP_IIDS: [Iid; 4] = [
    guid(
        0x0d9658ae,
        0xed45,
        0x469e,
        [0xa6, 0x1d, 0x97, 0x0e, 0xc5, 0x83, 0xca, 0xb4],
    ),
    PAGEABLE_IIDS[0],
    PAGEABLE_IIDS[1],
    PAGEABLE_IIDS[2],
];

pub(crate) const OCCLUSION: u32 = 0;
pub(crate) const BINARY_OCCLUSION: u32 = 1;
pub(crate) const TIMESTAMP: u32 = 2;
pub(crate) const PIPELINE_STATISTICS: u32 = 3;

const HEAP_OCCLUSION: u32 = 0;

pub(crate) const OLD: u64 = 1 << 20;

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub(crate) struct Desc {
    kind: u32,
    count: u32,
    nodes: u32,
}

pub(crate) struct Answers {
    words: Box<[[AtomicU64; 2]]>,
}

impl Answers {
    fn answer(&self, index: u32) -> usize {
        std::ptr::from_ref(&self.words[index as usize][0]) as usize
    }
}

#[repr(C)]
struct Heap {
    object: Object,
    desc: Desc,
    answers: Arc<Answers>,
}

fn heap<'a>(this: This) -> Option<&'a Heap> {
    if this.is_null() {
        return None;
    }
    // SAFETY: the title passes an object of ours; its table says which.
    let ours = unsafe { &*this }.table() == FUNCTIONS.0.as_ptr();
    // SAFETY: a heap of ours.
    ours.then(|| unsafe { &*this.cast::<Heap>() })
}

fn occlusion<'a>(this: This, index: u32) -> Option<&'a Heap> {
    let heap = heap(this).filter(|h| h.desc.kind == HEAP_OCCLUSION)?;
    if index >= heap.desc.count {
        count(C_BEYOND, 1);
        return None;
    }
    Some(heap)
}

pub(crate) extern "system" fn create(
    _: This,
    desc: *const Desc,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    // SAFETY: the title passes a description (null is tolerated).
    let Some(&desc) = (unsafe { desc.as_ref() }) else {
        return E_INVALIDARG;
    };
    tracing::debug!(?desc, "query heap: created");
    let words = (0..desc.count)
        .map(|_| [AtomicU64::new(OLD), AtomicU64::new(0)])
        .collect();
    let heap = Box::new(Heap {
        object: Object::new(&FUNCTIONS),
        desc,
        answers: Arc::new(Answers { words }),
    });
    ComObjects::hand_out(QUERY_HEAP, heap, iid, &HEAP_IIDS, out)
}

extern "system" fn query(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    ComObjects::answer(
        QUERY_HEAP,
        iid,
        ComObjects::is(iid, &HEAP_IIDS).then_some(this),
        out,
    )
}
extern "system" fn release(this: This) -> u32 {
    ComObjects::release_boxed::<Heap>(this)
}

static FUNCTIONS: Table<24> = {
    let mut f = ComObjects::d3d12_object(ComObjects::missing_table::<QUERY_HEAP, 24>());
    f[0] = query as *const ();
    f[2] = release as *const ();
    f[7] = ComObjects::parent_device as *const ();
    Table(f)
};

pub(crate) fn resolved(
    this: This,
    kind: u32,
    first: u32,
    n: u32,
) -> Option<(Arc<Answers>, Vec<usize>)> {
    count(C_RESOLVES + type_place(kind), 1);
    count(C_RESOLVED + type_place(kind), u64::from(n));
    if kind != OCCLUSION {
        return None;
    }
    let heap = heap(this).filter(|h| h.desc.kind == HEAP_OCCLUSION)?;
    let end = first.saturating_add(n);
    let inside = end.min(heap.desc.count);
    count(C_RESOLVED_BEYOND, u64::from(end - inside.max(first)));
    let at = (first..inside).map(|i| heap.answers.answer(i)).collect();
    Some((heap.answers.clone(), at))
}

pub(crate) fn landed(at: usize) -> u64 {
    // SAFETY: an answer of a heap the resolving list holds.
    let value = unsafe { &*(at as *const AtomicU64) }.load(Ordering::Relaxed);
    value
}

const CHUNK: u32 = 512;

const OPEN_MOST: usize = 64;

#[derive(Default)]
pub(crate) struct OnList {
    state: std::sync::Mutex<Queries>,

    open: std::sync::atomic::AtomicBool,
}

impl OnList {
    pub(crate) fn open(&self) -> bool {
        self.open.load(Ordering::Relaxed)
    }

    pub(crate) fn hold(&self, answers: Arc<Answers>) {
        self.state().hold(&answers);
    }
    fn state(&self) -> std::sync::MutexGuard<'_, Queries> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[derive(Default)]
struct Queries {
    chunks: Vec<Chunk>,

    used: u32,

    open: Vec<Open>,

    segment: Option<u32>,

    held: Vec<Arc<Answers>>,
}

struct Chunk {
    heap: windows::Win32::Graphics::Direct3D12::ID3D12QueryHeap,
    back: windows::Win32::Graphics::Direct3D12::ID3D12Resource,
    data: *const u64,
}

// SAFETY: D3D12 objects are free-threaded; `data` is a persistent mapping

unsafe impl Send for Chunk {}

pub(crate) struct Open {
    answers: Arc<Answers>,
    index: u32,

    draws: u64,
    recorded: u64,

    slots: Vec<u32>,

    fresh: bool,
    segments: u32,

    cut: bool,

    lost: bool,
}

impl Queries {
    fn hold(&mut self, answers: &Arc<Answers>) {
        if !self.held.iter().any(|a| Arc::ptr_eq(a, answers)) {
            self.held.push(answers.clone());
        }
    }

    fn flush(&self, list: &crate::Graphics::Host::HostList, o: &mut Open) {
        let at = o.answers.answer(o.index) as *mut u8;
        if std::mem::take(&mut o.fresh) {
            list.defer_write(at, crate::Graphics::Queue::Written::Own(0), 8);
        }
        for slot in o.slots.drain(..) {
            let chunk = &self.chunks[(slot / CHUNK) as usize];
            // SAFETY: inside the chunk's mapping.
            let from = unsafe { chunk.data.add((slot % CHUNK) as usize) } as usize;
            list.defer_write(at, crate::Graphics::Queue::Written::Add(from), 8);
        }
    }

    fn end_segment(&mut self, list: &crate::Graphics::Host::HostList) {
        let Some(slot) = self.segment.take() else {
            return;
        };
        let chunk = &self.chunks[(slot / CHUNK) as usize];
        // SAFETY: an open list; our heap, the slot begun on it.
        unsafe {
            list.list.EndQuery(
                &chunk.heap,
                windows::Win32::Graphics::Direct3D12::D3D12_QUERY_TYPE_OCCLUSION,
                slot % CHUNK,
            )
        };
        for q in &mut self.open {
            q.segments += 1;
            q.slots.push(slot);
        }
    }

    fn begin_segment(&mut self, list: &crate::Graphics::Host::HostList) {
        if self.open.is_empty() {
            return;
        }
        let slot = self.used;
        if (slot / CHUNK) as usize >= self.chunks.len() {
            match chunk() {
                Some(c) => self.chunks.push(c),
                None => {
                    for q in &mut self.open {
                        q.lost = true;
                    }
                    return;
                }
            }
        }
        self.used += 1;
        let chunk = &self.chunks[(slot / CHUNK) as usize];
        // SAFETY: an open list and our heap; no other host occlusion query

        unsafe {
            list.list.BeginQuery(
                &chunk.heap,
                windows::Win32::Graphics::Direct3D12::D3D12_QUERY_TYPE_OCCLUSION,
                slot % CHUNK,
            )
        };
        self.segment = Some(slot);
    }
}

fn finish(list: &crate::Graphics::Host::HostList, q: &Open) {
    let why = if q.lost {
        Some(C_NO_SLOT)
    } else if q.draws > 0 && q.recorded == 0 {
        Some(C_NONE_DRAWN)
    } else {
        None
    };
    if let Some(why) = why {
        count(why, 1);
        list.defer_write(
            q.answers.answer(q.index) as *mut u8,
            crate::Graphics::Queue::Written::Own(OLD),
            8,
        );
    }
}

fn chunk() -> Option<Chunk> {
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
    let device = &crate::Graphics::Host::host()?.device;
    let mut heap: Option<ID3D12QueryHeap> = None;
    let mut back: Option<ID3D12Resource> = None;
    let mut data = std::ptr::null_mut();
    let readback = D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_READBACK,
        ..Default::default()
    };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: u64::from(CHUNK) * 8,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        ..Default::default()
    };
    // SAFETY: plain object creation; a read-back buffer stays mapped (it

    let made = unsafe {
        device
            .CreateQueryHeap(
                &D3D12_QUERY_HEAP_DESC {
                    Type: D3D12_QUERY_HEAP_TYPE_OCCLUSION,
                    Count: CHUNK,
                    NodeMask: 0,
                },
                &mut heap,
            )
            .and_then(|()| {
                device.CreateCommittedResource(
                    &readback,
                    D3D12_HEAP_FLAG_NONE,
                    &desc,
                    D3D12_RESOURCE_STATE_COPY_DEST,
                    None,
                    &mut back,
                )
            })
            .and_then(|()| {
                back.as_ref()
                    .ok_or_else(windows::core::Error::empty)?
                    .Map(0, None, Some(&mut data))
            })
    };
    if let Err(e) = made {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| tracing::warn!(error = %e, "occlusion queries: no host query heap, app queries answer a million samples"));
        return None;
    }
    count(C_CHUNKS, 1);
    crate::Graphics::HostMemory::committed(
        crate::Graphics::HostMemory::Pool::ReadBack,
        &readback,
        back.as_ref()?,
    );
    crate::Graphics::Host::name(back.as_ref()?, || "host occlusion query results".into());
    Some(Chunk {
        heap: heap?,
        back: back?,
        data: data.cast(),
    })
}

pub(crate) fn begin(list: &crate::Graphics::Host::HostList, heap: This, kind: u32, index: u32) {
    count(C_BEGINS + type_place(kind), 1);
    if kind != OCCLUSION {
        return;
    }
    let Some(heap) = occlusion(heap, index) else {
        return;
    };
    let mut q = list.queries().state();
    q.hold(&heap.answers);
    q.end_segment(list);

    if let Some(at) = q
        .open
        .iter()
        .position(|o| Arc::ptr_eq(&o.answers, &heap.answers) && o.index == index)
    {
        q.open.remove(at);
        count(C_TWICE, 1);
    }
    if q.open.len() >= OPEN_MOST {
        count(C_FULL, 1);
        list.defer_write(
            heap.answers.answer(index) as *mut u8,
            crate::Graphics::Queue::Written::Own(OLD),
            8,
        );
        q.begin_segment(list);
        return;
    }
    q.open.push(Open {
        answers: heap.answers.clone(),
        index,
        draws: 0,
        recorded: 0,
        slots: Vec::new(),
        fresh: true,
        segments: 0,
        cut: false,
        lost: false,
    });
    q.begin_segment(list);
    list.queries().open.store(true, Ordering::Relaxed);
}

pub(crate) fn end(list: &crate::Graphics::Host::HostList, heap: This, kind: u32, index: u32) {
    count(C_ENDS + type_place(kind), 1);
    if kind != OCCLUSION {
        return;
    }
    let Some(heap) = occlusion(heap, index) else {
        return;
    };
    let mut q = list.queries().state();
    q.hold(&heap.answers);
    match q
        .open
        .iter()
        .position(|o| Arc::ptr_eq(&o.answers, &heap.answers) && o.index == index)
    {
        None => {
            count(C_UNBEGUN, 1);
            list.defer_write(
                heap.answers.answer(index) as *mut u8,
                crate::Graphics::Queue::Written::Own(OLD),
                8,
            );
        }
        Some(at) => {
            q.end_segment(list);
            let mut o = q.open.remove(at);
            q.flush(list, &mut o);
            finish(list, &o);
            q.begin_segment(list);
        }
    }
    list.queries()
        .open
        .store(!q.open.is_empty(), Ordering::Relaxed);
}

pub(crate) fn drawn(list: &crate::Graphics::Host::HostList, ran: bool, what: impl FnOnce() -> String) {
    let mut q = list.queries().state();
    if q.open.is_empty() {
        return;
    }
    for o in &mut q.open {
        o.draws += 1;
        o.recorded += u64::from(ran);
    }
    drop(q);
    let _ = what;
}

pub(crate) fn outside(list: &crate::Graphics::Host::HostList, work: impl FnOnce()) {
    if !list.queries().open() {
        return work();
    }
    list.queries().state().end_segment(list);
    work();
    list.queries().state().begin_segment(list);
}

pub(crate) fn hand_over(list: &crate::Graphics::Host::HostList) -> Vec<Open> {
    let mut q = list.queries().state();
    q.end_segment(list);
    list.queries().open.store(false, Ordering::Relaxed);
    let mut open = std::mem::take(&mut q.open);
    for o in &mut open {
        q.flush(list, o);
        o.cut = true;
    }
    open
}

pub(crate) fn take_over(list: &crate::Graphics::Host::HostList, open: Vec<Open>) {
    if open.is_empty() {
        return;
    }
    let mut q = list.queries().state();
    for o in &open {
        q.hold(&o.answers);
    }
    q.open = open;
    q.begin_segment(list);
    list.queries().open.store(true, Ordering::Relaxed);
}

pub(crate) fn close(list: &crate::Graphics::Host::HostList) {
    use windows::Win32::Graphics::Direct3D12::D3D12_QUERY_TYPE_OCCLUSION;
    let mut q = list.queries().state();
    if q.used == 0 && q.open.is_empty() {
        return;
    }
    q.end_segment(list);
    list.queries().open.store(false, Ordering::Relaxed);
    for o in q.open.drain(..) {
        count(C_OPEN_AT_CLOSE, 1);
        list.defer_write(
            o.answers.answer(o.index) as *mut u8,
            crate::Graphics::Queue::Written::Own(OLD),
            8,
        );
    }
    let used = q.used;
    for (i, chunk) in q.chunks.iter().enumerate() {
        let from = i as u32 * CHUNK;
        if from >= used {
            break;
        }
        // SAFETY: an open list; our heap and read-back buffer, the slots

        unsafe {
            list.list.ResolveQueryData(
                &chunk.heap,
                D3D12_QUERY_TYPE_OCCLUSION,
                0,
                (used - from).min(CHUNK),
                &chunk.back,
                0,
            )
        };
    }
}

pub(crate) fn reset(list: &crate::Graphics::Host::HostList) {
    let mut q = list.queries().state();
    q.used = 0;
    q.segment = None;
    q.open.clear();
    q.held.clear();
    list.queries().open.store(false, Ordering::Relaxed);
}

const C_BEGINS: usize = 0;
const C_ENDS: usize = 5;
const C_RESOLVES: usize = 10;
const C_RESOLVED: usize = 15;
const C_BEYOND: usize = 20;
const C_RESOLVED_BEYOND: usize = 21;
const C_OPEN_AT_CLOSE: usize = 26;
const C_UNBEGUN: usize = 27;
const C_NONE_DRAWN: usize = 28;
const C_NO_SLOT: usize = 29;
const C_FULL: usize = 30;
const C_TWICE: usize = 31;
const C_CHUNKS: usize = 40;




fn count(at: usize, n: u64) {
    let _ = (at, n);
}

fn type_place(kind: u32) -> usize {
    match kind {
        OCCLUSION | BINARY_OCCLUSION | TIMESTAMP | PIPELINE_STATISTICS => kind as usize,
        _ => 4,
    }
}

