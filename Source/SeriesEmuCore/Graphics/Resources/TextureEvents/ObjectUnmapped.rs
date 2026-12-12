use super::*;

pub(crate) fn handle_sent(handle: u64, hosted: &Arc<Hosted>) {
    let made = with_registry(|r| {
        let Some(waiting) = r.waiting.get_mut(&handle) else {
            return false;
        };
        let Some(at) = waiting.iter().position(|e| Arc::ptr_eq(&e.hosted, hosted)) else {
            return false;
        };
        let mut ahead: Vec<Entry> = waiting.drain(..=at).collect();
        if waiting.is_empty() {
            r.waiting.remove(&handle);
        }
        let Some(entry) = ahead.pop() else {
            return false;
        };
        add(HANDLE_PASSED, ahead.len() as u64);
        for e in ahead {
            e.hosted.leave();
        }

        if let Some(old) = r.entries.insert(handle, entry) {
            old.hosted.leave();
        }
        add(HANDLE_SENT, 1);
        true
    });
    if made {
        told(handle);
    }
}

pub(in crate::Graphics::Resources::TextureEvents) static CREATION_MIRRORS: Mutex<BTreeSet<u64>> = Mutex::new(BTreeSet::new());

pub(in crate::Graphics::Resources::TextureEvents) static CREATION_MIRRORS_COUNT: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn take_mip_creation_mirror(handle: u64) -> bool {
    if CREATION_MIRRORS_COUNT.load(Relaxed) == 0 {
        return false;
    }
    let mut set = CREATION_MIRRORS.lock().unwrap_or_else(|e| e.into_inner());
    let hit = set.remove(&handle);
    if hit {
        CREATION_MIRRORS_COUNT.store(set.len(), Relaxed);
    }
    hit
}

pub(in crate::Graphics::Resources::TextureEvents) fn shown_slots(address: u64) -> Vec<u64> {
    with_registry(|r| {
        r.by_address
            .get(&address)
            .map(|v| v.iter().map(|(h, _)| *h).collect())
            .unwrap_or_default()
    })
}

pub(crate) fn mip_slots_to_remake(handle: u64) -> (Vec<u64>, BTreeSet<u64>) {
    with_registry(|r| {
        let shown = r
            .by_address
            .get(&handle)
            .map(|v| v.iter().map(|(h, _)| *h).collect())
            .unwrap_or_default();
        (shown, r.take_creation_slots(handle))
    })
}

pub(crate) fn slots_showing(address: u64) -> Vec<u64> {
    let (mut shown, creation) = mip_slots_to_remake(address);
    if !creation.is_empty() {
        let mut mirrors = CREATION_MIRRORS.lock().unwrap_or_else(|e| e.into_inner());
        for slot in creation {
            mirrors.insert(slot);
            shown.push(slot);
        }
        CREATION_MIRRORS_COUNT.store(mirrors.len(), Relaxed);
    }
    shown
}

pub(crate) fn upload_memory(len: u64) -> Option<(ID3D12Resource, u64, *mut u8)> {
    #[cfg(test)]
    if FAIL_NEXT_UPLOAD.with(std::cell::Cell::take) {
        return None;
    }
    upload_then(len, |_| true, |_, cut| cut)
}

#[cfg(test)]
#[allow(dead_code)]
pub(crate) fn fail_next_upload_for_test(complete_read: impl FnOnce()) {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            FAIL_NEXT_UPLOAD.with(std::cell::Cell::take);
        }
    }

    assert!(!FAIL_NEXT_UPLOAD.with(|fail| fail.replace(true)));
    let _reset = Reset;
    complete_read();
    assert!(
        !FAIL_NEXT_UPLOAD.with(std::cell::Cell::get),
        "read did not attempt an upload"
    );
}

pub(in crate::Graphics::Resources::TextureEvents) fn release(start: u64, len: u64, why: usize) -> u64 {
    if len == 0 {
        return 0;
    }
    add(why, 1);
    let end = start.saturating_add(len);

    crate::Graphics::Descriptor::Stage::left(start, end);
    with_registry(|r| {
        if why == HANDLE_RELEASES {
            r.take_creation_slots(start);
            r.remove_waiting(start);
        }
        let gone: Vec<u64> = r.entries.range(start..end).map(|(a, _)| *a).collect();
        for a in &gone {
            r.remove_entry(*a);
            told(*a);
        }
        add(REMOVED, gone.len() as u64);
        if r.entries
            .range(..start)
            .next_back()
            .is_some_and(|(a, e)| e.shape.meets(*a, start, end))
        {
            add(OVERLAP_LEFT, 1);
        }
        let addresses: Vec<u64> = r.by_address.range(start..end).map(|(a, _)| *a).collect();
        let mut unbind = Vec::new();
        for a in addresses {
            for (handle, hosted) in r.by_address.remove(&a).unwrap_or_default() {
                if let Some(shown) = r.by_handle.remove(&handle) {
                    r.lingering.insert(handle, (shown, hosted.clone()));
                }
                unbind.push((handle, hosted));
            }
        }
        with_queue(|q| {
            let mut freed = 0;
            for p in q
                .uploads
                .iter()
                .filter(|p| (start..end).contains(&p.late.address))
            {
                let mut state = p.late.state();
                match std::mem::replace(&mut *state, Bytes::Dropped) {
                    Bytes::Dropped => continue,
                    Bytes::Read(_, bytes) => freed += bytes,
                    Bytes::Waiting | Bytes::Reading => {}
                }
                drop(state);
                p.late.settled.notify_all();
                add(DROPPED, 1);
            }
            q.bytes = q.bytes.saturating_sub(freed);
            q.unbind.extend(unbind);
        });
        gone.len() as u64
    })
}

pub(in crate::Graphics::Resources::TextureEvents) const ALIAS_BLOCK: usize = 64 << 10;

pub(in crate::Graphics::Resources::TextureEvents) fn ours_spans(
    at: usize,
    len: usize,
    streamed_alias: Option<usize>,
    mut aliases_of_block: impl FnMut(usize) -> Vec<usize>,
) -> Vec<(usize, usize)> {
    if len == 0 {
        return Vec::new();
    }
    let end = at.saturating_add(len);
    let primary_b = streamed_alias.filter(|&b| b != at);
    let mut raw: Vec<(usize, usize)> = Vec::with_capacity(2);
    raw.push((at, end));
    if let Some(b) = primary_b {
        raw.push((b, b.saturating_add(len)));
    }
    let covered = |s: usize, e: usize| -> bool {
        (s >= at && e <= end) || primary_b.is_some_and(|b| s >= b && e <= b.saturating_add(len))
    };
    let first_block = at / ALIAS_BLOCK;
    let last_block = end.div_ceil(ALIAS_BLOCK);
    for block in first_block..last_block {
        let page = block * ALIAS_BLOCK;
        let offset = at.saturating_sub(page);
        let bytes = end
            .saturating_sub(page)
            .min(ALIAS_BLOCK)
            .saturating_sub(offset);
        if bytes == 0 {
            continue;
        }
        for other in aliases_of_block(page) {
            if other == page {
                continue;
            }
            let alias_start = other.saturating_add(offset);
            let alias_end = alias_start.saturating_add(bytes);
            if !covered(alias_start, alias_end) {
                raw.push((alias_start, alias_end));
            }
        }
    }
    raw.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(raw.len());
    for (s, e) in raw {
        if s >= e {
            continue;
        }
        match merged.last_mut() {
            Some((prev_s, prev_len)) if s <= prev_s.saturating_add(*prev_len) => {
                let new_end = prev_s.saturating_add(*prev_len).max(e);
                *prev_len = new_end - *prev_s;
            }
            _ => merged.push((s, e - s)),
        }
    }
    merged
}

pub(crate) fn ours(at: usize, len: usize) {
    if len == 0 {
        return;
    }
    let spans = ours_spans(
        at,
        len,
        crate::Graphics::Streamed::alias(at),
        crate::Graphics::TitleViews::aliases_of_block,
    );
    if spans.is_empty() {
        return;
    }
    with_registry(|r| {
        let mut hits: Vec<(u64, u64, u64)> = Vec::new();
        for &(from, bytes) in &spans {
            let start = from as u64;
            let end = start.saturating_add(bytes as u64);
            for a in r.meeting(start, end) {
                hits.push((a, start, end));
            }
        }
        if hits.is_empty() {
            return;
        }

        hits.sort_unstable_by_key(|&(a, _, _)| a);
        hits.dedup_by_key(|h| h.0);
        with_queue(|q| {
            for (a, start, end) in hits {
                let Some(e) = r.entries.get(&a) else { continue };
                add(OWN_WRITES, 1);

                let _ = (start, end);
                e.hosted.queued.fetch_add(1, Relaxed);

                q.uploads.push(Pending {
                    late: Late::new(e.hosted.clone(), e.shape.clone(), a),
                    frame: crate::Graphics::Frame::current(),
                });
            }
        });
    });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoSkip {
    NoTextures,

    NotPlaying,

    SetIndex,
}

pub fn video_skipped(why: VideoSkip) {
    add(
        match why {
            VideoSkip::NoTextures => VIDEO_SKIP_NO_TEXTURES,
            VideoSkip::NotPlaying => VIDEO_SKIP_NOT_PLAYING,
            VideoSkip::SetIndex => VIDEO_SKIP_SET,
        },
        1,
    );
}

pub(crate) struct ObjectUpload {
    pub(crate) host: Arc<crate::Graphics::Resource::HostTexture>,

    pub(crate) buffer: ID3D12Resource,
    pub(crate) copies: Vec<(u32, D3D12_PLACED_SUBRESOURCE_FOOTPRINT)>,
}

// SAFETY: D3D12 resources are free-threaded.
unsafe impl Send for ObjectUpload {}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(dead_code)]
pub(in crate::Graphics::Resources::TextureEvents) enum Fill {
    #[default]
    Made,

    Unmap,

    Video {
        plane: u32,
        set: u32,
    },
}

#[derive(Default)]
#[allow(dead_code)]
pub(in crate::Graphics::Resources::TextureEvents) struct Filled {
    pub(in crate::Graphics::Resources::TextureEvents) fill: Fill,

    pub(in crate::Graphics::Resources::TextureEvents) told: bool,

    pub(in crate::Graphics::Resources::TextureEvents) from: u32,
    pub(in crate::Graphics::Resources::TextureEvents) runs: Vec<(u64, u64)>,

    pub(in crate::Graphics::Resources::TextureEvents) events: u64,

    pub(in crate::Graphics::Resources::TextureEvents) size: usize,
    pub(in crate::Graphics::Resources::TextureEvents) hash: Option<blake3::Hash>,
    pub(in crate::Graphics::Resources::TextureEvents) frame: u64,
    pub(in crate::Graphics::Resources::TextureEvents) checked: u64,
}

pub(in crate::Graphics::Resources::TextureEvents) struct Fed {
    pub(in crate::Graphics::Resources::TextureEvents) host: std::sync::Weak<crate::Graphics::Resource::HostTexture>,
    pub(in crate::Graphics::Resources::TextureEvents) layout: crate::Codecs::Texture::Layout,

    pub(in crate::Graphics::Resources::TextureEvents) footprints: Vec<(u32, Arc<Footprints>)>,
}

#[derive(Default)]
pub(in crate::Graphics::Resources::TextureEvents) struct Open {
    pub(in crate::Graphics::Resources::TextureEvents) maps: Vec<u64>,
    pub(in crate::Graphics::Resources::TextureEvents) written: bool,

    pub(in crate::Graphics::Resources::TextureEvents) stated: bool,
}

impl Open {
    pub(in crate::Graphics::Resources::TextureEvents) fn recent(&self, frame: u64) -> bool {
        self.maps.last().is_some_and(|&f| f + KEPT_OPEN >= frame)
    }
}

pub(in crate::Graphics::Resources::TextureEvents) const KEPT_OPEN: u64 = 2;

#[derive(Default)]
pub(in crate::Graphics::Resources::TextureEvents) struct Objects {
    pub(in crate::Graphics::Resources::TextureEvents) filled: BTreeMap<u64, Filled>,

    pub(in crate::Graphics::Resources::TextureEvents) fed: std::collections::HashMap<usize, Fed>,

    pub(in crate::Graphics::Resources::TextureEvents) open: std::collections::HashMap<usize, Open>,

    pub(in crate::Graphics::Resources::TextureEvents) last_set: std::collections::HashMap<usize, u32>,

}

pub(in crate::Graphics::Resources::TextureEvents) static OBJECTS: Mutex<Option<Objects>> = Mutex::new(None);

pub(in crate::Graphics::Resources::TextureEvents) fn with_objects<R>(f: impl FnOnce(&mut Objects) -> R) -> R {
    let mut g = OBJECTS.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(Objects::default))
}

pub(in crate::Graphics::Resources::TextureEvents) static ANY_FED: AtomicBool = AtomicBool::new(false);

pub(in crate::Graphics::Resources::TextureEvents) const READ_LOCK: u8 = 1;

pub fn unlocking(mode: Option<u8>) {
    UNLOCKING.set(mode.unwrap_or(0));
}

pub(crate) fn object_created(
    resource: crate::Graphics::ComObjects::This,
    kind: crate::Graphics::Resource::Creation,
) {
    if crate::Graphics::Resource::title_fills(resource) {
        add(OBJECT_CREATED + kind.index(), 1);
    }

    if kind != crate::Graphics::Resource::Creation::PlacedView {
        if let Some((memory, _)) = crate::Graphics::Resource::texture_memory(resource) {
            with_objects(|o| {
                o.filled.remove(&(memory as u64));
            });
        }
    }
}

pub(crate) fn object_released(resource: crate::Graphics::ComObjects::This) {
    with_objects(|o| {
        let key = resource as usize;
        o.fed.remove(&key);
        o.open.remove(&key);
    });
}

pub(crate) fn object_mapped(resource: crate::Graphics::ComObjects::This) {
    let frame = crate::Graphics::Frame::current();
    with_objects(|o| {
        o.open
            .entry(resource as usize)
            .or_default()
            .maps
            .push(frame);
    });
}

pub(crate) fn object_unmapped(resource: crate::Graphics::ComObjects::This) {
    let mode = UNLOCKING.get();
    let flagged = !crate::Graphics::Resource::title_fills(resource);
    let wrote = crate::Graphics::Texture::host_wrote(resource as usize);
    let host_side = flagged || wrote;
    add(UNMAPS_SEEN, 1);
    match mode {
        0 => add(UNMAP_NO_MODE + usize::from(host_side), 1),
        READ_LOCK => add(UNMAP_READ, 1),
        _ => {}
    }
    let written = mode != READ_LOCK;
    let stated = mode != 0 && mode != READ_LOCK;
    let frame = crate::Graphics::Frame::current();
    let last = with_objects(|o| {
        let key = resource as usize;
        match o.open.get_mut(&key) {
            None => Some((written, stated)),
            Some(e) => {
                e.maps.pop();
                e.written |= written;
                e.stated |= stated;
                let w = (e.written, e.stated);
                if e.maps.is_empty() {
                    o.open.remove(&key);
                    Some(w)
                } else if w.0 && !e.recent(frame) {
                    add(UNMAP_KEPT_OPEN, 1);
                    e.written = false;
                    e.stated = false;
                    Some(w)
                } else {
                    None
                }
            }
        }
    });
    let Some((written, stated)) = last else {
        add(UNMAP_NOT_LAST, 1);
        return;
    };
    if !written {
        return;
    }
    if host_side {
        add(UNMAP_HOST, 1);
        if stated {
            lock_written(resource, mode, flagged, wrote);
        }
        return;
    }
    if !crate::Graphics::Resource::evented(resource) {
        add(UNMAP_NOT_EVENTED, 1);
        return;
    }
    let Some((memory, desc)) = crate::Graphics::Resource::texture_memory(resource) else {
        return;
    };
    add(UNMAPS_WRITTEN, 1);
    let address = memory as u64;
    let found = if crate::Graphics::Resource::addressed(resource) {
        crate::Graphics::Resource::textures_at(address)
    } else {
        vec![crate::Graphics::Resource::AtAddress {
            resource,
            placed: false,
            desc,
            host: crate::Graphics::Resource::host_copy_made(resource),
        }]
    };
    if feed(address, found, Fill::Unmap, &UNMAP_COUNTS, 0) == 0 {
        add(UNMAP_NO_HOST, 1);
    }
}
