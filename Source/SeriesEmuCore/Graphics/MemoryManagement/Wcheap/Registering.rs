use super::*;

#[derive(Clone, Copy)]
pub(in crate::Graphics::MemoryManagement::Wcheap) struct Creating {
    pub(in crate::Graphics::MemoryManagement::Wcheap) bind: u16,
    pub(in crate::Graphics::MemoryManagement::Wcheap) mem_flags: u16,

    pub(in crate::Graphics::MemoryManagement::Wcheap) allocates: bool,
    pub(in crate::Graphics::MemoryManagement::Wcheap) initial_data: bool,

    pub(in crate::Graphics::MemoryManagement::Wcheap) ring: bool,

    pub(in crate::Graphics::MemoryManagement::Wcheap) taken_ring: bool,

    pub(in crate::Graphics::MemoryManagement::Wcheap) object_ring: bool,

    pub(in crate::Graphics::MemoryManagement::Wcheap) registered: Option<(usize, usize, bool)>,

    pub(in crate::Graphics::MemoryManagement::Wcheap) readback: bool,

    pub(in crate::Graphics::MemoryManagement::Wcheap) decided: Option<Result<crate::Graphics::BufferObjects::Heap, crate::Graphics::BufferObjects::Out>>,
}

pub fn ring_filling(entering: bool) {
    RING_DEPTH.with(|d| {
        d.set(if entering {
            d.get() + 1
        } else {
            d.get().saturating_sub(1)
        })
    });
}

pub fn taken_rings_making(entering: bool) {
    TAKEN_RING_DEPTH.with(|d| {
        d.set(if entering {
            d.get() + 1
        } else {
            d.get().saturating_sub(1)
        })
    });
}

pub fn object_rings_making(entering: bool) {
    OBJECT_RING_DEPTH.with(|d| {
        d.set(if entering {
            d.get() + 1
        } else {
            d.get().saturating_sub(1)
        })
    });
}

pub(in crate::Graphics::MemoryManagement::Wcheap) fn take_bind(bind: u16) -> bool {
    bind & 0x80 != 0 || bind == 0x104 || bind == 0x108
}

pub(in crate::Graphics::MemoryManagement::Wcheap) fn class_bind(c: &Creating) -> u16 {
    if c.object_ring && c.bind & 0x80 == 0 {
        c.bind & !0x100
    } else {
        c.bind
    }
}

pub fn creating(bind: u16, mem_flags: u16, allocates: bool, initial_data: bool) {
    let ring = RING_DEPTH.with(Cell::get) > 0;
    let taken_ring = ring && TAKEN_RING_DEPTH.with(Cell::get) > 0;
    let object_ring = ring && OBJECT_RING_DEPTH.with(Cell::get) > 0;
    CREATING.with(|c| {
        c.set(Some(Creating {
            bind,
            mem_flags,
            allocates,
            initial_data,
            ring,
            taken_ring,
            object_ring,
            registered: None,
            readback: false,
            decided: None,
        }))
    });
    OBJECT.with(|o| o.borrow_mut().take());
}

#[derive(Clone, Copy)]
#[repr(u8)]
pub(in crate::Graphics::MemoryManagement::Wcheap) enum Left {
    Ring,

    Readback,

    Overlap,
}

pub(crate) fn registering(start: usize, len: usize) -> crate::Graphics::Shadow::Registered {
    use crate::Graphics::Shadow::Registered;
    let Some(mut c) = CREATING.with(Cell::get) else {
        return Registered::Mirrored;
    };
    if c.registered.is_some() {
        return Registered::Mirrored;
    }

    if c.allocates
        && c.bind & 0x80 != 0
        && (c.mem_flags >> 3) & 2 != 0
        && c.mem_flags & 0x1F80 != 0x980
        && len > 0
    {
        let coherent = crate::Graphics::Regions::in_coherent(start, len);
        if (coherent || crate::Graphics::Regions::in_wc_heap(start, len))
            && crate::Graphics::Regions::take(start, len)
        {
            c.registered = Some((start, len, true));
            c.readback = true;
            c.decided = Some(Err(crate::Graphics::BufferObjects::Out::ReadbackObject));
            CREATING.with(|cell| cell.set(Some(c)));
            crate::Graphics::CopyBack::Readbacks::created(start, len, coherent);
            return Registered::Taken(true);
        }
    }
    let candidate = c.allocates
        && take_bind(class_bind(&c))
        && c.mem_flags & 3 <= 1
        && c.mem_flags & 0x1F80 != 0x980
        && crate::Graphics::Regions::in_wc_heap(start, len);
    let left = if !candidate {
        None
    } else if c.ring && !c.taken_ring {
        Some(Left::Ring)
    } else if (c.mem_flags >> 3) & 2 != 0 {
        Some(Left::Readback)
    } else if !crate::Graphics::Regions::take(start, len) {
        Some(Left::Overlap)
    } else {
        None
    };
    let taken = candidate && left.is_none();
    c.registered = Some((start, len, taken));

    let object = if taken {
        c.decided = Some(Err(crate::Graphics::BufferObjects::Out::GpuWrite));
        None
    } else if c.allocates && len > 0 && c.mem_flags & 0x1F80 != 0x980 {
        let decided = crate::Graphics::BufferObjects::decide(class_bind(&c), c.mem_flags, start, len);
        c.decided = Some(decided);
        decided.ok().map(|heap| {
            crate::Graphics::BufferObjects::Object::new(start, len, c.bind, c.mem_flags, heap, true, false)
        })
    } else {
        None
    };
    CREATING.with(|cell| cell.set(Some(c)));
    let _ = left;
    if let Some(object) = object {
        OBJECT.with(|o| *o.borrow_mut() = Some(object.clone()));
        return Registered::Uploaded(object);
    }
    if taken {
        Registered::Taken(c.initial_data)
    } else {
        Registered::Mirrored
    }
}

pub(in crate::Graphics::MemoryManagement::Wcheap) fn object_created(resource: &Resource) -> bool {
    let Some(mut c) = CREATING.with(Cell::get) else {
        return false;
    };
    let object = match OBJECT.with(|o| o.borrow_mut().take()) {
        Some(object) => {
            if object.start != resource.memory {
                static SAID: std::sync::Once = std::sync::Once::new();
                SAID.call_once(|| {
                    tracing::warn!(
                        registered = format_args!("{:#x}", object.start),
                        memory = format_args!("{:#x}", resource.memory),
                        "buffer objects: the resource registered inside a creation is not at the buffer's memory (said once)"
                    );
                });
            }
            Some(object)
        }
        None if c.registered.is_none()
            && resource.memory != 0
            && resource.len > 0
            && !resource.texture() =>
        {
            let decided = crate::Graphics::BufferObjects::decide(
                class_bind(&c),
                c.mem_flags,
                resource.memory,
                resource.len,
            );
            c.decided = Some(decided);
            CREATING.with(|cell| cell.set(Some(c)));
            decided.ok().map(|heap| {
                let object = crate::Graphics::BufferObjects::Object::new(
                    resource.memory,
                    resource.len,
                    c.bind,
                    c.mem_flags,
                    heap,
                    false,
                    false,
                );
                crate::Graphics::Shadow::register_object(object.clone());
                object
            })
        }
        None => None,
    };

    let stale = match &object {
        Some(object) => crate::Graphics::BufferObjects::created(object),
        None => crate::Graphics::BufferObjects::allocated_over(resource.memory, resource.len),
    };
    for gone in stale {
        crate::Graphics::Shadow::let_go_object(&gone);
    }
    object.is_some_and(|o| o.start == resource.memory)
}

pub fn create_ended(ok: bool) {
    OBJECT.with(|o| o.borrow_mut().take());
    let Some(c) = CREATING.with(Cell::take) else {
        return;
    };
    if ok && let Some(Err(why)) = c.decided {
        crate::Graphics::BufferObjects::left_out(why);
    }
    if let Some((start, len, true)) = c.registered {
        if c.readback {
            if !ok {
                crate::Graphics::CopyBack::Readbacks::released(start);
                crate::Graphics::Regions::untake(start);
                crate::Graphics::Shadow::let_go_taken(start as u64);
            }
            let _ = len;
        } else if ok {
            let _ = len;
        } else {
            crate::Graphics::Regions::untake(start);
            crate::Graphics::Shadow::let_go_taken(start as u64);
        }
    } else if ok
        && c.registered.is_none()
        && c.allocates
        && take_bind(class_bind(&c))
        && c.mem_flags & 3 <= 1
    {
    }
}

pub fn created_borrowed(resource: Resource) {
    use crate::Graphics::BufferObjects::Out;
    if !BORROWED_RELEASES.load(Relaxed)
        || resource.memory == 0
        || resource.len == 0
        || resource.texture()
    {
        return;
    }
    let (start, len) = (resource.memory, resource.len);
    if !crate::Graphics::Regions::in_wc_heap(start, 0) && !crate::Graphics::Regions::in_coherent(start, 0) {
        return;
    }
    let Some(c) = CREATING.with(Cell::get) else {
        return;
    };
    let decided = if c.registered.is_some() {
        Err(Out::Api)
    } else {
        crate::Graphics::BufferObjects::decide(class_bind(&c), c.mem_flags, start, len).and_then(|heap| {
            if crate::Graphics::Shadow::meets_registered(start, len)
                || crate::Graphics::BufferObjects::meets(start, len)
            {
                Err(Out::Over)
            } else {
                Ok(heap)
            }
        })
    };
    let object = decided.ok().map(|heap| {
        crate::Graphics::BufferObjects::Object::new(start, len, c.bind, c.mem_flags, heap, false, true)
    });
    let decided = match &object {
        Some(object) if crate::Graphics::BufferObjects::created_borrowed(object) => {
            crate::Graphics::Shadow::register_object(object.clone());
            decided
        }
        Some(_) => Err(Out::Over),
        None => decided,
    };
    if let Err(why) = decided {
        crate::Graphics::BufferObjects::borrowed_out(why);
    }
}

pub(in crate::Graphics::MemoryManagement::Wcheap) static BORROWED_RELEASES: AtomicBool = AtomicBool::new(false);

pub fn borrowed_releases_seen() {
    BORROWED_RELEASES.store(true, Relaxed);
}

pub fn buffer_releasing(resource: Resource) {
    if resource.memory == 0 || resource.mem_flags & 4 != 0 {
        return;
    }
    if let Some(object) = crate::Graphics::BufferObjects::released_borrowed(resource.memory) {
        crate::Graphics::Shadow::let_go_object(&object);
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RingWatch {
    pub tls_index: Option<u32>,

    pub flags_at: usize,
    pub flags_mask: u8,

    pub live_counter: usize,
    pub snapshot_counter: usize,
}

pub fn watch_rings(watch: RingWatch) {
    let _ = watch;
}

pub fn watched_ring_locked(
    name: usize,
    ring: usize,
    member: Option<u8>,
    members: [usize; 3],
    count: u8,
    counter: u64,
) {
    let _ = (name, ring, member, members, count, counter);
}

pub(in crate::Graphics::MemoryManagement::Wcheap) fn is_taken(resource: &Resource) -> bool {
    resource.len > 0
        && crate::Graphics::Regions::touches_taken(resource.memory, resource.len)
        && crate::Graphics::Regions::in_taken(resource.memory, resource.len)
}

pub(in crate::Graphics::MemoryManagement::Wcheap) static READ_LOCKS_TAKEN: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::MemoryManagement::Wcheap) static STALE_TAKES: AtomicU64 = AtomicU64::new(0);

pub(crate) fn stale_entry(copy: bool) {
    let _ = copy;
}

#[allow(dead_code)]
pub(crate) struct Buf {
    pub(crate) len: usize,
    pub(crate) bind: u16,
    pub(crate) initial_data: bool,

    pub(crate) write_locks: u64,

    pub(crate) taken: bool,

    pub(crate) lock_uploads: u64,

    pub(crate) ring: bool,

}

pub(in crate::Graphics::MemoryManagement::Wcheap) static REGISTRY: Mutex<BTreeMap<usize, Buf>> = Mutex::new(BTreeMap::new());

pub(in crate::Graphics::MemoryManagement::Wcheap) static ANY_BUFFER: AtomicBool = AtomicBool::new(false);

pub(in crate::Graphics::MemoryManagement::Wcheap) fn registry_on() -> bool {
    false
}

pub(crate) fn registry() -> std::sync::MutexGuard<'static, BTreeMap<usize, Buf>> {
    REGISTRY.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn meeting(
    map: &BTreeMap<usize, Buf>,
    from: usize,
    to: usize,
) -> impl Iterator<Item = (usize, &Buf)> {
    let before = map
        .range(..from)
        .next_back()
        .filter(|(m, b)| *m + b.len > from);
    before
        .into_iter()
        .chain(map.range(from..to))
        .map(|(&m, b)| (m, b))
}

#[derive(Clone, Copy, Debug)]
pub struct Resource {
    pub mem_flags: u16,

    pub bind: u16,
    pub memory: usize,

    pub len: usize,
}

impl Resource {
    pub(in crate::Graphics::MemoryManagement::Wcheap) fn texture(&self) -> bool {
        self.mem_flags & 0x1F80 == 0x980
    }

    pub(in crate::Graphics::MemoryManagement::Wcheap) fn owned_here(&self) -> bool {
        self.mem_flags & 4 != 0 && self.mem_flags & 3 <= 1
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Lock {
    pub ptr: usize,
    pub size: usize,

    pub mode: u8,

    pub resource: Option<Resource>,
}

pub(in crate::Graphics::MemoryManagement::Wcheap) struct Open {
    pub(in crate::Graphics::MemoryManagement::Wcheap) end: usize,

    pub(in crate::Graphics::MemoryManagement::Wcheap) openers: u32,
}

pub(in crate::Graphics::MemoryManagement::Wcheap) static OPEN: Mutex<BTreeMap<usize, Open>> = Mutex::new(BTreeMap::new());

pub(in crate::Graphics::MemoryManagement::Wcheap) fn open() -> std::sync::MutexGuard<'static, BTreeMap<usize, Open>> {
    OPEN.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn locked(lock: Lock) {
    if lock.ptr == 0 || lock.size == 0 {
        return;
    }

    if let Some(rb) = lock
        .resource
        .and_then(|r| crate::Graphics::CopyBack::Readbacks::at(r.memory))
    {
        crate::Graphics::CopyBack::Readbacks::locked(&rb, lock.mode == 1);
        return;
    }

    if let Some(object) = lock_object(&lock) {
        if lock.mode == 1 {
            object.leave(crate::Graphics::BufferObjects::Leave::ReadLock);
        } else {
            crate::Graphics::BufferObjects::lock_opened(&object);
        }
        return;
    }

    if lock.mode == 1 {
        if let Some(resource) = lock.resource
            && is_taken(&resource)
        {
            if READ_LOCKS_TAKEN.fetch_add(1, Relaxed) == 0 {
                tracing::warn!(
                    memory = format_args!("{:#x}", resource.memory),
                    len = resource.len,
                    bind = format_args!("{:#x}", resource.bind),
                    "a read lock on a buffer the GPU owns: the title reads GPU output that \
                     title memory does not hold (said once; counted)"
                );
            }
        }
        return;
    }
    let Some(end) = lock.ptr.checked_add(lock.size) else {
        return;
    };
    if !crate::Graphics::Regions::meets_wc_heap(lock.ptr, lock.size) {
        return;
    }
    crate::Graphics::Finals::end(lock.ptr, end, Ended::LockOpened);
    if registry_on()
        && let Some(resource) = lock.resource
        && let Some(b) = registry().get_mut(&resource.memory)
    {
        b.write_locks += 1;
    }
    let mut open = open();
    let entry = open.entry(lock.ptr).or_insert(Open { end, openers: 0 });
    entry.end = entry.end.max(end);
    entry.openers += 1;
}

pub(in crate::Graphics::MemoryManagement::Wcheap) fn lock_object(lock: &Lock) -> Option<std::sync::Arc<crate::Graphics::BufferObjects::Object>> {
    let object = lock
        .resource
        .and_then(|resource| crate::Graphics::BufferObjects::at(resource.memory))
        .or_else(|| crate::Graphics::BufferObjects::holding(lock.ptr))?;
    object.in_class().then_some(object)
}

#[derive(Clone, Copy)]
#[repr(u8)]
pub(in crate::Graphics::MemoryManagement::Wcheap) enum NotFinal {
    NoLock,

    StillOpen,

    NotWrite,

    Texture,

    NotOwned,
}
