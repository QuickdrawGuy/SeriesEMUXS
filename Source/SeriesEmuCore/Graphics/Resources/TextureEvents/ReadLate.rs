use super::*;

pub(in crate::Graphics::Resources::TextureEvents) struct Entry {
    pub(in crate::Graphics::Resources::TextureEvents) key: [u32; 14],
    pub(in crate::Graphics::Resources::TextureEvents) first: u32,
    #[allow(dead_code)]
    pub(in crate::Graphics::Resources::TextureEvents) serial: u64,
    #[allow(dead_code)]
    pub(in crate::Graphics::Resources::TextureEvents) kind: usize,
    pub(in crate::Graphics::Resources::TextureEvents) shape: Arc<Shape>,
    pub(in crate::Graphics::Resources::TextureEvents) hosted: Arc<Hosted>,
    pub(in crate::Graphics::Resources::TextureEvents) mip_id:
        Option<crate::Graphics::Mips::MipIdentity>,
    #[allow(dead_code)]
    pub(in crate::Graphics::Resources::TextureEvents) hash: Option<blake3::Hash>,
    #[allow(dead_code)]
    pub(in crate::Graphics::Resources::TextureEvents) frame: u64,
}

#[derive(Default)]
pub(in crate::Graphics::Resources::TextureEvents) struct Registry {
    pub(in crate::Graphics::Resources::TextureEvents) entries: BTreeMap<u64, Entry>,
    pub(in crate::Graphics::Resources::TextureEvents) by_handle: BTreeMap<u64, Shown>,
    pub(in crate::Graphics::Resources::TextureEvents) written: BTreeMap<u64, u64>,
    pub(in crate::Graphics::Resources::TextureEvents) by_address:
        BTreeMap<u64, Vec<(u64, Arc<Hosted>)>>,
    pub(in crate::Graphics::Resources::TextureEvents) mip_creations: BTreeMap<u64, BTreeSet<u64>>,
    pub(in crate::Graphics::Resources::TextureEvents) creation_slots: BTreeMap<u64, u64>,
    pub(in crate::Graphics::Resources::TextureEvents) lingering:
        BTreeMap<u64, (Shown, Arc<Hosted>)>,
    pub(in crate::Graphics::Resources::TextureEvents) waiting: BTreeMap<u64, Vec<Entry>>,
    #[allow(dead_code)]
    pub(in crate::Graphics::Resources::TextureEvents) cursor: u64,
}

impl Registry {
    pub(in crate::Graphics::Resources::TextureEvents) fn show(
        &mut self,
        handle: u64,
        view: &View,
        found: &Found,
    ) {
        self.forget_slot(handle);
        let (Ok((hosted, _)), View::Placed(_, resource, desc)) = (&found.texture, view) else {
            return;
        };
        let at = address(desc);
        let mut words = [0; 10];
        words.copy_from_slice(&desc[..10]);
        let mip_id = self.entries.get(&at).and_then(|e| e.mip_id);
        self.by_handle.insert(
            handle,
            Shown {
                address: at,
                key: crate::Graphics::Resource::placed_desc_key(resource),
                view: words,
                mip_id,
            },
        );
        self.by_address
            .entry(at)
            .or_default()
            .push((handle, Arc::clone(hosted)));
    }

    #[inline]
    pub(in crate::Graphics::Resources::TextureEvents) fn forget_slot(&mut self, handle: u64) {
        self.forget_creation_slot(handle);
        self.forget_shown(handle);
    }

    pub(in crate::Graphics::Resources::TextureEvents) fn forget_shown(&mut self, handle: u64) {
        if !self.lingering.is_empty() {
            self.lingering.remove(&handle);
        }
        let Some(Shown { address: at, .. }) = self.by_handle.remove(&handle) else {
            return;
        };
        if let Some(slots) = self.by_address.get_mut(&at) {
            slots.retain(|(h, _)| *h != handle);
            if slots.is_empty() {
                self.by_address.remove(&at);
            }
        }
    }

    #[inline]
    pub(in crate::Graphics::Resources::TextureEvents) fn forget_creation_slot(&mut self, slot: u64) {
        if !self.creation_slots.is_empty()
            && let Some(handle) = self.creation_slots.remove(&slot)
            && let Some(slots) = self.mip_creations.get_mut(&handle)
        {
            slots.remove(&slot);
        }
    }

    #[inline]
    pub(in crate::Graphics::Resources::TextureEvents) fn wait_for_mip(
        &mut self,
        handle: u64,
        slot: u64,
    ) {
        if let Some(slots) = self.mip_creations.get_mut(&handle) {
            slots.insert(slot);
            self.creation_slots.insert(slot, handle);
        }
    }

    pub(in crate::Graphics::Resources::TextureEvents) fn take_creation_slots(
        &mut self,
        handle: u64,
    ) -> BTreeSet<u64> {
        let slots = self.mip_creations.remove(&handle).unwrap_or_default();
        for slot in &slots {
            self.creation_slots.remove(slot);
        }
        slots
    }

    #[inline]
    pub(in crate::Graphics::Resources::TextureEvents) fn unplace(&mut self, address: u64) {
        self.remove_entry(address);
        crate::Graphics::Descriptor::Stage::left(address, address + 1);
    }

    #[inline]
    pub(in crate::Graphics::Resources::TextureEvents) fn remove_entry(&mut self, address: u64) {
        if let Some(e) = self.entries.remove(&address) {
            e.hosted.leave();
        }
        self.remove_waiting(address);
    }

    #[inline]
    pub(in crate::Graphics::Resources::TextureEvents) fn remove_waiting(&mut self, address: u64) {
        if !self.waiting.is_empty()
            && let Some(waiting) = self.waiting.remove(&address)
        {
            for e in waiting {
                e.hosted.leave();
            }
        }
    }

    pub(in crate::Graphics::Resources::TextureEvents) fn meeting(
        &self,
        start: u64,
        end: u64,
    ) -> Vec<u64> {
        let before = self
            .entries
            .range(..start)
            .next_back()
            .filter(|(a, e)| e.shape.meets(**a, start, end))
            .map(|(a, _)| *a);
        before
            .into_iter()
            .chain(self.entries.range(start..end).map(|(a, _)| *a))
            .collect()
    }
}

pub(in crate::Graphics::Resources::TextureEvents) static REGISTRY: Mutex<Option<Registry>> =
    Mutex::new(None);

#[inline]
pub(in crate::Graphics::Resources::TextureEvents) fn with_registry<R>(
    f: impl FnOnce(&mut Registry) -> R,
) -> R {
    let mut g = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(Registry::default))
}

pub(in crate::Graphics::Resources::TextureEvents) struct Pending {
    pub(in crate::Graphics::Resources::TextureEvents) late: Arc<Late>,
    #[allow(dead_code)]
    pub(in crate::Graphics::Resources::TextureEvents) frame: u64,
}

pub(in crate::Graphics::Resources::TextureEvents) struct Late {
    pub(in crate::Graphics::Resources::TextureEvents) hosted: Arc<Hosted>,
    pub(in crate::Graphics::Resources::TextureEvents) shape: Arc<Shape>,
    pub(in crate::Graphics::Resources::TextureEvents) address: u64,
    pub(in crate::Graphics::Resources::TextureEvents) state: Mutex<Bytes>,
    pub(in crate::Graphics::Resources::TextureEvents) settled: std::sync::Condvar,
}

// SAFETY: D3D12 resources are free-threaded.
unsafe impl Send for Late {}
// SAFETY: as above.
unsafe impl Sync for Late {}

pub(in crate::Graphics::Resources::TextureEvents) enum Bytes {
    Waiting,
    Reading,
    Read(Option<(ID3D12Resource, u64)>, u64),
    Dropped,
}

impl Late {
    #[inline]
    pub(in crate::Graphics::Resources::TextureEvents) fn new(
        hosted: Arc<Hosted>,
        shape: Arc<Shape>,
        address: u64,
    ) -> Arc<Late> {
        Arc::new(Late {
            hosted,
            shape,
            address,
            state: Mutex::new(Bytes::Waiting),
            settled: std::sync::Condvar::new(),
        })
    }

    #[inline(always)]
    pub(in crate::Graphics::Resources::TextureEvents) fn state(
        &self,
    ) -> std::sync::MutexGuard<'_, Bytes> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub(in crate::Graphics::Resources::TextureEvents) fn read_late(late: &Late, by_drain: bool) {
    {
        let mut state = late.state();
        while by_drain && matches!(*state, Bytes::Reading) {
            state = late.settled.wait(state).unwrap_or_else(|e| e.into_inner());
        }
        if !matches!(*state, Bytes::Waiting) {
            return;
        }
        *state = Bytes::Reading;
    }
    let _zone = crate::Profiling::zone!("texture events: detile");

    let settle = |to: Bytes| {
        let mut state = late.state();
        let kept = matches!(*state, Bytes::Reading);
        if kept {
            *state = to;
        }
        drop(state);
        late.settled.notify_all();
        kept
    };

    if late
        .hosted
        .texture(if by_drain {
            Maker::Drain
        } else {
            Maker::Thread
        })
        .is_none()
    {
        if settle(Bytes::Read(None, 0)) {
            add(REFUSED, 1);
            let gone = with_registry(|r| {
                let its = r
                    .entries
                    .get(&late.address)
                    .is_some_and(|e| Arc::ptr_eq(&e.hosted, &late.hosted));
                if its {
                    r.unplace(late.address);
                }
                its
            });
            if gone {
                told(late.address);
            }
        }
        return;
    }
    let footprints = late.shape.footprints(&late.hosted.desc);
    let bound = upload_bound();
    let memory = footprints.and_then(|f| {
        upload_then(
            f.total,
            |q| by_drain || q.bytes == 0 || q.bytes + f.total <= bound,
            |q, cut| {
                if !by_drain {
                    q.bytes += f.total;
                }
                cut
            },
        )
    });
    let (Some(f), Some((buffer, offset, at))) = (footprints, memory) else {
        settle(if by_drain {
            Bytes::Read(None, 0)
        } else {
            Bytes::Waiting
        });
        return;
    };
    let mut hash = None;
    let reader = if by_drain {
        Reader::Drain
    } else {
        Reader::Thread
    };
    let (detiled, missing) = with_runs(
        late.address,
        late.shape.size,
        &late.shape.runs,
        reader,
        |tiled| {
            if check_on() {
                hash = Some(hash_runs(tiled, &late.shape.runs));
            }
            crate::Graphics::Texture::detile_into(&late.shape.layout, tiled, at, &f.parts)
        },
    );
    let counted = if by_drain { 0 } else { f.total };
    if !settle(Bytes::Read(detiled.then_some((buffer, offset)), counted)) {
        add(READ_RELEASED, 1);
        return;
    }
    if !detiled {
        add(NOT_DETILED, 1);
        return;
    }
    add(
        if by_drain {
            BYTES_AT_DRAIN
        } else {
            BYTES_AT_EVENT
        },
        f.total,
    );
    if by_drain {
        add(DEFERRED, 1);
    }
    let before = late
        .hosted
        .read_for_copy(late.address, &late.shape, missing);
    if filled_on() {
        filled_read(late, before);
    }

    if hash.is_some() {
        with_registry(|r| {
            if let Some(e) = r.entries.get_mut(&late.address)
                && Arc::ptr_eq(&e.hosted, &late.hosted)
            {
                e.hash = hash;
            }
        });
    }
}

pub(in crate::Graphics::Resources::TextureEvents) fn send_late(late: &Arc<Late>) {
    struct LatePool {
        queue: Mutex<std::collections::VecDeque<Arc<Late>>>,
        ready: std::sync::Condvar,
    }
    static POOL: OnceLock<Option<Arc<LatePool>>> = OnceLock::new();
    let pool = POOL.get_or_init(|| {
        let workers = std::thread::available_parallelism()
            .map_or(2, |n| n.get() / 2)
            .clamp(2, 6);
        let pool = Arc::new(LatePool {
            queue: Mutex::new(std::collections::VecDeque::new()),
            ready: std::sync::Condvar::new(),
        });
        let mut started = 0usize;
        for i in 0..workers {
            let pool = Arc::clone(&pool);
            let name = format!("SeriesEmu-textures-{i}");
            let work = move || {
                crate::Profiling::thread_name(&format!("SeriesEmu-textures-{i}"));
                crate::Graphics::Host::frame_thread();
                loop {
                    let late = {
                        let mut q = pool.queue.lock().unwrap_or_else(|e| e.into_inner());
                        loop {
                            if let Some(late) = q.pop_front() {
                                break late;
                            }
                            q = pool.ready.wait(q).unwrap_or_else(|e| e.into_inner());
                        }
                    };
                    read_late(&late, false);
                }
            };
            if std::thread::Builder::new().name(name).spawn(work).is_ok() {
                started += 1;
            }
        }
        if started == 0 {
            tracing::warn!(
                "texture events: no texture threads, the drains read the textures' bytes"
            );
            None
        } else {
            tracing::debug!(
                workers = started,
                "texture events: background detile workers started"
            );
            Some(pool)
        }
    });
    if let Some(pool) = pool {
        pool.queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(Arc::clone(late));
        pool.ready.notify_one();
    }
}

pub(in crate::Graphics::Resources::TextureEvents) struct Arena {
    pub(in crate::Graphics::Resources::TextureEvents) buffer: ID3D12Resource,
    pub(in crate::Graphics::Resources::TextureEvents) data: *mut u8,
    pub(in crate::Graphics::Resources::TextureEvents) used: u64,
}

#[derive(Default)]
pub(in crate::Graphics::Resources::TextureEvents) struct Queue {
    pub(in crate::Graphics::Resources::TextureEvents) uploads: Vec<Pending>,
    pub(in crate::Graphics::Resources::TextureEvents) mirrors: Vec<u64>,
    pub(in crate::Graphics::Resources::TextureEvents) remakes: Vec<u64>,
    pub(in crate::Graphics::Resources::TextureEvents) unbind: Vec<(u64, Arc<Hosted>)>,
    pub(in crate::Graphics::Resources::TextureEvents) bytes: u64,
    pub(in crate::Graphics::Resources::TextureEvents) arena: Option<Arena>,
    pub(in crate::Graphics::Resources::TextureEvents) objects: Vec<ObjectUpload>,
}

// SAFETY: D3D12 objects are free-threaded; arena mapping is serialized under `QUEUE`.
unsafe impl Send for Queue {}

pub(in crate::Graphics::Resources::TextureEvents) enum Want {
    Own(u64),
    Arena,
}

pub(in crate::Graphics::Resources::TextureEvents) enum Made {
    Own(ID3D12Resource, *mut u8),
    Arena(Arena),
}

pub(in crate::Graphics::Resources::TextureEvents) type Cut = (ID3D12Resource, u64, *mut u8);

pub(in crate::Graphics::Resources::TextureEvents) fn make_upload(want: Want) -> Option<Made> {
    let host = crate::Graphics::Host::host()?;
    Some(match want {
        Want::Own(len) => {
            let (buffer, data) =
                host.upload_buffer(crate::Graphics::HostMemory::Pool::Upload, len)?;
            Made::Own(buffer, data)
        }
        Want::Arena => {
            let (buffer, data) =
                host.upload_buffer(crate::Graphics::HostMemory::Pool::Upload, ARENA)?;
            crate::Graphics::Host::name(&buffer, || "texture events' upload memory".into());
            Made::Arena(Arena {
                buffer,
                data,
                used: 0,
            })
        }
    })
}

impl Queue {
    #[inline]
    pub(in crate::Graphics::Resources::TextureEvents) fn cut(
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
        let len = len.next_multiple_of(PLACEMENT);
        let spare = if self.arena.as_ref().is_none_or(|a| a.used + len > ARENA) {
            match made {
                Some(Made::Arena(a)) => self.arena.replace(a).map(Made::Arena),
                _ => return Err(Want::Arena),
            }
        } else {
            made
        };
        let a = self.arena.as_mut().ok_or(Want::Arena)?;
        let at = a.used;
        a.used += len;
        // SAFETY: `at` is within the `ARENA`-byte mapping.
        Ok((
            (a.buffer.clone(), at, unsafe { a.data.add(at as usize) }),
            spare,
        ))
    }
}

pub(in crate::Graphics::Resources::TextureEvents) fn upload_then<R>(
    len: u64,
    may: impl Fn(&Queue) -> bool,
    then: impl FnOnce(&mut Queue, Cut) -> R,
) -> Option<R> {
    let want = {
        let mut g = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        let q = g.get_or_insert_with(Queue::default);
        if !may(q) {
            return None;
        }
        match q.cut(len, None) {
            Ok((cut, _)) => return Some(then(q, cut)),
            Err(want) => want,
        }
    };
    let made = make_upload(want)?;
    let mut g = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let q = g.get_or_insert_with(Queue::default);
    if !may(q) {
        drop(g);
        drop(made);
        return None;
    }
    let (cut, spare) = q.cut(len, Some(made)).ok()?;
    let r = then(q, cut);
    drop(g);
    drop(spare);
    Some(r)
}

pub(in crate::Graphics::Resources::TextureEvents) static QUEUE: Mutex<Option<Queue>> =
    Mutex::new(None);

#[inline]
pub(in crate::Graphics::Resources::TextureEvents) fn with_queue<R>(
    f: impl FnOnce(&mut Queue) -> R,
) -> R {
    let mut g = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(Queue::default))
}

pub(in crate::Graphics::Resources::TextureEvents) static EVENT: Mutex<()> = Mutex::new(());

#[derive(Clone, Copy)]
pub(in crate::Graphics::Resources::TextureEvents) enum Reader {
    Thread,
    Drain,
    Object,
}
