use super::*;

pub(in crate::Graphics::Commands::List) const ALLOCATOR_IIDS: [Iid; 4] = [
    guid(
        0x6102dee4,
        0xaf59,
        0x4b09,
        [0xb9, 0x99, 0xb4, 0x4d, 0x73, 0xf0, 0x9b, 0x24],
    ),
    PAGEABLE_IIDS[0],
    PAGEABLE_IIDS[1],
    PAGEABLE_IIDS[2],
];

pub(in crate::Graphics::Commands::List) const LIST_IIDS: [Iid; 10] = [
    guid(
        0x7116d91c,
        0xe7e4,
        0x47ce,
        [0xb8, 0xc6, 0xec, 0x81, 0x68, 0xf4, 0x37, 0xe5],
    ),
    guid(
        0x5b160d0f,
        0xac1b,
        0x4185,
        [0x8b, 0xa8, 0xb3, 0xae, 0x42, 0xa5, 0xa4, 0x55],
    ),
    guid(
        0x553103fb,
        0x1fe7,
        0x4557,
        [0xbb, 0x38, 0x94, 0x6d, 0x7d, 0x0e, 0x7c, 0xa7],
    ),
    guid(
        0x38c3e585,
        0xff17,
        0x412c,
        [0x91, 0x50, 0x4f, 0xc6, 0xf9, 0xd7, 0x2a, 0x28],
    ),
    guid(
        0x6fda83a7,
        0xb84c,
        0x4e38,
        [0x9a, 0xc8, 0xc7, 0xbd, 0x22, 0x01, 0x6b, 0x3d],
    ),
    guid(
        0x8754318e,
        0xd3a9,
        0x4541,
        [0x98, 0xcf, 0x64, 0x5b, 0x50, 0xdc, 0x48, 0x74],
    ),
    guid(
        0x55050859,
        0x4024,
        0x474c,
        [0x98, 0xcf, 0x64, 0x5b, 0x51, 0xdc, 0x48, 0x74],
    ),
    guid(
        0xc3827890,
        0x4024,
        0x474c,
        [0x98, 0xcf, 0x64, 0x5b, 0x51, 0xdc, 0x48, 0x74],
    ),
    PAGEABLE_IIDS[1],
    PAGEABLE_IIDS[2],
];

#[repr(C)]
pub(in crate::Graphics::Commands::List) struct Allocator {
    pub(in crate::Graphics::Commands::List) object: Object,
    pub(in crate::Graphics::Commands::List) kind: u32,
}

#[repr(C)]
pub(in crate::Graphics::Commands::List) struct List {
    pub(in crate::Graphics::Commands::List) object: Object,
    pub(in crate::Graphics::Commands::List) kind: u32,

    pub(in crate::Graphics::Commands::List) put: [u64; 5],
    pub(in crate::Graphics::Commands::List) reserved: [u32; 64],

    pub(in crate::Graphics::Commands::List) graphics_root_headers: [u32; 128],
    pub(in crate::Graphics::Commands::List) compute_root_headers: [u32; 128],
    pub(in crate::Graphics::Commands::List) pipeline_shadow: [u32; 8],

    pub(in crate::Graphics::Commands::List) newer: [u32; 256],

    pub(in crate::Graphics::Commands::List) uploads: std::sync::Mutex<Vec<Vec<u8>>>,
    pub(in crate::Graphics::Commands::List) host: Option<crate::Graphics::Host::HostList>,
    pub(in crate::Graphics::Commands::List) state: std::sync::Mutex<crate::Graphics::Draw::State>,

    pub(in crate::Graphics::Commands::List) earlier: Vec<Part>,

    pub(in crate::Graphics::Commands::List) gate: Vec<ValueWait>,

    pub(in crate::Graphics::Commands::List) taken: std::sync::atomic::AtomicBool,
    pub(in crate::Graphics::Commands::List) worked: std::sync::atomic::AtomicBool,

    pub(in crate::Graphics::Commands::List) syncs: std::sync::atomic::AtomicU32,
}

pub(in crate::Graphics::Commands::List) struct Part {
    pub(in crate::Graphics::Commands::List) waits: Vec<ValueWait>,
    pub(in crate::Graphics::Commands::List) host: crate::Graphics::Host::HostList,
}

const _: () = assert!(offset_of!(List, put) == 0x18);

const _: () = assert!(offset_of!(List, pipeline_shadow) + 32 == 0x560);

pub(crate) fn with_state(
    this: This,
    f: impl FnOnce(&crate::Graphics::Host::HostList, &mut crate::Graphics::Draw::State),
) {
    let Some(list) = host_list(this) else { return };
    // SAFETY: the title passes one of our lists.
    let state = unsafe { &(*this.cast::<List>()).state };
    f(list, &mut state.lock().unwrap_or_else(|e| e.into_inner()));
}

pub(crate) fn tables_done(lists: &[This]) {
    for &this in lists {
        if this.is_null() {
            continue;
        }
        // SAFETY: the title passes our lists.
        let list = unsafe { &*this.cast::<List>() };
        if !waits_in(list) {
            list.state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .tables_done();
        }
    }
}

pub(crate) fn host_list<'a>(this: This) -> Option<&'a crate::Graphics::Host::HostList> {
    if this.is_null() {
        return None;
    }
    // SAFETY: the title passes one of our lists.
    unsafe { (*this.cast::<List>()).host.as_ref() }
}

pub(crate) fn host_lists_of<'a>(this: This) -> Vec<&'a crate::Graphics::Host::HostList> {
    if this.is_null() {
        return Vec::new();
    }
    // SAFETY: the title passes one of our lists, closed: nothing records

    let list = unsafe { &*this.cast::<List>() };
    list.earlier
        .iter()
        .map(|p| &p.host)
        .chain(list.host.as_ref())
        .collect()
}

pub(crate) fn with_recording<R>(
    this: This,
    f: impl FnOnce(&crate::Graphics::Host::HostList, &mut crate::Graphics::Draw::State) -> R,
) -> Option<R> {
    if this.is_null() {
        return None;
    }
    // SAFETY: the title passes a command list, ours or not: an object whose first field is

    let table = unsafe { this.cast::<*const ()>().read() };
    if table != LIST_FUNCTIONS.0.as_ptr().cast() && table != NEWER_LIST_FUNCTIONS.0.as_ptr().cast()
    {
        return None;
    }
    // SAFETY: one of our lists, by its table.
    let list = unsafe { &*this.cast::<List>() };
    let host = list.host.as_ref()?;
    let mut state = list.state.lock().unwrap_or_else(|e| e.into_inner());
    Some(f(host, &mut state))
}

pub(crate) struct Detached {
    pub(in crate::Graphics::Commands::List) host: crate::Graphics::Host::HostList,
    pub(in crate::Graphics::Commands::List) _uploads: Vec<Vec<u8>>,

    pub(in crate::Graphics::Commands::List) _state: Option<crate::Graphics::Draw::State>,
}

impl Detached {
    pub(crate) fn host(&self) -> &crate::Graphics::Host::HostList {
        &self.host
    }
}

pub(in crate::Graphics::Commands::List) struct Idle(pub(in crate::Graphics::Commands::List) crate::Graphics::Host::HostList, pub(in crate::Graphics::Commands::List) u64);

// SAFETY: D3D12 objects are free-threaded, and an idle list is touched by

unsafe impl Send for Idle {}

pub(in crate::Graphics::Commands::List) static IDLE: std::sync::Mutex<(Vec<Idle>, u64)> = std::sync::Mutex::new((Vec::new(), 0));

pub(in crate::Graphics::Commands::List) const IDLE_MOST: (usize, u64) = (1024, 256 << 20);

pub(in crate::Graphics::Commands::List) static SPARE_STATES: std::sync::Mutex<Vec<crate::Graphics::Draw::State>> =
    std::sync::Mutex::new(Vec::new());

pub(in crate::Graphics::Commands::List) fn spare_state() -> crate::Graphics::Draw::State {
    SPARE_STATES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .pop()
        .unwrap_or_default()
}

pub(in crate::Graphics::Commands::List) fn idle_list() -> Option<crate::Graphics::Host::HostList> {
    let mut idle = IDLE.lock().unwrap_or_else(|e| e.into_inner());
    let Idle(list, bytes) = idle.0.pop()?;
    idle.1 -= bytes;
    Some(list)
}

pub(in crate::Graphics::Commands::List) fn fresh_list() -> Option<crate::Graphics::Host::HostList> {
    match idle_list() {
        Some(list) => {
            list.open();
            Some(list)
        }
        None => crate::Graphics::Host::host().and_then(|h| h.new_list().ok()),
    }
}

pub(in crate::Graphics::Commands::List) fn spare_list() -> Option<crate::Graphics::Host::HostList> {
    idle_list().or_else(|| crate::Graphics::Host::host().and_then(|h| h.new_closed_list().ok()))
}

pub(crate) fn recycle(lists: Vec<Detached>, ran: &[usize]) {
    let mut cleared_states = Vec::new();
    let mut ready_hosts = Vec::new();
    for (
        i,
        Detached {
            host,
            _uploads,
            _state,
        },
    ) in lists.into_iter().enumerate()
    {
        if let Some(mut state) = _state {
            state.clear();
            cleared_states.push(state);
        }
        drop(_uploads);
        if !ran.contains(&i) {
            crate::Graphics::Host::drop_later(host);
            continue;
        }

        host.release();
        let bytes = host.scratch_kept();
        ready_hosts.push(Idle(host, bytes));
    }
    if !cleared_states.is_empty() {
        let mut spare = SPARE_STATES.lock().unwrap_or_else(|e| e.into_inner());
        for state in cleared_states {
            if spare.len() < IDLE_MOST.0 {
                spare.push(state);
            }
        }
    }
    if !ready_hosts.is_empty() {
        let mut overflow = Vec::new();
        {
            let mut idle = IDLE.lock().unwrap_or_else(|e| e.into_inner());
            for item in ready_hosts {
                if idle.0.len() < IDLE_MOST.0 && idle.1 + item.1 <= IDLE_MOST.1 {
                    idle.1 += item.1;
                    idle.0.push(item);
                } else {
                    overflow.push(item.0);
                }
            }
        }
        for host in overflow {
            crate::Graphics::Host::drop_later(host);
        }
    }
}

pub(in crate::Graphics::Commands::List) fn cut(this: This, wait: ValueWait) {
    waited_at(&wait);
    if this.is_null() {
        return;
    }
    // SAFETY: the title passes one of our lists; a list is recorded by one

    let list = unsafe { &mut *this.cast_mut().cast::<List>() };
    let Some(current) = list.host.as_ref() else {
        return;
    };
    if current.untouched() {
        list.gate.push(wait);
        return;
    }
    let Some(fresh) = fresh_list() else {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| tracing::warn!("command lists: no host list for the part after a wait; the wait moves to the part's start (said once)"));
        list.gate.push(wait);
        return;
    };

    let open = crate::Graphics::Query::hand_over(current);
    current.close();
    static CUTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    if CUTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 4 {
        tracing::debug!(
            parts = list.earlier.len() + 2,
            "command lists: a list is cut at a wait for a memory value"
        );
    }
    if let Some(done) = list.host.replace(fresh) {
        let waits = std::mem::replace(&mut list.gate, vec![wait]);
        list.earlier.push(Part { waits, host: done });
    }

    if let Some(host) = list.host.as_ref() {
        list.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .replay(host);
        crate::Graphics::Query::take_over(host, open);
    }
}

pub(in crate::Graphics::Commands::List) static WAITED: std::sync::Mutex<Option<std::collections::HashSet<u64>>> =
    std::sync::Mutex::new(None);

pub(in crate::Graphics::Commands::List) fn waited_at(wait: &ValueWait) {
    let (address, bytes) = wait.place();
    if address == 0 {
        return;
    }
    let mut waited = WAITED.lock().unwrap_or_else(|e| e.into_inner());
    let words = waited.get_or_insert_with(Default::default);
    for word in (address as u64 & !7..address as u64 + bytes as u64).step_by(8) {
        words.insert(word);
    }
}

pub(in crate::Graphics::Commands::List) fn waited(address: u64, bytes: usize) -> bool {
    let waited = WAITED.lock().unwrap_or_else(|e| e.into_inner());
    let Some(words) = waited.as_ref() else {
        return false;
    };
    (address & !7..address + bytes as u64)
        .step_by(8)
        .any(|word| words.contains(&word))
}

pub(in crate::Graphics::Commands::List) fn end_at_write(this: This, address: u64, what: Written, bytes: usize) {
    use crate::Graphics::Queues::{WRITE_ENDED, WRITE_JOINED, WRITE_NO_LIST, write};
    // SAFETY: the title passes one of our lists; a list is recorded by one

    let list = unsafe { &mut *this.cast_mut().cast::<List>() };
    let Some(current) = list.host.as_ref() else {
        return;
    };
    if list.gate.is_empty()
        && current.untouched()
        && let Some(last) = list.earlier.last()
        && last.host.ends_at_write()
    {
        defer_write_on(&last.host, address, what, bytes);
        write(WRITE_JOINED);
        return;
    }
    defer_write_on(current, address, what, bytes);
    let Some(fresh) = fresh_list() else {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            tracing::warn!(
                "command lists: no host list for the part after a bottom-of-pipe write; it counts when its list has run \
                 (said once)"
            )
        });
        write(WRITE_NO_LIST);
        return;
    };

    let open = crate::Graphics::Query::hand_over(current);
    current.end_at_write();
    current.close();
    static ENDS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    if ENDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 4 {
        tracing::debug!(
            parts = list.earlier.len() + 2,
            address = format_args!("{address:#x}"),
            "command lists: a host list ends at a bottom-of-pipe write a queue may wait for"
        );
    }
    if let Some(done) = list.host.replace(fresh) {
        let waits = std::mem::take(&mut list.gate);
        list.earlier.push(Part { waits, host: done });
    }

    if let Some(host) = list.host.as_ref() {
        list.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .replay(host);
        crate::Graphics::Query::take_over(host, open);
    }
    write(WRITE_ENDED);
}

pub(in crate::Graphics::Commands::List) fn waits_in(list: &List) -> bool {
    !list.gate.is_empty() || list.earlier.iter().any(|p| !p.waits.is_empty())
}

pub(crate) fn cut_list(this: This) -> bool {
    if this.is_null() {
        return false;
    }
    // SAFETY: one of our lists, closed and submitted: nothing records

    waits_in(unsafe { &*this.cast::<List>() })
}

pub(crate) type Parts = Vec<(Vec<ValueWait>, Vec<Detached>, Vec<usize>)>;

pub(crate) fn detach_parts(lists: &[This]) -> Parts {
    let mut parts: Parts = vec![(Vec::new(), Vec::new(), Vec::new())];

    let mut seen: Vec<(This, Option<(usize, Vec<usize>)>)> = Vec::new();
    for &this in lists {
        if this.is_null() {
            continue;
        }
        if let Some((_, at)) = seen.iter().find(|(t, _)| *t == this) {
            match at {
                Some((entry, places)) if entry + 1 == parts.len() => {
                    parts[*entry].2.extend_from_slice(places)
                }
                _ => {
                    static ONCE: std::sync::Once = std::sync::Once::new();
                    ONCE.call_once(|| {
                        tracing::warn!(
                            "command lists: a list named twice by a submission that waits for memory values runs once \
                             (said once)"
                        )
                    });
                }
            }
            continue;
        }
        let Some(fresh) = spare_list() else {
            continue;
        };
        // SAFETY: one of our lists, closed and submitted: nothing records

        let list = unsafe { &mut *this.cast_mut().cast::<List>() };
        let Some(host) = list.host.replace(fresh) else {
            continue;
        };
        taking(list, list.earlier.first().map_or(&host, |part| &part.host));
        let earlier = std::mem::take(&mut list.earlier);
        let gate = std::mem::take(&mut list.gate);
        let uploads = std::mem::take(&mut *list.uploads.lock().unwrap_or_else(|e| e.into_inner()));
        let spare = spare_state();
        let state = std::mem::replace(
            &mut *list.state.lock().unwrap_or_else(|e| e.into_inner()),
            spare,
        );
        let single = gate.is_empty() && earlier.iter().all(|part| part.waits.is_empty());
        let mut pieces: Vec<(Vec<ValueWait>, Detached)> = earlier
            .into_iter()
            .map(|part| {
                (
                    part.waits,
                    Detached {
                        host: part.host,
                        _uploads: Vec::new(),
                        _state: None,
                    },
                )
            })
            .collect();
        pieces.push((
            gate,
            Detached {
                host,
                _uploads: uploads,
                _state: Some(state),
            },
        ));
        let mut places = Vec::new();
        for (waits, detached) in pieces {
            if !waits.is_empty() {
                parts.push((waits, Vec::new(), Vec::new()));
            }
            let entry = parts.len() - 1;
            let (_, taken, order) = &mut parts[entry];
            let place = taken.len();
            order.push(place);
            taken.push(detached);
            places.push(place);
        }
        seen.push((this, single.then(|| (parts.len() - 1, places))));
    }

    parts.retain(|(_, taken, _)| !taken.is_empty());
    parts
}

pub(in crate::Graphics::Commands::List) fn taking(list: &List, host: &crate::Graphics::Host::HostList) {
    use std::sync::atomic::Ordering::Relaxed;
    let again = list.taken.swap(true, Relaxed);
    if !again {
        list.worked.store(!host.untouched(), Relaxed);
    }
    host.mark(crate::Graphics::Host::Repeat {
        syncs: list.syncs.load(Relaxed) > 0,
        again,
        worked: again && list.worked.load(Relaxed),
    });
}
