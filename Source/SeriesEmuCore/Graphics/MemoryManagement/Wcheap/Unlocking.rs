use super::*;

pub fn unlocking(lock: Lock) {
    if lock.ptr == 0 || lock.size == 0 {
        return;
    }

    if let Some(rb) = lock
        .resource
        .and_then(|r| crate::Graphics::CopyBack::Readbacks::at(r.memory))
    {
        crate::Graphics::CopyBack::Readbacks::closing(&rb);
        return;
    }

    if lock.mode != 1
        && let Some(object) = lock_object(&lock)
    {
        crate::Graphics::BufferObjects::lock_closing(&object);
        let how = crate::Graphics::Shadow::object_written(&object);
        crate::Graphics::BufferObjects::closed(&object, how);
        return;
    }
    let Some(resource) = lock.resource else {
        return;
    };
    if !crate::Graphics::Regions::meets_wc_heap(lock.ptr, lock.size) {
        return;
    }
    let seen = {
        let mut open = open();
        match open.get_mut(&lock.ptr) {
            None => None,
            Some(entry) => {
                entry.openers -= 1;
                let last = entry.openers == 0;
                if last {
                    open.remove(&lock.ptr);
                }
                Some(last)
            }
        }
    };

    if seen.is_some() && lock.mode != 1 && is_taken(&resource) {
        let now = crate::Graphics::Shadow::taken_written(resource.memory as u64);
        if registry_on()
            && let Some(b) = registry().get_mut(&resource.memory)
        {
            b.lock_uploads += 1;
        }

        let _ = now;
        return;
    }
    let (start, end) = (
        lock.ptr.max(resource.memory),
        lock.ptr
            .saturating_add(lock.size)
            .min(resource.memory.saturating_add(resource.len)),
    );
    let why = match seen {
        None => Some(NotFinal::NoLock),
        Some(false) => Some(NotFinal::StillOpen),
        _ if lock.mode != 2 => Some(NotFinal::NotWrite),
        _ if resource.texture() => Some(NotFinal::Texture),
        _ if !resource.owned_here()
            || start >= end
            || !crate::Graphics::Regions::in_wc_heap(start, end - start) =>
        {
            Some(NotFinal::NotOwned)
        }
        _ => None,
    };
    match why {
        Some(why) => {
            let _ = why;
        }
        None => {
            crate::Graphics::Finals::make(Class::WcHeap, start, end, resource.memory, "an unlock");
        }
    }
}

pub fn created(resource: Resource, initial_data: bool) {
    let uploaded = object_created(&resource);
    let mine = stale_takes(&resource);
    if resource.memory == 0 || resource.len == 0 || !resource.owned_here() {
        return;
    }
    let Some(end) = resource.memory.checked_add(resource.len) else {
        return;
    };
    if !crate::Graphics::Regions::in_wc_heap(resource.memory, resource.len) {
        return;
    }
    let taken = mine.is_some() && crate::Graphics::Regions::in_taken(resource.memory, resource.len);
    let ring = CREATING.with(Cell::get).is_some_and(|c| c.ring);
    if registry_on() {
        let mut map = registry();
        let gone: Vec<usize> = meeting(&map, resource.memory, end)
            .map(|(m, _)| m)
            .collect();
        for m in gone {
            map.remove(&m);
        }
        map.insert(
            resource.memory,
            Buf {
                len: resource.len,
                bind: resource.bind,
                initial_data,
                write_locks: 0,
                taken,
                lock_uploads: 0,
                ring,
            },
        );
        ANY_BUFFER.store(true, Relaxed);
    }


    if taken || uploaded {
        crate::Graphics::Finals::end(resource.memory, end, Ended::Allocated);
        return;
    }
    if initial_data {
        crate::Graphics::Finals::make(
            Class::WcHeap,
            resource.memory,
            end,
            resource.memory,
            "a creation with initial data",
        );
    } else {
        crate::Graphics::Finals::end(resource.memory, end, Ended::Allocated);
    }
}

pub fn released(memory: usize, cpu_kind: u8) {
    if memory == 0 {
        return;
    }

    if let Some(object) = crate::Graphics::BufferObjects::released(memory) {
        crate::Graphics::Shadow::let_go_object(&object);
    }

    if crate::Graphics::CopyBack::Readbacks::released(memory) {
        crate::Graphics::Regions::untake(memory);
        crate::Graphics::Shadow::let_go_taken(memory as u64);
        if registry_on() {
            registry().remove(&memory);
        }
        return;
    }
    if cpu_kind > 1 {
        return;
    }
    if crate::Graphics::Regions::untake(memory) {
        crate::Graphics::Shadow::let_go_taken(memory as u64);
    }
    if registry_on() {
        registry().remove(&memory);
    }
    crate::Graphics::Finals::end_origin(Class::WcHeap, memory, Ended::BufferReleased);
}

pub(in crate::Graphics::MemoryManagement::Wcheap) fn stale_takes(resource: &Resource) -> Option<usize> {
    let mine = CREATING
        .with(Cell::get)
        .and_then(|c| c.registered)
        .filter(|r| r.2)
        .map(|r| r.0);
    if resource.memory == 0 || resource.len == 0 || resource.mem_flags & 4 == 0 {
        return mine;
    }
    for start in crate::Graphics::Regions::taken_meeting(resource.memory, resource.len) {
        if Some(start) == mine {
            continue;
        }

        crate::Graphics::CopyBack::Readbacks::released(start);
        crate::Graphics::Regions::untake(start);
        crate::Graphics::Shadow::let_go_taken(start as u64);
        if STALE_TAKES.fetch_add(1, Relaxed) == 0 {
            tracing::warn!(
                taken = format_args!("{start:#x}"),
                memory = format_args!("{:#x}", resource.memory),
                len = resource.len,
                bind = format_args!("{:#x}", resource.bind),
                "a buffer was created over a buffer the GPU owns whose release was not seen: the old one is given \
                 back (said once; counted)"
            );
        }
    }
    mine
}
