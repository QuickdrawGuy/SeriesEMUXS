use super::*;

use std::cell::RefCell;

thread_local! {
    static WRITE_PARTS: RefCell<Vec<(usize, usize)>> = const { RefCell::new(Vec::new()) };
    static WRITE_REST: RefCell<Vec<(usize, usize)>> = const { RefCell::new(Vec::new()) };
    static COPY_BACK_TITLE: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static COPY_BACK_RUNS: RefCell<Vec<(usize, usize)>> = const { RefCell::new(Vec::new()) };
}

impl Shadow
{
    #[inline(always)]
    pub(crate) fn gpu(&self, address: u64) -> u64
    {
        self.gpu + (address - self.start)
    }

    #[inline(always)]
    pub(crate) fn span(&self) -> (u64, u64)
    {
        (self.start, self.len)
    }

    #[inline(always)]
    pub(crate) fn offset_in(&self, address: u64) -> Option<u64>
    {
        address.checked_sub(self.start).filter(|&at| at < self.len)
    }

    #[inline(always)]
    pub(crate) fn left(&self, address: u64) -> u64
    {
        (self.start + self.len).saturating_sub(address)
    }

    #[inline(always)]
    pub(crate) fn room(&self, address: u64) -> u64
    {
        let width = if self.owned
        {
            self.len.next_multiple_of(1 << 16)
        }
        else
        {
            self.len
        };
        (self.start + width).saturating_sub(address)
    }

    #[inline(always)]
    pub(crate) fn unwatched(&self) -> bool
    {
        self.watched.load(Ordering::Relaxed) == NOT_WATCHED
    }

    #[inline(always)]
    pub(crate) fn id(&self) -> u64
    {
        self.id
    }

    #[inline(always)]
    pub(crate) fn used_again(&self)
    {
        if self.window
        {
            crate::Graphics::Host::note_used(&self.used);
        }
    }

    #[inline]
    pub(crate) fn used_by(
        self: &Arc<Self>,
        list: &HostList,
        address: u64,
        len: u64,
        ask: crate::Graphics::AskWhy::Ask,
    )
    {
        self.used_again();
        if let Some(object) = &self.uploaded
            && object.lock_open()
        {
            let _ = list.note_open_use(object);
        }
        let _ = (address, len, ask);
    }

    #[inline(always)]
    pub(crate) fn offset(&self, address: u64) -> u64
    {
        address - self.start
    }

    #[inline]
    pub(crate) fn refresh(
        self: &Arc<Self>,
        list: &HostList,
        address: u64,
        len: u64,
        ask: crate::Graphics::AskWhy::Ask,
    )
    {
        let _zone = crate::Profiling::zone_fine!("mirror: refresh asked");
        if self.owned
        {
            self.owned_use(list, address, len, ask);
            return;
        }
        let len = len.min(self.start + self.len - address);
        list.defer_refresh(self, address as usize, len as usize, ask);
    }

    #[inline(always)]
    pub(crate) fn only_held(&self) -> bool
    {
        self.owned
    }

    #[inline]
    pub(crate) fn owned_use(
        self: &Arc<Self>,
        list: &HostList,
        address: u64,
        asked: u64,
        ask: crate::Graphics::AskWhy::Ask,
    ) -> bool
    {
        let first = list.hold_copy(self);
        if let Some(object) = &self.uploaded
            && object.lock_open()
        {
            let _ = list.note_open_use(object);
        }
        let _ = (address, asked, ask);
        first
    }

    #[inline]
    pub(crate) fn refresh_exact(
        self: &Arc<Self>,
        list: &HostList,
        address: u64,
        len: u64,
        ask: crate::Graphics::AskWhy::Ask,
    )
    {
        let _zone = crate::Profiling::zone_fine!("mirror: exact refresh asked");
        if self.owned
        {
            self.owned_use(list, address, len, ask);
            return;
        }
        let len = len.min(self.start + self.len - address);
        list.defer_exact(self, address as usize, len as usize, ask);
    }

    #[inline(always)]
    pub(crate) fn host_shape(
        &self,
    ) -> (
        u64,
        windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_FLAGS,
    )
    {
        *self.host_shape.get_or_init(|| {
            let d = unsafe { self.buffer.GetDesc() };
            (d.Width, d.Flags)
        })
    }

    pub(in crate::Graphics::Lighting::Shadow) fn new(
        buffer: ID3D12Resource,
        data: *mut u8,
        gpu: u64,
        start: u64,
        len: u64,
    ) -> Shadow
    {
        let pages = (start + len).div_ceil(PAGE as u64) - start / PAGE as u64;
        LIVE[0].fetch_add(1, Ordering::Relaxed);
        LIVE[1].fetch_add(len, Ordering::Relaxed);
        Shadow {
            buffer,
            host_shape: std::sync::OnceLock::new(),
            data,
            gpu,
            start,
            len,
            copied: Mutex::new(vec![0; pages as usize]),
            watched: AtomicU8::new(0),
            pending: Mutex::default(),
            flights: Mutex::default(),
            before: Mutex::default(),
            used: AtomicU64::new(crate::Graphics::Host::moment()),
            asked: [AtomicU64::new(u64::MAX), AtomicU64::new(0)],
            unsized_asks: AtomicU64::new(0),
            id: {
                static NEXT: AtomicU64 = AtomicU64::new(1);
                NEXT.fetch_add(1, Ordering::Relaxed)
            },
            card: None,
            seen: AtomicU64::new(u64::MAX),
            window: false,
            mapped: false,
            owned: false,
            skip_taken: false,
            taken: false,
            pieces: false,
            fed: false,
            lines: None,
            slab: None,
            uploaded: None,
            readback: None,
            uma: None,
            held: Default::default(),
        }
    }

    pub(crate) fn pieces(buffer: ID3D12Resource, start: u64, len: u64) -> Shadow
    {
        let gpu = unsafe { buffer.GetGPUVirtualAddress() };
        let mut shadow = Shadow::new(buffer, std::ptr::null_mut(), gpu, start, 0);
        LIVE[0].fetch_sub(1, Ordering::Relaxed);
        shadow.len = len;
        *shadow.watched.get_mut() = NOT_WATCHED;
        shadow.owned = true;
        shadow.pieces = true;
        shadow
    }

    #[inline(always)]
    pub(crate) fn pieces_buffer(&self) -> bool
    {
        self.pieces
    }

    pub(in crate::Graphics::Lighting::Shadow) fn owned_copy(
        start: u64,
        len: u64,
        window: bool,
    ) -> Option<Shadow>
    {
        let size = len.next_multiple_of(1 << 16);
        let pooled = if window
        {
            None
        }
        else
        {
            crate::Graphics::PoolHeap::buffer(start as usize, size)
        }
        .and_then(|(heap, offset)| {
            let buffer = host()?
                .owned_title_buffer(size, Some((&heap, offset)))
                .filter(|buffer| crate::Graphics::PoolHeap::hold(buffer, &heap));
            if buffer.is_none()
            {
                crate::Graphics::PoolHeap::refused();
            }
            buffer
        });

        let mut slab = None;
        let buffer = match pooled
        {
            Some(buffer) => buffer,
            None =>
            {
                let placed = if window
                {
                    None
                }
                else
                {
                    crate::Graphics::OwnedSlab::place(size).and_then(|(heap, offset, p)| {
                        let buffer = host()?
                            .owned_title_buffer(size, Some((&heap, offset)))
                            .filter(|buffer| crate::Graphics::PoolHeap::hold(buffer, &heap));
                        buffer.map(|b| (b, p))
                    })
                };
                match placed
                {
                    Some((buffer, p)) =>
                    {
                        slab = Some(p);
                        buffer
                    }
                    None => host()?.owned_title_buffer(size, None)?,
                }
            }
        };

        crate::Graphics::Host::name(&buffer, || {
            format!("title memory {start:#x}+{len:#x}, the GPU's")
        });
        let gpu = unsafe { buffer.GetGPUVirtualAddress() };
        let mut shadow = Shadow::new(buffer, std::ptr::null_mut(), gpu, start, len);
        shadow.slab = slab;
        *shadow.watched.get_mut() = NOT_WATCHED;
        shadow.window = window;
        shadow.owned = true;
        shadow.taken = !window && crate::Graphics::Regions::in_taken(start as usize, len as usize);

        OWNED_LIVE[0].fetch_add(1, Ordering::Relaxed);
        OWNED_LIVE[1].fetch_add(size, Ordering::Relaxed);
        if window
        {
            OWNED_LIVE[2].fetch_add(1, Ordering::Relaxed);
        }
        if shadow.taken
        {
            TAKEN_LIVE[0].fetch_add(1, Ordering::Relaxed);
            TAKEN_LIVE[1].fetch_add(size, Ordering::Relaxed);
            shadow.readback =
                crate::Graphics::CopyBack::Readbacks::of(start as usize, len as usize);
        }
        Some(shadow)
    }

    #[inline(always)]
    pub(crate) fn owned(&self) -> bool
    {
        self.owned && self.uploaded.is_none() && !self.fed
    }

    pub(in crate::Graphics::Lighting::Shadow) fn fed_copy(start: u64, len: u64) -> Option<Shadow>
    {
        let size = len.next_multiple_of(1 << 16);
        let (buffer, heap) =
            host()?.uav_buffer_in_heap(crate::Graphics::HostMemory::Pool::FedHeap, size)?;
        crate::Graphics::Host::name(&buffer, || {
            format!("app graphics heap {start:#x}+{len:#x}, fed in the card's memory")
        });
        let gpu = unsafe { buffer.GetGPUVirtualAddress() };
        let mut shadow = Shadow::new(buffer, std::ptr::null_mut(), gpu, start, len);
        *shadow.watched.get_mut() = NOT_WATCHED;
        shadow.owned = true;
        shadow.fed = true;
        shadow.lines = Some(Lines {
            heap,
            bytes: size,
            made: Mutex::new(Vec::new()),
        });
        Some(shadow)
    }

    #[inline(always)]
    pub(crate) fn has_grids(&self) -> bool
    {
        self.lines.is_some()
    }

    pub(crate) fn on_element(
        &self,
        address: u64,
        element: u64,
    ) -> Option<(ID3D12Resource, u64, u64)>
    {
        let lines = self.lines.as_ref()?;
        if element == 0
        {
            return None;
        }
        let offset = address.checked_sub(self.start)?;
        const LINE: u64 = 1 << 16;

        let k = (1..element)
            .find(|&k| k * LINE <= offset && (offset - k * LINE).is_multiple_of(element))?;
        let from = k * LINE;
        if from >= lines.bytes
        {
            return None;
        }
        let bytes = lines.bytes - from;
        let mut made = lines.made.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(buffer) = made.iter().find(|m| m.0 == k)
        {
            return Some((buffer.1.clone(), offset - from, bytes));
        }
        let buffer = host()?.uav_buffer_from(&lines.heap, from, bytes)?;
        crate::Graphics::Host::name(&buffer, || {
            format!(
                "app graphics heap fed in the card's memory from {from:#x}, for typed views on an element"
            )
        });
        made.push((k, buffer.clone()));
        Some((buffer, offset - from, bytes))
    }

    #[inline(always)]
    pub(crate) fn fed(&self) -> bool
    {
        self.fed
    }

    #[inline(always)]
    pub(crate) fn writes_stay(&self) -> bool
    {
        self.fed
    }

    #[inline(always)]
    pub(crate) fn readback(&self) -> Option<&Arc<crate::Graphics::CopyBack::Readbacks::Readback>>
    {
        self.readback.as_ref()
    }

    #[inline(always)]
    pub(crate) fn uploaded(&self) -> bool
    {
        self.uploaded.is_some()
    }

    pub(in crate::Graphics::Lighting::Shadow) fn uploaded_copy(
        object: Arc<crate::Graphics::BufferObjects::Object>,
    ) -> Option<Shadow>
    {
        let (start, len) = (object.start as u64, object.len as u64);
        let size = len.next_multiple_of(1 << 16);
        let buffer = host()?.uav_buffer(crate::Graphics::HostMemory::Pool::Copies, size)?;
        crate::Graphics::Host::name(&buffer, || {
            format!("buffer object {start:#x}+{len:#x}, uploaded")
        });
        let gpu = unsafe { buffer.GetGPUVirtualAddress() };
        let mut shadow = Shadow::new(buffer, std::ptr::null_mut(), gpu, start, len);
        *shadow.watched.get_mut() = NOT_WATCHED;
        shadow.owned = true;
        shadow.uploaded = Some(object);
        UPLOADED_LIVE[0].fetch_add(1, Ordering::Relaxed);
        UPLOADED_LIVE[1].fetch_add(size, Ordering::Relaxed);
        Some(shadow)
    }

    #[inline(always)]
    pub(in crate::Graphics::Lighting::Shadow) fn inside(
        &self,
        address: usize,
        len: usize,
    ) -> (usize, usize)
    {
        let (start, end) = (self.start as usize, (self.start + self.len) as usize);
        let from = address.clamp(start, end);
        (from - start, (address + len).clamp(from, end) - start)
    }

    #[track_caller]
    #[inline]
    pub(crate) fn gpu_writes(self: &Arc<Self>, list: &HostList, address: u64, len: u64)
    {
        let _zone = crate::Profiling::zone_fine!("mirror: shader writes declared");
        if self.fed
        {
            list.hold_copy(self);
            return;
        }
        let len = len.min(self.left(address));
        if let Some(object) = &self.uploaded
        {
            object.leave(crate::Graphics::BufferObjects::Leave::ShaderWrites);
            list.hold_copy(self);
            return;
        }
        if self.owned
        {
            if self.pieces
            {
                crate::Graphics::Pieces::gpu_written(address, len);
            }
            list.hold_copy(self);
            if self.readback.is_some()
            {
                list.note_readback(self, address as usize, len as usize);
            }
            return;
        }
        list.defer_gpu_write(self, address as usize, len as usize);
    }

    pub(crate) fn closing(&self, address: usize, len: usize)
    {
        if self.owned
        {
            return;
        }
        let range = (address, address + len);
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        self.flights
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .declare(range, PREPARED.load(Ordering::Relaxed));
        if pending.contains(&range)
        {
            return;
        }
        pending.push(range);
        pending.closed.insert(range);
    }

    pub(crate) fn writing(&self, address: usize, len: usize)
    {
        if self.owned
        {
            return;
        }
        if self.mapped
        {
            MAPPED[3].fetch_add(1, Ordering::Relaxed);
        }
        let range = (address, address + len);
        let mut pending = locked(&self.pending, 2);

        {
            let mut flights = locked(&self.flights, 3);
            flights.declare(range, PREPARED.load(Ordering::Relaxed));
        }

        if pending.contains(&range)
        {
            if !pending.closed(&range) || self.card.is_some()
            {
                return;
            }
            pending.closed.remove(&range);
        }

        if self.card.is_some()
        {
            pending.push(range);
            return;
        }

        WRITE_PARTS.with_borrow_mut(|parts| {
            WRITE_REST.with_borrow_mut(|rest| {
                parts.clear();
                parts.push(self.inside(address, len));

                for &(a, e) in pending.iter()
                {
                    if e <= address
                        || a >= address + len
                        || (a, e) == range
                        || pending.closed(&(a, e))
                    {
                        continue;
                    }
                    let (a, e) = self.inside(a, e - a);
                    rest.clear();
                    for &(from, to) in parts.iter()
                    {
                        if e <= from || a >= to
                        {
                            rest.push((from, to));
                            continue;
                        }
                        if from < a
                        {
                            rest.push((from, a));
                        }
                        if e < to
                        {
                            rest.push((e, to));
                        }
                    }
                    std::mem::swap(parts, rest);
                }

                pending.push(range);
                drop(pending);

                let taken: usize = parts
                    .iter()
                    .map(|&(from, to)| to.saturating_sub(from))
                    .sum();
                BACK_CLASS[usize::from(!self.window)].fetch_add(taken as u64, Ordering::Relaxed);
                if self.mapped
                {
                    mapped_read(0, taken);
                }

                let total = self.len as usize;
                let mut before = locked(&self.before, 4);
                let snapshot = before.get_or_insert_with(|| pooled(total));
                let at = snapshot.as_mut_ptr() as usize;

                let mut snaps = SNAPS.lock().unwrap_or_else(|e| e.into_inner());
                let data = self.data as usize;
                snaps.extend(
                    parts
                        .iter()
                        .copied()
                        .filter(|&(from, to)| from < to)
                        .map(|(from, to)| (data + from, at + from, to - from)),
                );
            });
        });
    }

    pub(crate) fn copy_back_with(
        &self,
        address: usize,
        len: usize,
        found: Vec<(usize, usize)>,
    ) -> usize
    {
        let _zone = crate::Profiling::zone!("what shaders wrote: copy back");
        if self.owned
        {
            return 0;
        }
        let snapshot = self.before.lock().unwrap_or_else(|e| e.into_inner());
        let mut written = 0;
        let (from, to) = self.inside(address, len);
        let start = self.start as usize;
        self.compared(from, to);

        if let Some(before) = &*snapshot
            && from < to
        {
            let before =
                unsafe { std::slice::from_raw_parts(before.as_ptr().add(from), to - from) };
            self.opening(found.iter().copied());

            COPY_BACK_TITLE.with_borrow_mut(|title| {
                COPY_BACK_RUNS.with_borrow_mut(|runs| {
                    for (at, n) in found
                    {
                        let host =
                            unsafe { std::slice::from_raw_parts_mut(self.data.add(at), n) };
                        let old = &before[at - from..at - from + n];
                        let read = |first: usize, title: &mut [u8]| {
                            crate::Graphics::Host::read_into(
                                (start + at + first) as *const u8,
                                title,
                            )
                        };
                        let Some(first) = back_piece(host, old, title, runs, read) else
                        {
                            continue;
                        };
                        written += store_runs(start + at + first, title, runs);
                    }
                });
            });
        }
        written
    }

    #[inline]
    pub(in crate::Graphics::Lighting::Shadow) fn compared(&self, from: usize, to: usize)
    {
        let delta = (to - from) as u64;
        let (bytes, ranges) = if self.window { (2, 5) } else { (3, 6) };
        BACK_CLASS[bytes].fetch_add(delta, Ordering::Relaxed);
        BACK_CLASS[ranges].fetch_add(1, Ordering::Relaxed);
        if !self.window && self.len >= (1 << 20)
        {
            BACK_CLASS[4].fetch_add(delta, Ordering::Relaxed);
        }
    }
}
