use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, RwLock};



#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(u8)]
pub(crate) enum Heap {
    WcHeap = 0,
    Coherent = 1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub(crate) enum Out {
    GpuWrite = 0,

    Readback = 1,

    Elsewhere = 2,

    Over = 3,

    Api = 4,

    ReadbackObject = 5,
}

const OUTS: usize = 6;


#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub(crate) enum Leave {
    ReadLock = 1,

    ShaderWrites = 2,

    CopyDest = 3,

    LayerWrite = 4,
}

const LEAVES: usize = 4;


pub(crate) struct Object {
    pub(crate) start: usize,
    pub(crate) len: usize,
    #[allow(dead_code)]
    bind: u16,
    #[allow(dead_code)]
    mem_flags: u16,
    heap: Heap,

    left: AtomicU8,

    open: AtomicU32,

    events: AtomicU64,

    by_api: bool,

    borrowed: bool,

    #[allow(dead_code)]
    used: AtomicBool,


}

impl Object {
    pub(crate) fn new(
        start: usize,
        len: usize,
        bind: u16,
        mem_flags: u16,
        heap: Heap,
        by_api: bool,
        borrowed: bool,
    ) -> Arc<Object> {
        Arc::new(Object {
            start,
            len,
            bind,
            mem_flags,
            heap,
            left: AtomicU8::new(0),
            open: AtomicU32::new(0),
            events: AtomicU64::new(0),
            by_api,
            borrowed,
            used: AtomicBool::new(false),
        })
    }

    pub(crate) fn in_class(&self) -> bool {
        self.left.load(Relaxed) == 0
    }

    pub(crate) fn lock_open(&self) -> bool {
        self.open.load(Relaxed) > 0
    }

    pub(crate) fn leave(&self, why: Leave) {
        if self
            .left
            .compare_exchange(0, why as u8, Relaxed, Relaxed)
            .is_err()
        {
            return;
        }
        add(LEFT + why as usize - 1, 1);
        crate::Graphics::Descriptor::Stage::changed(self.start as u64, (self.start + self.len) as u64);
    }



    pub(crate) fn first_use(&self) {
        self.used.store(true, Relaxed);
    }
}

static OBJECTS: RwLock<BTreeMap<usize, Arc<Object>>> = RwLock::new(BTreeMap::new());

static ANY: AtomicBool = AtomicBool::new(false);

fn objects() -> std::sync::RwLockReadGuard<'static, BTreeMap<usize, Arc<Object>>> {
    OBJECTS.read().unwrap_or_else(|e| e.into_inner())
}

fn objects_mut() -> std::sync::RwLockWriteGuard<'static, BTreeMap<usize, Arc<Object>>> {
    OBJECTS.write().unwrap_or_else(|e| e.into_inner())
}

#[inline]
pub(crate) fn any() -> bool {
    ANY.load(Relaxed)
}

pub(crate) fn registered_over(start: usize, len: usize) {
    if EVER[OVERLAID].fetch_add(1, Relaxed) == 0 {
        tracing::warn!(
            start = format_args!("{start:#x}"),
            len,
            "buffer objects: another buffer was registered over an object of the class, whose copy is not its own \
             (said once; counted)"
        );
    }
}

fn meeting(
    map: &BTreeMap<usize, Arc<Object>>,
    at: usize,
    end: usize,
) -> impl Iterator<Item = &Arc<Object>> {
    map.range(..end)
        .rev()
        .take_while(move |(_, o)| o.start + o.len > at)
        .map(|(_, o)| o)
}

pub(crate) fn decide(bind: u16, mem_flags: u16, start: usize, len: usize) -> Result<Heap, Out> {
    if bind & 0x80 != 0 || bind == 0x104 || bind == 0x108 {
        return Err(Out::GpuWrite);
    }
    if (mem_flags >> 3) & 2 != 0 {
        return Err(Out::Readback);
    }
    if crate::Graphics::Regions::in_wc_heap(start, len) {
        Ok(Heap::WcHeap)
    } else if crate::Graphics::Regions::in_coherent(start, len) {
        Ok(Heap::Coherent)
    } else {
        Err(Out::Elsewhere)
    }
}

pub(crate) fn left_out(why: Out) {
    add(OUT + why as usize, 1);
}

pub(crate) fn created(object: &Arc<Object>) -> Vec<Arc<Object>> {
    let stale: Vec<Arc<Object>> = {
        let mut map = objects_mut();
        let over: Vec<usize> = meeting(&map, object.start, object.start + object.len)
            .filter(|o| !Arc::ptr_eq(o, object))
            .map(|o| o.start)
            .collect();
        let stale: Vec<Arc<Object>> = over.into_iter().filter_map(|s| map.remove(&s)).collect();
        map.insert(object.start, object.clone());
        ANY.store(true, Relaxed);
        stale
    };
    add(CREATED + object.heap as usize, 1);
    add(CREATED_BYTES + object.heap as usize, object.len as u64);
    add(if object.by_api { BY_API } else { AT_RETURN }, 1);
    add(STALE, stale.len() as u64);

    stale
}

pub(crate) fn allocated_over(start: usize, len: usize) -> Vec<Arc<Object>> {
    if !ANY.load(Relaxed) || len == 0 {
        return Vec::new();
    }
    let mut map = objects_mut();
    let over: Vec<usize> = meeting(&map, start, start + len).map(|o| o.start).collect();
    let stale: Vec<Arc<Object>> = over.into_iter().filter_map(|s| map.remove(&s)).collect();
    add(STALE, stale.len() as u64);
    stale
}

pub(crate) fn meets(start: usize, len: usize) -> bool {
    ANY.load(Relaxed)
        && meeting(&objects(), start, start.saturating_add(len.max(1)))
            .next()
            .is_some()
}

pub(crate) fn created_borrowed(object: &Arc<Object>) -> bool {
    {
        let mut map = objects_mut();
        if meeting(&map, object.start, object.start + object.len)
            .next()
            .is_some()
        {
            return false;
        }
        map.insert(object.start, object.clone());
        ANY.store(true, Relaxed);
    }
    add(BORROWED_IN + object.heap as usize, 1);
    add(BORROWED_IN_BYTES + object.heap as usize, object.len as u64);
    true
}

pub(crate) fn borrowed_out(why: Out) {
    add(BORROWED_OUT + why as usize, 1);
}

pub(crate) fn released(start: usize) -> Option<Arc<Object>> {
    if !ANY.load(Relaxed) {
        return None;
    }
    let mut map = objects_mut();
    if map.get(&start).is_none_or(|o| o.borrowed) {
        return None;
    }
    let gone = map.remove(&start)?;
    drop(map);
    add(RELEASED, 1);
    Some(gone)
}

pub(crate) fn released_borrowed(start: usize) -> Option<Arc<Object>> {
    if !ANY.load(Relaxed) {
        return None;
    }
    let mut map = objects_mut();
    if !map.get(&start).is_some_and(|o| o.borrowed) {
        return None;
    }
    let gone = map.remove(&start)?;
    drop(map);
    add(BORROWED_RELEASED, 1);
    Some(gone)
}

pub(crate) fn at(start: usize) -> Option<Arc<Object>> {
    if !ANY.load(Relaxed) {
        return None;
    }
    objects().get(&start).cloned()
}

pub(crate) fn holding(address: usize) -> Option<Arc<Object>> {
    if !ANY.load(Relaxed) {
        return None;
    }
    let map = objects();
    map.range(..=address)
        .next_back()
        .map(|(_, o)| o)
        .filter(|o| address < o.start + o.len)
        .cloned()
}

pub(crate) fn in_one(at: usize, len: usize) -> bool {
    holding(at).is_some_and(|o| o.in_class() && at + len.max(1) <= o.start + o.len)
}

pub(crate) fn leave_over(at: usize, len: usize, why: Leave) {
    if !ANY.load(Relaxed) || len == 0 {
        return;
    }
    let hit: Vec<Arc<Object>> = meeting(&objects(), at, at.saturating_add(len))
        .filter(|o| o.in_class())
        .cloned()
        .collect();
    for o in hit {
        o.leave(why);
    }
}

#[inline]
pub(crate) fn layer_writes(at: usize, len: usize) {
    if ANY.load(Relaxed) {
        leave_over(at, len, Leave::LayerWrite);
    }
}

#[inline]
pub(crate) fn destination(at: usize, len: usize) {
    if ANY.load(Relaxed) {
        leave_over(at, len, Leave::CopyDest);
    }
}

static OPENED: AtomicU64 = AtomicU64::new(0);

pub(crate) fn lock_opened(object: &Object) {
    object.open.fetch_add(1, Relaxed);
    OPENED.fetch_add(1, std::sync::atomic::Ordering::Release);
    object.events.fetch_add(1, Relaxed);
    add(LOCKS, 1);
}

pub(crate) fn opened() -> u64 {
    OPENED.load(std::sync::atomic::Ordering::Acquire)
}

pub(crate) fn lock_closing(object: &Object) -> bool {
    let seen = object
        .open
        .try_update(Relaxed, Relaxed, |n| n.checked_sub(1))
        .is_ok();
    object.events.fetch_add(1, Relaxed);
    if !seen {
        add(CLOSES_UNSEEN, 1);
    }
    seen
}

#[derive(Clone, Copy)]
pub(crate) enum Closed {
    Sent,

    BeforeUse,
}

pub(crate) fn closed(object: &Object, how: Closed) {
    match how {
        Closed::Sent => {}
        Closed::BeforeUse => {
            add(CLOSES_BEFORE_USE, 1);
        }
    }
    let _ = object;
}

#[derive(Clone, Copy)]
pub(crate) enum Sent {
    First,

    Close,
}

pub(crate) fn sent(object: &Object, why: Sent, bytes: &[u8]) {
    let (n, b) = match why {
        Sent::First => (FIRST_USES, FIRST_BYTES),
        Sent::Close => (CLOSES, CLOSE_BYTES),
    };
    add(n, 1);
    add(b, bytes.len() as u64);
    let _ = object;
}

pub(crate) fn directory_declared() {
    add(DIRECTORY, 1);
}

pub(crate) fn lock_event(object: &Object) {
    object.events.fetch_add(1, Relaxed);
}

pub(crate) fn sent_at_submission(bytes: u64) {
    add(AT_SUBMIT, 1);
    add(AT_SUBMIT_BYTES, bytes);
}

pub(crate) fn no_upload() {
    add(NO_UPLOAD, 1);
}

pub(crate) fn upload_memory(arena: bool, bytes: u64) {
    if arena {
        add(ARENAS, 1);
        add(ARENA_BYTES, bytes);
    } else {
        add(OWN_UPLOADS, 1);
        add(OWN_UPLOAD_BYTES, bytes);
    }
}

const CREATED: usize = 0;
const CREATED_BYTES: usize = CREATED + 2;
const BY_API: usize = CREATED_BYTES + 2;
const AT_RETURN: usize = BY_API + 1;
const OUT: usize = AT_RETURN + 1;
const RELEASED: usize = OUT + OUTS;
const STALE: usize = RELEASED + 1;
const FIRST_USES: usize = STALE + 1;
const FIRST_BYTES: usize = FIRST_USES + 1;
const CLOSES: usize = FIRST_BYTES + 1;
const CLOSE_BYTES: usize = CLOSES + 1;
const CLOSES_BEFORE_USE: usize = CLOSE_BYTES + 1;
const CLOSES_UNSEEN: usize = CLOSES_BEFORE_USE + 1;
const LOCKS: usize = CLOSES_UNSEEN + 1;
const LEFT: usize = LOCKS + 1;
const USES_OPEN: usize = LEFT + LEAVES;
const SUBMITTED_OPEN: usize = USES_OPEN + 1;

const MISS: usize = SUBMITTED_OPEN + 1;
const NO_UPLOAD: usize = MISS + MISSES;
const ARENAS: usize = NO_UPLOAD + 1;
const ARENA_BYTES: usize = ARENAS + 1;
const OWN_UPLOADS: usize = ARENA_BYTES + 1;
const OWN_UPLOAD_BYTES: usize = OWN_UPLOADS + 1;
const CHECKS: usize = OWN_UPLOAD_BYTES + 1;
const CHECK_BYTES: usize = CHECKS + 1;
const CHANGED: usize = CHECK_BYTES + 1;
const UNREADABLE: usize = CHANGED + 1;
const OVERLAID: usize = UNREADABLE + 1;
const DIRECTORY: usize = OVERLAID + 1;
const AT_SUBMIT: usize = DIRECTORY + 1;
const AT_SUBMIT_BYTES: usize = AT_SUBMIT + 1;

const BORROWED_IN: usize = AT_SUBMIT_BYTES + 1;
const BORROWED_IN_BYTES: usize = BORROWED_IN + 2;
const BORROWED_OUT: usize = BORROWED_IN_BYTES + 2;
const BORROWED_RELEASED: usize = BORROWED_OUT + OUTS;
const N: usize = BORROWED_RELEASED + 1;

static EVER: [AtomicU64; N] = [const { AtomicU64::new(0) }; N];

#[inline]
fn add(what: usize, n: u64) {
    EVER[what].fetch_add(n, Relaxed);
}

#[allow(dead_code)]
#[derive(Clone, Copy)]
#[repr(u8)]
pub(crate) enum Miss {
    Crossing = 0,

    Unknown = 1,
}

const MISSES: usize = 2;









