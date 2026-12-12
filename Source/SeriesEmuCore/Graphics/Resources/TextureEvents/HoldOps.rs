use super::*;

pub(in crate::Graphics::Resources::TextureEvents) static HOLDING: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Resources::TextureEvents) fn held() -> std::sync::MutexGuard<'static, BTreeMap<u64, Held>> {
    HELD.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) enum Hold {
    Keep,

    Make(Option<Making>, Found),
}

#[derive(Clone, Copy)]
pub(crate) struct Making {
    pub(in crate::Graphics::Resources::TextureEvents) class: usize,
    pub(in crate::Graphics::Resources::TextureEvents) early: Option<bool>,

    #[allow(dead_code)]
    pub(in crate::Graphics::Resources::TextureEvents) diag: MakingSeen,
}

pub(in crate::Graphics::Resources::TextureEvents) type MakingSeen = ();

pub(in crate::Graphics::Resources::TextureEvents) fn exposure(new: &Hosted) -> Option<bool> {
    (!new.copied_before_any_reader())
        .then(|| crate::Graphics::Host::finished() >= crate::Graphics::Host::started())
}

pub(in crate::Graphics::Resources::TextureEvents) fn exposed(class: usize, early: Option<bool>) {
    match early {
        Some(false) => add(EXPOSED + class, 1),
        Some(true) => add(IDLE + class, 1),
        None => {}
    }
}

pub(crate) fn slot_made(m: Making) {
    add(SLOT_MADE + m.class, 1);
    exposed(m.class, m.early);
}

pub(in crate::Graphics::Resources::TextureEvents) fn same_but_place(
    old_key: &[u32; 14],
    old: &[u32; 10],
    new_key: &[u32; 14],
    new: &[u32; 16],
) -> bool {
    old_key == new_key
        && old[0] == new[0]
        && old[1] == new[1]
        && matches!(new[1], 4 | 5 | 8 | 9 | 10)
        && (!matches!(new[1], 5 | 10) || (old[6], old[7]) == (new[6], new[7]))
        && crate::Graphics::Resource::first_mip(old) == crate::Graphics::Resource::first_mip(new)
}

pub(crate) fn hold(handle: u64, key: u64, view: &View, for_draw: bool) -> Hold {
    let View::Placed(false, resource, desc) = view else {
        return Hold::Make(None, Found::none(Miss::Other, None));
    };
    if HOLDING.load(Relaxed) > 0
        && let Some(h) = held().get(&handle)
        && h.key == key
        && !h.due
    {
        if for_draw {
            add(HELD_BINDS, 1);
        }
        return Hold::Keep;
    }
    let address = address(desc);
    let new_key = crate::Graphics::Resource::placed_desc_key(resource);
    let (texture, found) = with_registry(|r| {
        let texture = find(r, view);

        let (showing, released) = match r.by_handle.get(&handle) {
            Some(s) => (
                r.by_address
                    .get(&s.address)
                    .and_then(|v| v.iter().find(|(h, _)| *h == handle))
                    .map(|(_, old)| (s, old)),
                false,
            ),
            None => (r.lingering.get(&handle).map(|(s, old)| (s, old)), true),
        };
        let Some((new, new_mip_id)) = r
            .entries
            .get(&address)
            .filter(|e| e.key == new_key)
            .map(|e| (e.hosted.clone(), e.mip_id))
        else {
            let released = released && showing.is_some();

            if released {
                r.forget_creation_slot(handle);
            } else {
                r.show(handle, view, &texture);
            }
            if matches!(texture.texture, Err(Miss::Creation)) {
                r.wait_for_mip(address, handle);
            }
            return (texture, Err(released));
        };
        let own = r.written.get(&handle) == Some(&key);

        let same_mip_texture = |s: &Shown| is_same_mip_texture(address, new_mip_id, s);
        let class = match showing {
            None => SHOWED_NOTHING,
            Some((_, old)) if Arc::ptr_eq(old, &new) => SHOWED_SAME,
            Some((s, _)) if !own && !same_mip_texture(s) => SHOWED_COPIED,
            Some((s, _)) if same_texture(&s.key, &s.view, &new_key, desc) => {
                if s.address == address {
                    SHOWED_IN_PLACE
                } else {
                    SHOWED_MOVED
                }
            }

            Some((s, _)) if same_but_place(&s.key, &s.view, &new_key, desc) => {
                if s.address == address {
                    SHOWED_IN_PLACE
                } else {
                    SHOWED_MOVED
                }
            }
            Some(_) => SHOWED_OTHER,
        };
        if released && showing.is_some() {
            add(
                LINGER_MADE + usize::from(matches!(class, SHOWED_IN_PLACE | SHOWED_MOVED)),
                1,
            );
        }


        if desc[1] == 8 && matches!(class, SHOWED_IN_PLACE | SHOWED_MOVED) {
            add(VOLUME_SAME, 1);
        }
        let diag = ();

        let early = if class == SHOWED_SAME {
            None
        } else {
            exposure(&new)
        };
        let keep =
            early.is_some() && matches!(class, SHOWED_IN_PLACE | SHOWED_MOVED | SHOWED_NOTHING);
        if !keep {
            r.show(handle, view, &texture);
        }
        (texture, Ok((new, class, early, keep, diag)))
    });
    let mut held = if HOLDING.load(Relaxed) > 0 {
        Some(held())
    } else {
        None
    };
    let (new, class, early, keep, diag) = match found {
        Ok(found) => found,
        Err(released) => {
            if let Some(h) = held.as_mut().and_then(|h| h.remove(&handle)) {
                HOLDING.fetch_sub(1, Relaxed);
                h.given_up(GAVE_UP_NO_TEXTURE);
            }
            if released {
                add(LINGER_KEPT, 1);
                return Hold::Keep;
            }
            return Hold::Make(None, texture);
        }
    };
    if keep {
        let held = held.get_or_insert_with(super::held);
        match held.get_mut(&handle) {
            Some(h) => {
                if !Arc::ptr_eq(&h.hosted, &new) {
                    add(HELD_NEWER, 1);
                }
                (h.key, h.hosted, h.due) = (key, new, false);
                h.nothing &= class == SHOWED_NOTHING;
            }
            None => {
                held.insert(
                    handle,
                    Held {
                        key,
                        hosted: new,
                        started: crate::Graphics::Host::started(),
                        frame: crate::Graphics::Frame::current(),
                        due: false,
                        nothing: class == SHOWED_NOTHING,
                    },
                );
                HOLDING.fetch_add(1, Relaxed);
                exposed(class, early);
            }
        }
        if for_draw {
            add(HELD_BINDS, 1);
        }
        return Hold::Keep;
    }
    if let Some(h) = held.as_mut().and_then(|h| h.remove(&handle)) {
        HOLDING.fetch_sub(1, Relaxed);
        match class {
            SHOWED_IN_PLACE | SHOWED_MOVED => h.flipped(),
            SHOWED_NOTHING if h.nothing => h.flipped(),
            SHOWED_NOTHING => h.given_up(GAVE_UP_NOTHING),

            SHOWED_SAME => h.flipped(),
            _ => h.given_up(GAVE_UP_OTHER),
        }
    }
    Hold::Make(Some(Making { class, early, diag }), texture)
}

pub(in crate::Graphics::Resources::TextureEvents) fn same_texture(
    old_key: &[u32; 14],
    old: &[u32; 10],
    new_key: &[u32; 14],
    new: &[u32; 16],
) -> bool {
    let dimension = new[1];
    if old[0] != new[0] || old[1] != dimension || !matches!(dimension, 4 | 5 | 8 | 9 | 10) {
        return false;
    }

    if matches!(dimension, 5 | 10) && (old[6], old[7]) != (new[6], new[7]) {
        return false;
    }

    if [0, 2, 3, 8, 9, 10, 11, 12]
        .iter()
        .any(|&i| old_key[i] != new_key[i])
        || old_key[7] & 0xFFFF != new_key[7] & 0xFFFF
    {
        return false;
    }
    if old_key == new_key {
        return crate::Graphics::Resource::first_mip(old) != crate::Graphics::Resource::first_mip(new);
    }
    let (old_levels, new_levels) = (old_key[7] >> 16, new_key[7] >> 16);
    let (big, small, shift) = if old_levels > new_levels {
        (old_key, new_key, old_levels - new_levels)
    } else {
        (new_key, old_key, new_levels.saturating_sub(old_levels))
    };

    (1..16).contains(&shift)
        && big[5] == 0
        && small[5] == 0
        && (big[4] >> shift).max(1) == small[4]
        && (big[6] >> shift).max(1) == small[6]
}

pub(crate) fn due() -> Vec<u64> {
    let mut due = Vec::new();
    if HOLDING.load(Relaxed) > 0 {
        let mut held = held();
        due.extend(
            held.iter_mut()
                .filter(|(_, h)| h.hosted.left.load(Relaxed) || h.hosted.copied_before_any_reader())
                .map(|(&handle, h)| {
                    h.due = true;
                    handle
                }),
        );
    }
    due
}

pub(in crate::Graphics::Resources::TextureEvents) static LINGER: Mutex<Vec<(u64, u64, u64, Arc<Hosted>)>> = Mutex::new(Vec::new());

pub(in crate::Graphics::Resources::TextureEvents) static LINGERING: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Resources::TextureEvents) const LINGER_FRAMES: u64 = 2;

pub(crate) fn linger(handle: u64, hosted: Arc<Hosted>, number: u64) {
    add(LINGER_BEGUN, 1);
    LINGER.lock().unwrap_or_else(|e| e.into_inner()).push((
        number,
        crate::Graphics::Frame::current(),
        handle,
        hosted,
    ));
    LINGERING.fetch_add(1, Relaxed);
}

pub(crate) fn lingered(finished: u64) -> Vec<(u64, Arc<Hosted>)> {
    if LINGERING.load(Relaxed) == 0 {
        return Vec::new();
    }
    let frame = crate::Graphics::Frame::current();
    let holding = (HOLDING.load(Relaxed) > 0).then(held);
    let mut over = Vec::new();
    {
        let mut all = LINGER.lock().unwrap_or_else(|e| e.into_inner());

        let freed_holding = (FREED_COUNT.load(Relaxed) > 0).then(freed);
        let freed_held = |handle: &u64| {
            freed_holding
                .as_ref()
                .is_some_and(|f| f.contains_key(handle))
        };
        let mut i = 0;
        while i < all.len() {
            let (number, since, handle, _) = &all[i];
            if *number <= finished
                && since + LINGER_FRAMES <= frame
                && !holding.as_ref().is_some_and(|h| h.contains_key(handle))
                && !freed_held(handle)
            {
                let (_, _, handle, hosted) = all.swap_remove(i);
                over.push((handle, hosted));
            } else {
                i += 1;
            }
        }
    }
    drop(holding);
    if over.is_empty() {
        return over;
    }
    LINGERING.fetch_sub(over.len() as u64, Relaxed);
    with_registry(|r| {
        over.retain(|(handle, hosted)| {
            if r.lingering
                .get(handle)
                .is_some_and(|(_, h)| Arc::ptr_eq(h, hosted))
            {
                r.lingering.remove(handle);
            }

            !r.by_handle.contains_key(handle)
        });
    });
    over
}

pub(crate) fn linger_over(handle: u64) -> bool {
    with_registry(|r| {
        !r.by_handle.contains_key(&handle)
            && !(HOLDING.load(Relaxed) > 0 && held().contains_key(&handle))
            && !(FREED_COUNT.load(Relaxed) > 0 && freed().contains_key(&handle))
    })
}

pub(crate) fn record_as_made(handle: u64) {
    if HOLDING.load(Relaxed) > 0
        && let Some(h) = held().remove(&handle)
    {
        HOLDING.fetch_sub(1, Relaxed);
        h.given_up(GAVE_UP_REVERTED);
    }
}

pub(crate) fn tried(handle: u64) {
    let mut held = held();
    if held.get(&handle).is_some_and(|h| h.due)
        && let Some(h) = held.remove(&handle)
    {
        HOLDING.fetch_sub(1, Relaxed);
        h.given_up(GAVE_UP_NOT_MADE);
    }
}

pub(crate) fn flips_took(_us: u64) {
    add(FLIP_US, _us);
}

pub(crate) fn released(start: usize, len: usize) {
    let _ = release(start as u64, len as u64, RELEASES);
}

pub fn unmapped(at: usize, len: usize) {
    let _ = release(at as u64, len as u64, UNMAPS);
}

pub(crate) fn slot_freed(handle: u64) {
    let began = crate::Graphics::Host::started();
    let frame = crate::Graphics::Frame::current();
    let showed = with_registry(|r| {
        r.written.remove(&handle);
        let lingering = r.lingering.get(&handle).map(|(_, hosted)| hosted.clone());
        let shows = r.by_handle.get(&handle).and_then(|s| {
            let slots = r.by_address.get(&s.address)?;
            slots
                .iter()
                .find(|(h, _)| *h == handle)
                .map(|(_, hosted)| hosted.clone())
        });
        r.forget_slot(handle);

        if let Some(hosted) = &shows {
            with_queue(|q| q.unbind.push((handle, hosted.clone())));
        }
        let showed = shows.or(lingering);

        let mut freed = freed();
        if freed.contains_key(&handle) {
            add(FREED_RENEWED, 1);
        } else if let Some(hosted) = &showed {
            freed.insert(
                handle,
                Freed {
                    began,
                    frame,
                    showed: hosted.clone(),
                },
            );
            FREED_COUNT.fetch_add(1, Relaxed);
            add(FREED_BEGUN, 1);
        }
        showed.is_some()
    });
    if showed {
        add(FREED_SHOWING, 1);
    }
    if HOLDING.load(Relaxed) > 0
        && let Some(h) = held().remove(&handle)
    {
        HOLDING.fetch_sub(1, Relaxed);
        h.given_up(GAVE_UP_OTHER_VIEW);
        add(FREED_HELD, 1);
    }
}

pub(crate) fn slot_returning(handle: u64) {
    if FREED_COUNT.load(Relaxed) == 0 {
        return;
    }
    let Some(f) = freed().remove(&handle) else {
        return;
    };
    FREED_COUNT.fetch_sub(1, Relaxed);
    add(FREED_ENDED, 1);
    crate::Graphics::Descriptor::mirror_now(handle);
    drop(f);
}

pub(in crate::Graphics::Resources::TextureEvents) struct Freed {
    #[allow(dead_code)]
    pub(in crate::Graphics::Resources::TextureEvents) began: u64,
    #[allow(dead_code)]
    pub(in crate::Graphics::Resources::TextureEvents) frame: u64,

    #[allow(dead_code)]
    pub(in crate::Graphics::Resources::TextureEvents) showed: Arc<Hosted>,
}

pub(in crate::Graphics::Resources::TextureEvents) static FREED: Mutex<BTreeMap<u64, Freed>> = Mutex::new(BTreeMap::new());

pub(in crate::Graphics::Resources::TextureEvents) static FREED_COUNT: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Resources::TextureEvents) fn freed() -> std::sync::MutexGuard<'static, BTreeMap<u64, Freed>> {
    FREED.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn freed_held(handle: u64, view: Option<&View>, for_draw: bool) -> bool {
    if FREED_COUNT.load(Relaxed) == 0 {
        return false;
    }
    let mut all = freed();
    if !all.contains_key(&handle) {
        return false;
    }
    if view.is_some() {
        all.remove(&handle);
        FREED_COUNT.fetch_sub(1, Relaxed);
        add(FREED_WRITTEN, 1);
        return false;
    }
    if for_draw {
        add(FREED_BINDS, 1);
    }
    true
}

pub(crate) fn handle_released(handle: u64) {
    let _ = release(handle, 1, HANDLE_RELEASES);
}

pub(crate) fn handle_created(handle: u64) {
    with_registry(|r| r.mip_creations.insert(handle, BTreeSet::new()));
}

pub(crate) fn handle_shows(
    handle: u64,
    key: [u32; 14],
    first: u32,
    shape: Arc<Shape>,
    hosted: Arc<Hosted>,
    mip_id: Option<crate::Graphics::Mips::MipIdentity>,
) {
    let serial = SERIAL.fetch_add(1, Relaxed);
    let frame = crate::Graphics::Frame::current();
    let replaced = with_registry(|r| {
        let waits = hosted.sent.load(Relaxed) == 0
            && (r.entries.contains_key(&handle) || r.mip_creations.contains_key(&handle));
        hosted.enter();
        let entry = Entry {
            key,
            first,
            serial,
            kind: LEVELS,
            shape,
            hosted,
            mip_id,
            hash: None,
            frame,
        };
        if waits {
            r.waiting.entry(handle).or_default().push(entry);
            add(HANDLE_WAITED, 1);
            return false;
        }
        if let Some(old) = r.entries.insert(handle, entry) {
            old.hosted.leave();
        }
        if let Some(passed) = r.waiting.remove(&handle) {
            add(HANDLE_PASSED, passed.len() as u64);
            for e in passed {
                e.hosted.leave();
            }
        }
        true
    });
    if replaced {
        told(handle);
    }
}
