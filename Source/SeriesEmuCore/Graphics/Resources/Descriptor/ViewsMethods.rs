use super::*;

use std::collections::btree_map::Entry as BTreeEntry;
use std::sync::atomic::{AtomicBool, Ordering};

#[inline]
pub(in crate::Graphics::Resources::Descriptor) fn normalize_placed_view_desc(
    unordered: bool,
    desc: &[u32; 16],
) -> [u32; 10] {
    const SRV_LIVE: [usize; 12] = [10, 9, 7, 9, 8, 10, 4, 6, 7, 7, 9, 6];
    const UAV_LIVE: [usize; 9] = [10, 9, 3, 5, 4, 6, 2, 4, 5];

    let mut w = [0u32; 10];
    let dim = desc[1] as usize;
    if !unordered {
        let live_end = SRV_LIVE.get(dim).copied().unwrap_or(10);
        w[..live_end].copy_from_slice(&desc[..live_end]);
        w[3] = 0;
    } else {
        let live_end = UAV_LIVE.get(dim).copied().unwrap_or(10);
        w[..live_end].copy_from_slice(&desc[..live_end]);
    }
    w
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor) fn shape_of(
    unordered: bool,
    resource: &[u32; 14],
    desc: &[u32; 16],
) -> (Shape, u64) {
    let key = crate::Graphics::Resource::placed_desc_key(resource);
    let words = normalize_placed_view_desc(unordered, desc);
    (
        (unordered, key, words),
        u64::from(desc[10]) | (u64::from(desc[11]) << 32),
    )
}

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor) fn placed_words(
    shape: u32,
    address: u64,
) -> [u32; 2] {
    kind_words(PLACED, (u64::from(shape) << PLACED_ADDRESS_BITS) | address)
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor) fn placed_of(
    i: u32,
    generation: u32,
) -> Option<View> {
    let payload = payload(i, generation);
    let bits = payload & ((1 << PLACED_ADDRESS_BITS) - 1);
    let address = if (generation >> KIND_SHIFT) == MIP {
        crate::Graphics::Mips::from_record(bits)
    } else {
        bits
    };
    let &(unordered, resource, words) = shape_at((payload >> PLACED_ADDRESS_BITS) as usize)?;
    let mut desc = [0u32; 16];
    desc[..10].copy_from_slice(&words);
    desc[10] = address as u32;
    desc[11] = (address >> 32) as u32;
    Some(View::Placed(unordered, resource, desc))
}

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor) fn mip_words(shape: u32, handle: u64) -> [u32; 2] {
    const _: () = assert!(crate::Graphics::Mips::RECORD_BITS == PLACED_ADDRESS_BITS);
    kind_words(
        MIP,
        (u64::from(shape) << PLACED_ADDRESS_BITS) | crate::Graphics::Mips::to_record(handle),
    )
}

impl Views {
    pub(in crate::Graphics::Resources::Descriptor) fn shape(
        &mut self,
        shape: Shape,
        h: u64,
    ) -> Option<u32> {
        let place = match shape_indexed(&shape, h) {
            Ok(n) => return Some(n),
            Err(place) => place,
        };
        if self.shapes >= SHAPES {
            return None;
        }
        let at = self.shapes;
        let page = SHAPE_PAGES[at >> SHAPE_PAGE.trailing_zeros()].get_or_init(|| {
            (0..SHAPE_PAGE)
                .map(|_| std::sync::OnceLock::new())
                .collect()
        });
        let _ = page[at & (SHAPE_PAGE - 1)].set(shape);
        self.shapes += 1;
        SHAPE_INDEX[place].store(at as u32 + 1, Ordering::Release);
        Some(at as u32)
    }

    pub(in crate::Graphics::Resources::Descriptor) fn entry(&mut self, view: View) -> [u32; 2] {
        match self.index.entry(view) {
            BTreeEntry::Occupied(occupied) => {
                let i = *occupied.get();
                [i, self.list[i as usize].1]
            }
            BTreeEntry::Vacant(vacant) => {
                let stored = vacant.key().clone();
                let resources = stored.resources();
                let (i, entry_gen) = match self.free.pop() {
                    Some(i) => {
                        let slot = &mut self.list[i as usize];
                        slot.0 = stored;
                        (i, slot.1)
                    }
                    None => {
                        let i = self.list.len() as u32;
                        self.list.push((stored, 1));
                        (i, 1)
                    }
                };
                for r in resources {
                    if r != 0 {
                        self.by_resource.entry(r).or_default().push(i);
                    }
                }
                vacant.insert(i);
                [i, entry_gen]
            }
        }
    }
}

#[inline]
fn placed_words_for(unordered: bool, resource: &[u32; 14], desc: &[u32; 16]) -> [u32; 2] {
    let (shape, address) = shape_of(unordered, resource, desc);
    if crate::Graphics::Mips::is_handle(address)
        && let Some(shape_id) = shape_number(shape)
    {
        return mip_words(shape_id, address);
    }
    if (address >> PLACED_ADDRESS_BITS) == 0
        && let Some(shape_id) = shape_number(shape)
    {
        return placed_words(shape_id, address);
    }
    let mut normalized = [0u32; 16];
    normalized[..10].copy_from_slice(&shape.2);
    normalized[10] = address as u32;
    normalized[11] = (address >> 32) as u32;
    VIEWS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry(View::Placed(shape.0, shape.1, normalized))
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor) fn words_for(view: View) -> [u32; 2] {
    match &view {
        View::Constant(address, size) => {
            if let Some(words) = constant_words(*address, *size) {
                return words;
            }
        }
        View::Placed(unordered, resource, desc) => {
            return placed_words_for(*unordered, resource, desc);
        }
        _ => {}
    }
    VIEWS.lock().unwrap_or_else(|e| e.into_inner()).entry(view)
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor) fn words_for_ref(view: &View) -> [u32; 2] {
    match view {
        View::Constant(address, size) => {
            if let Some(words) = constant_words(*address, *size) {
                return words;
            }
        }
        View::Placed(unordered, resource, desc) => {
            return placed_words_for(*unordered, resource, desc);
        }
        _ => {}
    }
    VIEWS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry(view.clone())
}

impl View {
    #[inline(always)]
    pub(in crate::Graphics::Resources::Descriptor) fn resources(&self) -> [usize; 2] {
        match *self {
            View::Shader(r, _) => [r, 0],
            View::Unordered(r, counter, _) => [r, counter],
            _ => [0, 0],
        }
    }

    #[inline]
    pub(in crate::Graphics::Resources::Descriptor) fn waiting_texture(&self) -> Option<usize> {
        match *self {
            View::Shader(r, _) | View::Unordered(r, _, _)
                if crate::Graphics::Resource::host_waits(r as This) =>
            {
                Some(r)
            }
            _ => None,
        }
    }
}

pub(in crate::Graphics::Resources::Descriptor) static WAITING: std::sync::Mutex<
    std::collections::BTreeMap<usize, Vec<u64>>,
> = std::sync::Mutex::new(std::collections::BTreeMap::new());

pub(in crate::Graphics::Resources::Descriptor) static MADE_LATE: std::sync::Mutex<Vec<usize>> =
    std::sync::Mutex::new(Vec::new());

pub(in crate::Graphics::Resources::Descriptor) static STATED_LATE: std::sync::Mutex<Vec<usize>> =
    std::sync::Mutex::new(Vec::new());

static HAS_WAITING: AtomicBool = AtomicBool::new(false);
static HAS_MADE_LATE: AtomicBool = AtomicBool::new(false);
static HAS_STATED_LATE: AtomicBool = AtomicBool::new(false);

pub(crate) fn stated_late(resource: usize) {
    let mut guard = STATED_LATE.lock().unwrap_or_else(|e| e.into_inner());
    guard.push(resource);
    HAS_STATED_LATE.store(true, Ordering::Release);
}

#[inline]
pub(crate) fn waits(resource: usize) -> bool {
    if !HAS_WAITING.load(Ordering::Acquire) {
        return false;
    }
    WAITING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&resource)
        .is_some_and(|slots| !slots.is_empty())
}

pub(crate) fn texture_made(resource: usize) {
    let mut guard = MADE_LATE.lock().unwrap_or_else(|e| e.into_inner());
    guard.push(resource);
    HAS_MADE_LATE.store(true, Ordering::Release);
}

pub(in crate::Graphics::Resources::Descriptor) fn wait_for(resource: usize, handle: u64) {
    const MOST: usize = 64;
    let many = {
        let mut waiting = WAITING.lock().unwrap_or_else(|e| e.into_inner());
        let slots = waiting.entry(resource).or_default();
        if !slots.contains(&handle) {
            slots.push(handle);
        }
        HAS_WAITING.store(true, Ordering::Release);
        slots.len() > MOST
    };
    if many {
        let _ = crate::Graphics::Resource::host_copy(resource as This);
    } else if !crate::Graphics::Resource::host_waits(resource as This) {
        texture_made(resource);
    }
}

#[inline]
pub(crate) fn make_waiting() {
    if !HAS_STATED_LATE.load(Ordering::Acquire) && !HAS_MADE_LATE.load(Ordering::Acquire) {
        return;
    }
    make_waiting_slow();
}

#[cold]
#[inline(never)]
fn make_waiting_slow() {
    if HAS_STATED_LATE.load(Ordering::Acquire) {
        let stated = {
            let mut guard = STATED_LATE.lock().unwrap_or_else(|e| e.into_inner());
            HAS_STATED_LATE.store(false, Ordering::Release);
            std::mem::take(&mut *guard)
        };
        for resource in stated {
            crate::Graphics::Resource::host_copy_stated(resource as This);
        }
    }
    if HAS_MADE_LATE.load(Ordering::Acquire) {
        let made = {
            let mut guard = MADE_LATE.lock().unwrap_or_else(|e| e.into_inner());
            HAS_MADE_LATE.store(false, Ordering::Release);
            std::mem::take(&mut *guard)
        };
        if made.is_empty() || !HAS_WAITING.load(Ordering::Acquire) {
            return;
        }
        let batches: Vec<(usize, Vec<u64>)> = {
            let mut waiting = WAITING.lock().unwrap_or_else(|e| e.into_inner());
            let mut out = Vec::with_capacity(made.len());
            for resource in made {
                if let Some(handles) = waiting.remove(&resource) {
                    out.push((resource, handles));
                }
            }
            if waiting.is_empty() {
                HAS_WAITING.store(false, Ordering::Release);
            }
            out
        };
        for (resource, handles) in batches {
            for handle in handles {
                let Some((heap, index)) = shader_slot(handle) else {
                    continue;
                };
                let same = match view(handle) {
                    Some(View::Shader(r, _) | View::Unordered(r, _, _)) => r == resource,
                    _ => false,
                };
                if same && let Some(Some(host)) = heap.host.get() {
                    host.mirror(index, handle, true);
                }
            }
        }
    }
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor) fn record(handle: u64, view: View) {
    if write_record(handle, view) {
        mirror(handle, Host::By::Write);
    }
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor) fn write_record(handle: u64, view: View) -> bool {
    if handle == 0 {
        return false;
    }
    let carried = (!matches!(view, View::Sampler(_) | View::ConsoleSampler(_))).then_some([0; 5]);
    let [i, generation] = words_for(view);
    write_words(handle, i, generation, carried);
    true
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor) fn write_words(
    handle: u64,
    i: u32,
    generation: u32,
    carried: Option<[u32; 5]>,
) {
    let _writing = writing(handle);
    match carried {
        Some([a, b, c, d, e]) => {
            // SAFETY: `handle` addresses a 32-byte view descriptor slot.
            unsafe {
                (handle as *mut [u32; 8]).write_unaligned([VIEW_TAG, i, generation, a, b, c, d, e]);
            }
        }
        // SAFETY: `handle` addresses a descriptor slot of at least 16 bytes.
        None => unsafe {
            (handle as *mut [u32; 3]).write_unaligned([VIEW_TAG, i, generation]);
        },
    }
}

#[repr(align(128))]
pub(in crate::Graphics::Resources::Descriptor) struct Stripe(
    pub(in crate::Graphics::Resources::Descriptor) std::sync::atomic::AtomicU64,
);

pub(in crate::Graphics::Resources::Descriptor) const STRIPES: usize = 64;

pub(in crate::Graphics::Resources::Descriptor) static STRIPE: [Stripe; STRIPES] =
    [const { Stripe(std::sync::atomic::AtomicU64::new(0)) }; STRIPES];

pub(in crate::Graphics::Resources::Descriptor) const STRIPE_DONE: u64 = 1 << 16;

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor) fn stripe(
    handle: u64,
) -> &'static std::sync::atomic::AtomicU64 {
    const _: () = assert!(STRIPES.is_power_of_two());
    &STRIPE[((handle >> 5) as usize) & (STRIPES - 1)].0
}

pub(crate) struct Writing(
    pub(in crate::Graphics::Resources::Descriptor) &'static std::sync::atomic::AtomicU64,
);

impl Drop for Writing {
    #[inline(always)]
    fn drop(&mut self) {
        self.0.fetch_add(STRIPE_DONE - 1, Ordering::Release);
    }
}

#[inline(always)]
pub(crate) fn writing(handle: u64) -> Writing {
    let s = stripe(handle);
    s.fetch_add(1, Ordering::Relaxed);
    std::sync::atomic::fence(Ordering::Release);
    Writing(s)
}

#[inline]
pub(crate) fn read_record<const N: usize>(handle: u64) -> [u32; N] {
    let s = stripe(handle);
    loop {
        let before = s.load(Ordering::Acquire);
        if (before & (STRIPE_DONE - 1)) == 0 {
            let words = read_words::<N>(handle);
            std::sync::atomic::fence(Ordering::Acquire);
            if s.load(Ordering::Relaxed) == before {
                return words;
            }
        }
        std::hint::spin_loop();
    }
}

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor) fn read_words<const N: usize>(
    handle: u64,
) -> [u32; N] {
    #[cfg(target_arch = "x86_64")]
    if (handle & 15) == 0 {
        let mut words = [0; N];
        for (k, part) in words.chunks_mut(4).enumerate() {
            // SAFETY: 16-byte aligned volatile SIMD load inside a valid descriptor slot (>= 16 bytes).
            let four: [u32; 4] = unsafe {
                std::mem::transmute(
                    ((handle + ((k as u64) << 4)) as *const core::arch::x86_64::__m128i)
                        .read_volatile(),
                )
            };
            part.copy_from_slice(&four[..part.len()]);
        }
        return words;
    }
    // SAFETY: `handle` addresses a valid descriptor slot.
    unsafe { (handle as *const [u32; N]).read_unaligned() }
}

pub(in crate::Graphics::Resources::Descriptor) static ENDED: std::sync::Mutex<
    std::collections::VecDeque<(u64, u32)>,
> = std::sync::Mutex::new(std::collections::VecDeque::new());

pub(in crate::Graphics::Resources::Descriptor) static ENDED_COUNT: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

pub(in crate::Graphics::Resources::Descriptor) const ENDED_LOG: usize = 1 << 14;

#[inline(always)]
pub(crate) fn ended_count() -> u64 {
    ENDED_COUNT.load(Ordering::SeqCst)
}

pub(crate) fn ended_in_into(after: u64, upto: u64, out: &mut Vec<u32>) -> bool {
    out.clear();
    if upto <= after {
        return true;
    }
    let log = ENDED.lock().unwrap_or_else(|e| e.into_inner());
    if log.front().is_none_or(|e| e.0 > after + 1) {
        return false;
    }
    let cap = (upto - after).min(log.len() as u64) as usize;
    out.reserve(cap);
    for &(seq, entry) in log.iter().rev() {
        if seq > upto {
            continue;
        }
        if seq <= after {
            break;
        }
        out.push(entry);
    }
    true
}

#[allow(dead_code)]
pub(crate) fn ended_in(after: u64, upto: u64) -> Option<Vec<u32>> {
    let mut out = Vec::new();
    ended_in_into(after, upto, &mut out).then_some(out)
}

#[inline]
pub(crate) fn entry_at(handle: u64) -> Option<u32> {
    if handle == 0 {
        return None;
    }
    let [tag, i, generation] = read_record::<3>(handle);
    (tag == VIEW_TAG && (generation >> KIND_SHIFT) == 0).then_some(i)
}

pub(crate) fn forget(resource: usize) {
    if HAS_WAITING.load(Ordering::Acquire) {
        let mut waiting = WAITING.lock().unwrap_or_else(|e| e.into_inner());
        waiting.remove(&resource);
        if waiting.is_empty() {
            HAS_WAITING.store(false, Ordering::Release);
        }
    }

    let mut stack_retired = [(0u32, 0u32); 16];
    let mut stack_len = 0usize;
    let mut heap_retired: Vec<(u32, u32)> = Vec::new();
    {
        let mut views = VIEWS.lock().unwrap_or_else(|e| e.into_inner());
        // One borrow of the guard, so the fields below borrow apart.
        let views = &mut *views;
        let Some(entries) = views.by_resource.remove(&resource) else {
            return;
        };
        if entries.is_empty() {
            return;
        }

        for i in entries {
            let (view_ref, current_gen) = &views.list[i as usize];
            if !view_ref.resources().contains(&resource) || views.index.get(view_ref) != Some(&i) {
                continue;
            }
            let entry_gen = *current_gen;
            views.index.remove(view_ref);
            views.list[i as usize].1 = ((entry_gen + 1) & GENERATIONS).max(1);
            views.free.push(i);

            if heap_retired.is_empty() && stack_len < stack_retired.len() {
                stack_retired[stack_len] = (i, entry_gen);
                stack_len += 1;
            } else {
                if heap_retired.is_empty() {
                    heap_retired.reserve(stack_len * 2);
                    heap_retired.extend_from_slice(&stack_retired[..stack_len]);
                }
                heap_retired.push((i, entry_gen));
            }
        }
    }

    let retired: &[(u32, u32)] = if heap_retired.is_empty() {
        &stack_retired[..stack_len]
    } else {
        &heap_retired
    };
    if retired.is_empty() {
        return;
    }

    {
        let mut ended = ENDED.lock().unwrap_or_else(|e| e.into_inner());
        let count = retired.len();
        let overflow = ended.len().saturating_add(count).saturating_sub(ENDED_LOG);
        if overflow > 0 {
            let dropped = overflow.min(ended.len());
            ended.drain(..dropped);
        }
        let base = ENDED_COUNT.fetch_add(count as u64, Ordering::SeqCst);
        let skip = count.saturating_sub(ENDED_LOG);
        for (offset, &(i, _)) in retired[skip..].iter().enumerate() {
            ended.push_back((base + 1 + (skip + offset) as u64, i));
        }
    }

    for &(i, entry_gen) in retired {
        Stage::forgot(i, entry_gen);
    }
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor) fn view_at(i: u32, generation: u32) -> Option<View> {
    match generation >> KIND_SHIFT {
        0 => {
            let views = VIEWS.lock().unwrap_or_else(|e| e.into_inner());
            let (view, current) = views.list.get(i as usize)?;
            (*current == generation).then(|| view.clone())
        }
        CONSTANT => Some(constant_of(i, generation)),
        PLACED | MIP => placed_of(i, generation),
        _ => None,
    }
}

#[inline]
pub(crate) fn view(handle: u64) -> Option<View> {
    if handle == 0 {
        return None;
    }
    let [tag, i, generation] = read_record::<3>(handle);
    if tag != VIEW_TAG {
        return None;
    }
    view_at(i, generation)
}

#[inline(always)]
pub(crate) fn placed_address(i: u32, generation: u32) -> Option<u64> {
    ((generation >> KIND_SHIFT) == PLACED)
        .then(|| payload(i, generation) & ((1 << PLACED_ADDRESS_BITS) - 1))
}

#[derive(Clone, Copy)]
pub(crate) struct Record {
    pub(crate) i: u32,
    pub(crate) generation: u32,
    pub(crate) carried: [u32; 5],
}

/// Reads an entire 32-byte descriptor slot in one striped pass, returning both raw
/// comparison qwords and the parsed non-constant `Record`.
#[inline]
pub(crate) fn staged_record_words(handle: u64) -> ([u64; 4], Option<Record>) {
    let [tag, i, generation, a, b, c, d, e] = read_record::<8>(handle);
    let words = [
        u64::from(tag) | (u64::from(i) << 32),
        u64::from(generation) | (u64::from(a) << 32),
        u64::from(b) | (u64::from(c) << 32),
        u64::from(d) | (u64::from(e) << 32),
    ];
    let record = (tag == VIEW_TAG && (generation >> KIND_SHIFT) != CONSTANT).then_some(Record {
        i,
        generation,
        carried: [a, b, c, d, e],
    });
    (words, record)
}

#[inline]
pub(crate) fn staged_record(handle: u64) -> Option<Record> {
    let [tag, i, generation, a, b, c, d, e] = read_record::<8>(handle);
    (tag == VIEW_TAG && (generation >> KIND_SHIFT) != CONSTANT).then_some(Record {
        i,
        generation,
        carried: [a, b, c, d, e],
    })
}

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor) fn words<const N: usize>(
    desc: *const [u32; N],
) -> Option<[u32; N]> {
    // SAFETY: caller provides a valid descriptor description pointer or null.
    (!desc.is_null()).then(|| unsafe { desc.read_unaligned() })
}

pub(crate) extern "system" fn create_cbv(_: This, desc: *const [u32; 4], handle: u64) {
    let _zone = crate::Profiling::zone_fine!("views: the title creates a view");
    let view = match words(desc) {
        Some([lo, hi, size, _]) => {
            let address = u64::from(lo) | (u64::from(hi) << 32);
            View::Constant(address, size)
        }
        None => View::Constant(0, 0),
    };
    record(handle, view);
}

pub(crate) extern "system" fn create_srv(
    _: This,
    resource: This,
    desc: *const [u32; 10],
    handle: u64,
) {
    let _zone = crate::Profiling::zone_fine!("views: the title creates a view");
    record(handle, View::Shader(resource as usize, words(desc)));
}

pub(crate) extern "system" fn create_uav(
    _: This,
    resource: This,
    counter: This,
    desc: *const [u32; 10],
    handle: u64,
) {
    let _zone = crate::Profiling::zone_fine!("views: the title creates a view");
    let view = View::Unordered(resource as usize, counter as usize, words(desc));
    record(handle, view);
}

pub(crate) extern "system" fn create_placed_srv(
    _: This,
    resource: *const [u32; 14],
    desc: *const [u32; 16],
    handle: u64,
) {
    let _zone = crate::Profiling::zone_fine!("views: the title creates a view");
    if let (Some(resource), Some(desc)) = (words(resource), words(desc)) {
        if crate::Graphics::Mips::is_handle(u64::from(desc[10]) | (u64::from(desc[11]) << 32)) {
            crate::Graphics::Mips::view_of(&resource, &desc, handle, true);
            return;
        }
        let view = View::Placed(false, resource, desc);

        if crate::Graphics::TextureEvents::takes(&view) {
            crate::Graphics::TextureEvents::placed(&view);
            if handle != 0 {
                event_record(handle, view);
            }
            return;
        }
        crate::Graphics::TextureEvents::left(&view);
        placed_record(handle, view);
    }
}
