use super::*;

pub(in crate::Workers) const BUILT: usize = 5;

pub(in crate::Workers) struct Live {
    pub(in crate::Workers) table: &'static Subrender,
    pub(in crate::Workers) base: usize,

    pub(in crate::Workers) homes: Vec<usize>,

    pub(in crate::Workers) added: &'static [u8],
}

pub(in crate::Workers) static LIVE: OnceLock<Live> = OnceLock::new();

pub(in crate::Workers) fn element(by: By, k: usize, index: u8) -> usize {
    match by {
        By::Slot => index as usize + 1,
        By::Worker => index as usize,
        By::Thread | By::Rank => BUILT + k,
    }
}

pub(in crate::Workers) fn elements(by: By, highest: u8) -> (usize, usize) {
    match by {
        By::Slot => (BUILT + 1, highest as usize + 2),
        By::Worker => (BUILT, highest as usize + 1),
        By::Thread | By::Rank => (BUILT, 16),
    }
}

pub(in crate::Workers) fn room(t: &Table, highest: u8) -> usize {
    let (built, all) = elements(t.by, highest);
    t.len - built * t.stride + all * t.stride
}

impl Live {
    pub(in crate::Workers) fn added_elements(&self, i: usize, mut each: impl FnMut(usize, usize)) {
        let t = &self.table.tables[i];
        let (built, _) = elements(t.by, 0);
        for &row in t.rows {
            let first = self.homes[i] + row;
            for (k, &index) in self.added.iter().enumerate() {
                each(
                    first + element(t.by, k, index) * t.stride,
                    first + (built - 1) * t.stride,
                );
            }
        }
    }
}

pub(in crate::Workers) static TRACK: std::sync::RwLock<
    Option<std::collections::HashMap<usize, &'static [std::sync::atomic::AtomicU64; 6]>>,
> = std::sync::RwLock::new(None);

pub(in crate::Workers) extern "C" fn track_cell(
    entry: usize,
    slot: usize,
    kind: usize,
) -> *const std::sync::atomic::AtomicU64 {
    let at = ((slot - BUILT) * 2 + kind).min(5);
    if let Some(cells) = TRACK
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|map| map.get(&entry))
    {
        return &cells[at];
    }
    let mut map = TRACK.write().unwrap_or_else(|e| e.into_inner());
    let cells = *map
        .get_or_insert_with(Default::default)
        .entry(entry)
        .or_insert_with(|| {
            Box::leak(Box::new(
                [const { std::sync::atomic::AtomicU64::new(0) }; 6],
            ))
        });
    &cells[at]
}

pub(in crate::Workers) fn track_made(entry: usize, _: usize) {
    if let Some(cells) = TRACK
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|map| map.get(&entry))
    {
        for cell in cells.iter() {
            cell.store(0, Ordering::Relaxed);
        }
    }
}

#[repr(C, align(16))]
pub(in crate::Workers) struct View(pub(in crate::Workers) [u8; 32]);

pub(in crate::Workers) static SHADOW_VIEWS: std::sync::RwLock<
    Option<std::collections::HashMap<(usize, usize, usize), usize>>,
> = std::sync::RwLock::new(None);

pub(in crate::Workers) extern "C" fn shadow_view(row: usize, scaled: usize, index: usize) -> usize {
    let key = (row, scaled >> 4, index);
    let known = SHADOW_VIEWS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|map| map.get(&key).copied());
    let view = known.unwrap_or_else(|| {
        let mut map = SHADOW_VIEWS.write().unwrap_or_else(|e| e.into_inner());
        *map.get_or_insert_with(Default::default)
            .entry(key)
            .or_insert_with(|| Box::leak(Box::new(View([0; 32]))) as *mut View as usize)
    });
    unsafe {
        let first = *((*(row as *const usize) + index * 8) as *const usize);
        std::ptr::copy_nonoverlapping(first as *const u8, view as *mut u8, 32);
    }
    view
}

unsafe extern "C" {
    pub(in crate::Workers) fn semu_shadow_view_r12();
    pub(in crate::Workers) fn semu_shadow_view_r15();
    pub(in crate::Workers) fn semu_track_load_first();
    pub(in crate::Workers) fn semu_track_store_first();
    pub(in crate::Workers) fn semu_track_clear_second();
    pub(in crate::Workers) fn semu_track_load_second();
    pub(in crate::Workers) fn semu_track_store_second();
    pub(in crate::Workers) fn semu_track_clear_first();
}

pub(in crate::Workers) static RUN_PHASES: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Workers) extern "system" fn run_phases(list: usize, b: usize, c: usize, d: usize) -> u64 {
    static FIRST: std::sync::Once = std::sync::Once::new();
    FIRST.call_once(|| {
        let Some(live) = LIVE.get() else { return };
        let s = live.table;
        for (i, t) in s.tables.iter().enumerate() {
            if t.fill == Fill::Copy {
                // SAFETY: elements of an array of ours, `stride` long each;

                live.added_elements(i, |element, last| unsafe {
                    std::ptr::copy_nonoverlapping(last as *const u8, element as *mut u8, t.stride);
                    for &at in t.fix {
                        let pointer = (element + at) as *mut usize;
                        if let Some(inside) = pointer
                            .read()
                            .checked_sub(last)
                            .filter(|&inside| inside < t.stride)
                        {
                            pointer.write(element + inside);
                        }
                    }
                });
            }
        }
        // SAFETY: app own maker of these semaphores, on its render

        let create: extern "system" fn(u32) -> usize =
            unsafe { std::mem::transmute(live.base + s.semaphore_create) };
        live.added_elements(s.wait_semaphores, |element, _| unsafe {
            (element as *mut usize).write(create(0))
        });
        SeriesEmuCore::Execution::replay_for(live.added);
    });
    // SAFETY: the address the detour stored, of the function's moved start.
    let original: extern "system" fn(usize, usize, usize, usize) -> u64 =
        unsafe { std::mem::transmute(RUN_PHASES.load(Ordering::Acquire)) };
    original(list, b, c, d)
}

pub(in crate::Workers) static RESET: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Workers) extern "system" fn reset(a: usize, b: usize, c: usize, d: usize) -> u64 {
    // SAFETY: the address the detour stored, of the function's moved start.
    let original: extern "system" fn(usize, usize, usize, usize) -> u64 =
        unsafe { std::mem::transmute(RESET.load(Ordering::Acquire)) };
    let result = original(a, b, c, d);
    if let Some(live) = LIVE.get() {
        let i = live.table.reset.1;
        let stride = live.table.tables[i].stride;
        // SAFETY: elements of an array of ours.
        live.added_elements(i, |element, _| unsafe {
            std::ptr::write_bytes(element as *mut u8, 0xFF, stride)
        });
    }
    result
}

pub(in crate::Workers) fn built(first: usize, k: usize) {
    let Some(live) = LIVE.get() else { return };
    let built = &live.table.built[k];
    let (count, _) = elements(built.by, 0);
    let rel = i32::from_le_bytes([
        built.call.bytes[1],
        built.call.bytes[2],
        built.call.bytes[3],
        built.call.bytes[4],
    ]);
    let callee = (live.base + built.call.rva + 5).wrapping_add_signed(rel as isize);
    for &row in built.rows {
        let last = first.wrapping_add_signed(row);
        for (k, &index) in live.added.iter().enumerate() {
            let added = match built.into {
                Some(table) => live.homes[table] + element(built.by, k, index) * built.stride,
                None => last + (element(built.by, k, index) - (count - 1)) * built.stride,
            };
            // SAFETY: an element of an array of ours, or of an object the

            unsafe {
                match built.act {
                    Act::Call => {
                        let call: extern "system" fn(usize) -> usize = std::mem::transmute(callee);
                        call(added);
                    }
                    Act::Copy => std::ptr::copy_nonoverlapping(
                        last as *const u8,
                        added as *mut u8,
                        built.stride,
                    ),
                }
            }
        }
    }
}

pub(in crate::Workers) static VIEWPORTS_CREATE: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Workers) static VIEWPORTS_REFRESH: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Workers) fn slot_viewports() {
    let Some(live) = LIVE.get() else { return };
    let v = &live.table.slot_viewports;
    let table = live.homes[v.table] as *mut usize;
    // SAFETY: the table of ours, as long as the highest index needs; the

    unsafe {
        let last = table.add(BUILT + 1).read();
        if last == 0 {
            return;
        }
        let allocate: extern "system" fn(usize) -> usize =
            std::mem::transmute(live.base + v.allocate);
        for &index in live.added {
            for entry in [index as usize + 1, index as usize + 2] {
                let mut viewport = table.add(entry).read();
                if viewport == 0 {
                    viewport = allocate(v.size);
                    if viewport == 0 {
                        continue;
                    }
                }
                std::ptr::copy_nonoverlapping(last as *const u8, viewport as *mut u8, v.size);
                table.add(entry).write(viewport);
            }
        }
    }
}

pub(in crate::Workers) extern "system" fn viewports_create(a: usize, b: usize, c: usize, d: usize) -> u64 {
    // SAFETY: the address the detour stored, of the function's moved start.
    let original: extern "system" fn(usize, usize, usize, usize) -> u64 =
        unsafe { std::mem::transmute(VIEWPORTS_CREATE.load(Ordering::Acquire)) };
    let result = original(a, b, c, d);
    slot_viewports();
    result
}

pub(in crate::Workers) extern "system" fn viewports_refresh(a: usize, b: usize, c: usize, d: usize) -> u64 {
    // SAFETY: the address the detour stored, of the function's moved start.
    let original: extern "system" fn(usize, usize, usize, usize) -> u64 =
        unsafe { std::mem::transmute(VIEWPORTS_REFRESH.load(Ordering::Acquire)) };
    let result = original(a, b, c, d);
    slot_viewports();
    result
}

pub(in crate::Workers) fn particle_arrays(s: &Subrender) -> ([(usize, usize, u8); 3], usize) {
    let all = *s.added.iter().max().unwrap_or(&0) as usize + 1;
    let mut at = s.particles.size;
    let arrays = s.particles.arrays.map(|(_, stride, fill)| {
        let array = (at, all * stride, fill);
        at += (all * stride).next_multiple_of(8);
        array
    });
    (arrays, at.next_multiple_of(16))
}

pub(in crate::Workers) static PARTICLES: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Workers) extern "system" fn particles(this: usize, b: usize, c: usize, d: usize) -> usize {
    // SAFETY: the address the detour stored, of the function's moved start.
    let original: extern "system" fn(usize, usize, usize, usize) -> usize =
        unsafe { std::mem::transmute(PARTICLES.load(Ordering::Acquire)) };
    let result = original(this, b, c, d);
    if let Some(live) = LIVE.get() {
        for (at, bytes, fill) in particle_arrays(live.table).0 {
            // SAFETY: the object is allocated as long as these arrays need.
            unsafe { std::ptr::write_bytes((this + at) as *mut u8, fill, bytes) };
        }
    }
    result
}

pub(in crate::Workers) fn async_queue_size(s: &Subrender) -> usize {
    (s.async_queue.events_at + (*s.added.iter().max().unwrap_or(&0) as usize + 2) * 8)
        .next_multiple_of(16)
}

pub(in crate::Workers) extern "system" fn async_queue(this: usize, b: usize, c: usize, d: usize) -> usize {
    let Some(live) = LIVE.get() else { return 0 };
    let q = &live.table.async_queue;
    let rel = i32::from_le_bytes([
        q.construct.bytes[1],
        q.construct.bytes[2],
        q.construct.bytes[3],
        q.construct.bytes[4],
    ]);
    let target = (live.base + q.construct.rva + 5).wrapping_add_signed(rel as isize);
    // SAFETY: the constructor app call names, and its own maker of

    unsafe {
        let constructor: extern "system" fn(usize, usize, usize, usize) -> usize =
            std::mem::transmute(target);
        let result = constructor(this, b, c, d);
        let create: extern "system" fn() -> usize = std::mem::transmute(live.base + q.event_create);
        for slot in BUILT + 1..(async_queue_size(live.table) - q.events_at) / 8 {
            ((this + q.events_at + slot * 8) as *mut usize).write(create());
        }
        result
    }
}

pub(in crate::Workers) fn index_store_stub(s: &Subrender) -> Vec<u8> {
    let mut stub = s.index_store.old.to_vec();
    stub.extend([0x40, 0x80, 0xFE, BUILT as u8, 0x72, 0x04]);
    stub.extend([0x40, 0x80, 0xC6, s.added[0] - BUILT as u8]);
    stub.extend([0x40, 0x88, 0xB0]);
    stub.extend((s.index_at as u32).to_le_bytes());
    stub.push(0xC3);
    stub
}

pub(in crate::Workers) fn tag_stub(s: &Subrender) -> Vec<u8> {
    let mut stub = s.tag_index.old.to_vec();
    stub.extend([0x41, 0x80, 0xFA, s.added[0], 0x72, 0x04]);
    stub.extend([0x41, 0x83, 0xEA, s.added[0] - BUILT as u8]);
    stub.push(0xC3);
    stub
}

pub(in crate::Workers) fn asked(most: usize) -> Option<usize> {
    let Ok(text) = Err::<String, std::env::VarError>(std::env::VarError::NotPresent) else {
        return (most > BUILT).then_some(most);
    };
    match text.trim().parse::<usize>() {
        Ok(n) if n == BUILT => None,
        Ok(n) if (BUILT + 1..=most).contains(&n) => Some(n),
        _ => {
            tracing::warn!(
                "recording threads: subrender workers={text} is not {BUILT} to {most}; the title keeps its {BUILT}"
            );
            None
        }
    }
}

pub fn recording_threads(blake3_hex: &str, base: usize) {
    let Some(s) = SeriesEmuCore::Title::Hooks::hooks(blake3_hex).and_then(|h| h.subrender) else {
        tracing::warn!(
            "hook: none for this build (recording threads); the title keeps its {BUILT}"
        );
        return;
    };

    let Some(threads) = asked((BUILT + s.added.len().min(SeriesEmuCore::Execution::MAX_ADDED)).min(8))
    else {
        return;
    };
    let added = &s.added[..threads - BUILT];
    let Some(tls) = SeriesEmuCore::Execution::title_tls_index() else {
        tracing::warn!(
            "recording threads: app TLS index is not known; the title keeps its {BUILT}"
        );
        return;
    };
    let highest = *s.added.iter().max().unwrap_or(&0);

    let moved: Vec<SeriesEmuCore::Execution::Moved> = s
        .tables
        .iter()
        .map(|t| SeriesEmuCore::Execution::Moved {
            rva: t.rva as u32,
            len: t.len as u32,
            room: room(t, highest) as u32,
            sites: t.sites,
            extra: t.extra,
            fields: t.fields,
        })
        .collect();
    // SAFETY: the table is for this exact image (its hash), mapped at

    let homes = match unsafe { SeriesEmuCore::Execution::move_data(base, &moved) } {
        Ok(homes) => homes,
        Err(e) => {
            tracing::warn!(
                "recording threads: app arrays not moved: {e}; the title keeps its {BUILT}"
            );
            return;
        }
    };
    let sites: u32 = s.tables.iter().map(|t| t.sites).sum();
    tracing::debug!(
        "hook: recording threads: {} arrays moved, {sites} instructions aimed at them",
        s.tables.len()
    );
    let live = LIVE.get_or_init(|| Live {
        table: s,
        base,
        homes,
        added,
    });
    for (i, t) in s.tables.iter().enumerate() {
        if t.fill == Fill::Ones {
            // SAFETY: elements of an array of ours.
            live.added_elements(i, |element, _| unsafe {
                std::ptr::write_bytes(element as *mut u8, 0xFF, t.stride)
            });
        }
    }

    match place(s, base, tls, threads) {
        Ok(replayed) => tracing::info!(
            "recording threads: {threads} (index bytes {added:?} for the added ones), {replayed} setters reach each; async compute off"
        ),
        Err(e) => tracing::warn!("recording threads: {e}; the title keeps its {BUILT}"),
    }
}
