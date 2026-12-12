use super::*;

pub(crate) fn object_written(
    object: &Arc<crate::Graphics::BufferObjects::Object>,
) -> crate::Graphics::BufferObjects::Closed {
    let start = object.start as u64;
    let shadow = {
        let map = buffers();
        map.range((start, 0)..=(start, usize::MAX))
            .find(|(_, e)| e.object.as_ref().is_some_and(|o| Arc::ptr_eq(o, object)))
            .and_then(|(_, e)| e.shadow.clone())
            .filter(|s| s.uploaded.is_some())
    };
    match shadow {
        Some(shadow) => {
            owned_upload(&shadow, Upload::Written);
            crate::Graphics::BufferObjects::Closed::Sent
        }
        None => crate::Graphics::BufferObjects::Closed::BeforeUse,
    }
}

pub(crate) fn taken_written(start: u64) -> Option<bool> {
    let made = buffers()
        .range((start, 0)..=(start, usize::MAX))
        .map(|(_, e)| e)
        .find(|e| e.taken)
        .and_then(|e| e.shadow.clone().filter(|s| s.taken));
    if let Some(shadow) = made {
        owned_upload(&shadow, Upload::Written);
        return Some(true);
    }
    let shadow = {
        let mut map = buffers_mut();
        let entry = map
            .range_mut((start, 0)..=(start, usize::MAX))
            .map(|(_, e)| e)
            .find(|e| e.taken)?;
        match &entry.shadow {
            Some(shadow) if shadow.taken => shadow.clone(),
            _ => {
                entry.upload = true;
                return Some(false);
            }
        }
    };
    owned_upload(&shadow, Upload::Written);
    Some(true)
}

pub(crate) fn readback_written(start: u64) -> bool {
    let shadow = {
        let mut map = buffers_mut();
        let Some(entry) = map
            .range_mut((start, 0)..=(start, usize::MAX))
            .map(|(_, e)| e)
            .find(|e| e.taken)
        else {
            return false;
        };
        match &entry.shadow {
            Some(shadow) if shadow.readback.is_some() => shadow.clone(),
            _ => {
                entry.upload = true;
                return false;
            }
        }
    };
    owned_upload(&shadow, Upload::Readback);
    true
}

pub(crate) fn let_go_taken(start: u64) -> bool {
    let gone: Vec<Option<Arc<Shadow>>> = {
        let mut map = buffers_mut();
        let keys: Vec<(u64, usize)> = map
            .range((start, 0)..=(start, usize::MAX))
            .filter(|(_, e)| e.taken)
            .map(|(k, _)| *k)
            .collect();
        keys.into_iter()
            .filter_map(|k| map.remove(&k))
            .map(|e| {
                crate::Graphics::Descriptor::Stage::changed(start, e.end);
                e.shadow
            })
            .collect()
    };
    let any = !gone.is_empty();
    for shadow in gone.into_iter().flatten() {
        crate::Graphics::Host::retire(shadow);
    }
    any
}

#[derive(Clone, Copy)]
pub(crate) enum Upload {
    First,

    Written,

    Readback,
}

pub(crate) struct OwnedSend {
    pub(crate) copy: Arc<Shadow>,
    pub(crate) upload: ID3D12Resource,
    pub(crate) offset: u64,
    pub(crate) len: u64,

    pub(in crate::Graphics::Lighting::Shadow) arena: Option<usize>,
}

impl OwnedSend {
    pub(crate) fn own_buffer(&self) -> bool {
        self.arena.is_none()
    }
}

pub(in crate::Graphics::Lighting::Shadow) struct Sends {
    pub(in crate::Graphics::Lighting::Shadow) sends: Vec<OwnedSend>,
    pub(in crate::Graphics::Lighting::Shadow) staging: crate::Graphics::Staging::Staging,
}

pub(in crate::Graphics::Lighting::Shadow) static OWNED_SENDS: Mutex<Sends> = Mutex::new(Sends {
    sends: Vec::new(),
    staging: crate::Graphics::Staging::Staging::new(
        "upload memory of buffer objects and taken buffers",
        crate::Graphics::BufferObjects::upload_memory,
    ),
});

pub(in crate::Graphics::Lighting::Shadow) static OWNED_WAITING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) static OWNED_UPLOADS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

pub(in crate::Graphics::Lighting::Shadow) fn first_sends(
    len: u64,
    made: &mut Option<crate::Graphics::Staging::Made>,
) -> Result<
    (
        std::sync::MutexGuard<'static, Sends>,
        crate::Graphics::Staging::Piece,
    ),
    crate::Graphics::Staging::Want,
> {
    let mut sends = OWNED_SENDS.lock().unwrap_or_else(|e| e.into_inner());
    let piece = sends.staging.cut_from(len, made)?;
    OWNED_WAITING.store(true, Ordering::Release);
    Ok((sends, piece))
}

pub(in crate::Graphics::Lighting::Shadow) fn owned_upload(shadow: &Arc<Shadow>, why: Upload) {
    let mut made: Option<crate::Graphics::Staging::Made> = None;
    loop {
        let mut sends = OWNED_SENDS.lock().unwrap_or_else(|e| e.into_inner());
        match sends.staging.cut_from(shadow.len, &mut made) {
            Ok(piece) => {
                owned_upload_held(sends, piece, shadow, why);

                drop(made);
                return;
            }
            Err(want) => {
                drop(sends);
                drop(made.take());
                match want.make() {
                    Some(m) => made = Some(m),
                    None => {
                        no_upload(shadow);
                        return;
                    }
                }
            }
        }
    }
}

pub(in crate::Graphics::Lighting::Shadow) fn no_upload(shadow: &Shadow) {
    if shadow.uploaded.is_some() {
        crate::Graphics::BufferObjects::no_upload();
    } else if OWNED_UPLOADS[4].fetch_add(1, Ordering::Relaxed) == 0 {
        tracing::warn!(
            start = format_args!("{:#x}", shadow.start),
            len = shadow.len,
            "taken buffer: its bytes could not go up to its copy, no upload buffer"
        );
    }
}

pub(in crate::Graphics::Lighting::Shadow) fn owned_upload_held(
    mut sends: std::sync::MutexGuard<'static, Sends>,
    piece: crate::Graphics::Staging::Piece,
    shadow: &Arc<Shadow>,
    why: Upload,
) {
    let len = shadow.len;
    let crate::Graphics::Staging::Piece {
        buffer: upload,
        offset,
        data,
        arena,
    } = piece;
    // SAFETY: the upload memory's mapping, `len` bytes at least.
    let into = unsafe { std::slice::from_raw_parts_mut(data, len as usize) };
    match &shadow.uploaded {
        Some(object) => {
            let why = match why {
                Upload::First => crate::Graphics::BufferObjects::Sent::First,
                Upload::Written | Upload::Readback => crate::Graphics::BufferObjects::Sent::Close,
            };

            {
                if !crate::Graphics::Host::read_title(shadow.start as *const u8, into) {
                    into.fill(0);
                }
                crate::Graphics::BufferObjects::sent(object, why, into);
            }
        }
        None => {
            if let Some(rb) = &shadow.readback {
                let mut beside = vec![0u8; len as usize];
                if !crate::Graphics::Host::read_title(shadow.start as *const u8, &mut beside) {
                    beside.fill(0);
                }
                into.copy_from_slice(&beside);
                crate::Graphics::CopyBack::Readbacks::sent_up(rb, &beside);
            } else if !crate::Graphics::Host::read_title(shadow.start as *const u8, into) {
                into.fill(0);
            }
            if !matches!(why, Upload::Readback) {
                let i = why as usize * 2;
                OWNED_UPLOADS[i].fetch_add(1, Ordering::Relaxed);
                OWNED_UPLOADS[i + 1].fetch_add(len, Ordering::Relaxed);
            }
        }
    }
    sends.sends.push(OwnedSend {
        copy: shadow.clone(),
        upload,
        offset,
        len,
        arena,
    });
    OWNED_WAITING.store(true, Ordering::Release);
}

pub(crate) fn owned_sends_waiting() -> bool {
    OWNED_WAITING.load(Ordering::Acquire)
}

pub(crate) fn owned_sends(number: u64) -> Vec<OwnedSend> {
    let mut s = OWNED_SENDS.lock().unwrap_or_else(|e| e.into_inner());
    OWNED_WAITING.store(false, Ordering::Release);
    let sends = std::mem::take(&mut s.sends);
    for send in &sends {
        s.staging.taken(send.arena, number);
    }
    sends
}

pub(crate) fn unregister(resource: usize, start: u64) {
    let mut map = buffers_mut();

    if let Some(entry) = map.remove(&(start, resource)) {
        crate::Graphics::Descriptor::Stage::changed(start, entry.end);
    }
}

#[track_caller]
pub(crate) fn find(address: u64, len: u64) -> Option<Arc<Shadow>> {
    found(address, len).map(Found::shared)
}

#[track_caller]
pub(crate) fn found(address: u64, len: u64) -> Option<Found> {
    let end = address.checked_add(len.max(1))?;

    if crate::Graphics::Pieces::holds(address, len) {
        return crate::Graphics::Pieces::answer(address).map(Found::Shared);
    }


    if let Some(copy) = kept(address, end, std::rc::Rc::clone) {
        return Some(Found::Kept(copy));
    }

    let opened = OPENED.load(Ordering::Acquire);
    KEPT_ANSWERS.with_borrow_mut(|(kept, _)| {
        if kept.iter().any(|k| k.opened != opened) {
            kept.retain(|k| k.opened == opened);
        }
    });
    lookup(address, len, end).map(Found::Shared)
}

pub(in crate::Graphics::Lighting::Shadow) const NULL_PAGE: u64 = 0x1_0000;

pub(crate) static NULL_ASKS: AtomicU64 = AtomicU64::new(0);

pub(crate) fn in_null_page(address: u64) -> bool {
    address < NULL_PAGE
}

pub(crate) fn zeros() -> Option<u64> {
    static ZEROS: std::sync::OnceLock<Option<(ID3D12Resource, u64)>> = std::sync::OnceLock::new();
    ZEROS
        .get_or_init(|| {
            let (buffer, _) =
                host()?.shared_buffer(crate::Graphics::HostMemory::Pool::Copies, NULL_PAGE)?;
            crate::Graphics::Host::name(&buffer, || "zeros for views at a null address".into());
            // SAFETY: a live buffer.
            let gpu = unsafe { buffer.GetGPUVirtualAddress() };
            Some((buffer, gpu))
        })
        .as_ref()
        .map(|z| z.1)
}

pub(in crate::Graphics::Lighting::Shadow) fn holding(map: &Buffers, address: u64, end: u64) -> Option<(u64, usize)> {
    map.index().find(address, end)
}

pub(in crate::Graphics::Lighting::Shadow) fn heap_buffer(map: &Buffers, key: (u64, usize)) -> Option<(u64, u64)> {
    let end = map.get(&key)?.end;
    if !crate::Graphics::Regions::in_graphics_heap(key.0 as usize, end as usize) {
        return None;
    }
    map.range(..=(key.0, usize::MAX))
        .filter(|(k, e)| {
            e.end >= end && crate::Graphics::Regions::in_graphics_heap(k.0 as usize, e.end as usize)
        })
        .map(|(k, e)| (k.0, e.end))
        .min_by_key(|&(start, end)| (start, std::cmp::Reverse(end)))
}

pub(in crate::Graphics::Lighting::Shadow) fn holding_span(map: &Buffers, address: u64, end: u64) -> Option<((u64, usize), u64, u64)> {
    map.index().find_span(address, end)
}

pub(crate) fn view_extent(base: u64, width: u64, read_end: u64) -> u64 {
    if width == 0 || !width.is_multiple_of(16) {
        return width;
    }
    let Some(end) = base.checked_add(width) else {
        return width;
    };

    if kept(base, end, |_| ()).is_some() {
        return width;
    }
    let map = buffers();
    if holding(&map, base, end).is_some() {
        return width;
    }
    let Some((_, entry)) = map
        .range((base, 0)..=(base, usize::MAX))
        .max_by_key(|(_, e)| e.end)
    else {
        return width;
    };
    let len = entry.end - base;
    let padded = len.next_multiple_of(16) == width;
    let inside = read_end <= entry.end;
    if padded && inside { len } else { width }
}

pub(in crate::Graphics::Lighting::Shadow) fn note_small(shadow: &Shadow) {
    if !shadow.owned && !shadow.mapped && shadow.len.next_multiple_of(1 << 16) < CARD_LEAST {
        let frame = crate::Graphics::Frame::current();
        if shadow.seen.load(Ordering::Relaxed) != frame
            && shadow.seen.swap(frame, Ordering::Relaxed) != frame
        {
            SMALL[if shadow.card.is_some() { 1 } else { 2 }].fetch_add(1, Ordering::Relaxed);
        }
    }
}

pub(in crate::Graphics::Lighting::Shadow) enum Plan {
    Uploaded(Arc<crate::Graphics::BufferObjects::Object>),

    Owned,

    Fed(u64, u64),

    Mirrored,
}

pub(in crate::Graphics::Lighting::Shadow) struct Seen {
    pub(in crate::Graphics::Lighting::Shadow) end: u64,
    pub(in crate::Graphics::Lighting::Shadow) taken: bool,
    pub(in crate::Graphics::Lighting::Shadow) object: Option<Arc<crate::Graphics::BufferObjects::Object>>,
    pub(in crate::Graphics::Lighting::Shadow) in_class: bool,
}

impl Seen {
    pub(in crate::Graphics::Lighting::Shadow) fn of(entry: &Entry) -> Seen {
        Seen {
            end: entry.end,
            taken: entry.taken,
            object: entry.object.clone(),
            in_class: entry.object.as_ref().is_some_and(|o| o.in_class()),
        }
    }

    pub(in crate::Graphics::Lighting::Shadow) fn holds(&self, entry: &Entry) -> bool {
        entry.end == self.end
            && entry.taken == self.taken
            && match (&entry.object, &self.object) {
                (None, None) => true,
                (Some(now), Some(then)) => {
                    Arc::ptr_eq(now, then) && now.in_class() == self.in_class
                }
                _ => false,
            }
    }
}
