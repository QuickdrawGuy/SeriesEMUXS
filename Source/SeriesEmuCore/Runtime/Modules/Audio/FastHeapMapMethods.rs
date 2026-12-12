use super::*;

pub(in crate::Runtime::Modules::Audio) const E_FAIL: HRESULT = 0x8000_4005_u32 as i32;

pub(in crate::Runtime::Modules::Audio) const E_OUTOFMEMORY: HRESULT = 0x8007_000E_u32 as i32;

pub(in crate::Runtime::Modules::Audio) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub(in crate::Runtime::Modules::Audio) struct Block {
    pub(in crate::Runtime::Modules::Audio) size: usize,
    pub(in crate::Runtime::Modules::Audio) apu: u32,
    pub(in crate::Runtime::Modules::Audio) layout: Layout,

    pub(in crate::Runtime::Modules::Audio) non_cached: bool,
}

pub(in crate::Runtime::Modules::Audio) struct Heap {
    pub(in crate::Runtime::Modules::Audio) blocks: BTreeMap<usize, Block>,

    pub(in crate::Runtime::Modules::Audio) by_apu: BTreeMap<u32, usize>,

    pub(in crate::Runtime::Modules::Audio) free: BTreeMap<u32, u32>,

    pub(in crate::Runtime::Modules::Audio) created: bool,

    pub(in crate::Runtime::Modules::Audio) sizes: [u32; 2],
}

pub(in crate::Runtime::Modules::Audio) static HEAP: Mutex<Heap> = Mutex::new(Heap {
    blocks: BTreeMap::new(),
    by_apu: BTreeMap::new(),
    free: BTreeMap::new(),
    created: false,
    sizes: [0; 2],
});

pub(in crate::Runtime::Modules::Audio) struct FastHeapMap {
    pub(in crate::Runtime::Modules::Audio) by_host: Vec<(usize, usize, u32)>,

    pub(in crate::Runtime::Modules::Audio) by_apu: Vec<(u32, usize, usize)>,
}

impl FastHeapMap {
    pub(in crate::Runtime::Modules::Audio) const EMPTY: Self = Self {
        by_host: Vec::new(),
        by_apu: Vec::new(),
    };

    pub(in crate::Runtime::Modules::Audio) fn insert(&mut self, host: usize, size: usize, apu: u32) {
        let idx = self.by_host.partition_point(|&(h, _, _)| h < host);
        self.by_host.insert(idx, (host, size, apu));
        let idx = self.by_apu.partition_point(|&(a, _, _)| a < apu);
        self.by_apu.insert(idx, (apu, size, host));
    }

    pub(in crate::Runtime::Modules::Audio) fn remove(&mut self, host: usize, apu: u32) {
        if let Ok(idx) = self.by_host.binary_search_by_key(&host, |&(h, _, _)| h) {
            self.by_host.remove(idx);
        }
        if let Ok(idx) = self.by_apu.binary_search_by_key(&apu, |&(a, _, _)| a) {
            self.by_apu.remove(idx);
        }
    }

    #[inline]
    pub(in crate::Runtime::Modules::Audio) fn map(&self, ptr: usize) -> u32 {
        let idx = self.by_host.partition_point(|&(h, _, _)| h <= ptr);
        if idx == 0 {
            return 0;
        }
        let (start, size, apu) = self.by_host[idx - 1];
        if ptr < start + size.max(1) {
            apu + (ptr - start) as u32
        } else {
            0
        }
    }

    #[inline]
    pub(in crate::Runtime::Modules::Audio) fn unmap(&self, apu: u32) -> Option<*mut u8> {
        let idx = self.by_apu.partition_point(|&(a, _, _)| a <= apu);
        if idx == 0 {
            return None;
        }
        let (start, size, host) = self.by_apu[idx - 1];
        (apu < start.saturating_add(size.max(1) as u32))
            .then(|| (host + (apu - start) as usize) as *mut u8)
    }

    #[inline]
    pub(in crate::Runtime::Modules::Audio) fn bytes<'a>(&self, apu: u32, len: usize) -> Option<&'a mut [u8]> {
        let idx = self.by_apu.partition_point(|&(a, _, _)| a <= apu);
        if idx == 0 {
            return None;
        }
        let (start, size, host) = self.by_apu[idx - 1];
        let offset = (apu - start) as usize;
        offset
            .checked_add(len)
            .is_some_and(|end| end <= size)
            // SAFETY: inside a live heap block, which the title and the audio
            .then(|| unsafe { std::slice::from_raw_parts_mut((host + offset) as *mut u8, len) })
    }
}

pub(in crate::Runtime::Modules::Audio) static FAST_HEAP: RwLock<FastHeapMap> = RwLock::new(FastHeapMap::EMPTY);

pub(in crate::Runtime::Modules::Audio) const APU_BASE: u32 = 0x0001_0000;

impl Heap {
    pub(in crate::Runtime::Modules::Audio) fn take(&mut self, size: u32, align: u32) -> Option<u32> {
        if self.free.is_empty() && !self.created {
            self.free.insert(APU_BASE, u32::MAX);
        }
        self.created = true;
        let (start, end, apu) = self.free.iter().find_map(|(&start, &end)| {
            let apu = start.checked_next_multiple_of(align)?;
            (apu.checked_add(size)? <= end).then_some((start, end, apu))
        })?;
        self.free.remove(&start);
        if start < apu {
            self.free.insert(start, apu);
        }
        if apu + size < end {
            self.free.insert(apu + size, end);
        }
        Some(apu)
    }

    pub(in crate::Runtime::Modules::Audio) fn give_back(&mut self, mut start: u32, mut end: u32) {
        if let Some((&before, &before_end)) = self.free.range(..start).next_back()
            && before_end == start
        {
            self.free.remove(&before);
            start = before;
        }
        if let Some(after_end) = self.free.remove(&end) {
            end = after_end;
        }
        self.free.insert(start, end);
    }
}

#[derive(Debug)]
pub(in crate::Runtime::Modules::Audio) enum HeapRefusal {
    NoDeviceRange { size: usize, align: usize },

    HostAllocator { len_bytes: usize },
}

impl HeapRefusal {
    pub(in crate::Runtime::Modules::Audio) fn report(&self) {
        match *self {
            Self::NoDeviceRange { size, align } => tracing::warn!(
                size,
                align,
                "no free APU device-address range fits the request"
            ),
            Self::HostAllocator { len_bytes } => {
                tracing::warn!(len_bytes, "host allocator refused APU heap allocation")
            }
        }
    }
}

pub(in crate::Runtime::Modules::Audio) fn heap_alloc(size: usize, align: usize, non_cached: bool) -> Result<(*mut u8, u32), HeapRefusal> {
    let mut heap = lock(&HEAP);
    let fit = Layout::from_size_align(size.max(1), align.max(16))
        .ok()
        .and_then(|layout| {
            let apu = heap.take(u32::try_from(layout.size()).ok()?, align as u32)?;
            Some((layout, apu))
        });
    let Some((layout, apu)) = fit else {
        return Err(HeapRefusal::NoDeviceRange { size, align });
    };
    // SAFETY: non-zero size.
    let ptr = unsafe { std::alloc::alloc_zeroed(layout) };
    if ptr.is_null() {
        heap.give_back(apu, apu + layout.size() as u32);
        return Err(HeapRefusal::HostAllocator {
            len_bytes: layout.size(),
        });
    }
    heap.blocks.insert(
        ptr as usize,
        Block {
            size,
            apu,
            layout,
            non_cached,
        },
    );
    heap.by_apu.insert(apu, ptr as usize);
    FAST_HEAP
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .insert(ptr as usize, size, apu);

    if size >= 32 << 20 {
        tracing::info!(mb = size >> 20, at = ?ptr, "audio memory for the title from our allocator");
    }
    Ok((ptr, apu))
}

pub(in crate::Runtime::Modules::Audio) fn heap_free(ptr: *mut u8) {
    let mut heap = lock(&HEAP);
    let Some(block) = heap.blocks.remove(&(ptr as usize)) else {
        return;
    };
    heap.by_apu.remove(&block.apu);
    FAST_HEAP
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .remove(ptr as usize, block.apu);
    heap.give_back(block.apu, block.apu + block.layout.size() as u32);
    drop(heap);
    // SAFETY: allocated by `heap_alloc` with this layout.
    unsafe { std::alloc::dealloc(ptr, block.layout) };
}

pub extern "system" fn ApuCreateHeap(cached: u32, non_cached: u32) -> HRESULT {
    const ALREADY_ALLOCATED: HRESULT = 0x8ACA_0001_u32 as i32;
    if cached == 0 {
        return E_INVALIDARG;
    }
    let mut heap = lock(&HEAP);
    if heap.created {
        return ALREADY_ALLOCATED;
    }
    heap.created = true;
    heap.sizes = [cached, non_cached];
    heap.free.insert(APU_BASE, u32::MAX);
    S_OK
}

pub extern "system" fn ApuMapApuAddress(apu: u32) -> *mut c_void {
    heap_unmap(apu).map_or(std::ptr::null_mut(), |p| p.cast())
}

pub(in crate::Runtime::Modules::Audio) fn heap_map(ptr: usize) -> u32 {
    FAST_HEAP.read().unwrap_or_else(|e| e.into_inner()).map(ptr)
}

pub(in crate::Runtime::Modules::Audio) fn heap_unmap(apu: u32) -> Option<*mut u8> {
    FAST_HEAP
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .unmap(apu)
}

pub(in crate::Runtime::Modules::Audio) fn heap_bytes<'a>(apu: u32, len: usize) -> Option<&'a mut [u8]> {
    FAST_HEAP
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .bytes(apu, len)
}

pub extern "system" fn ApuAlloc(
    out: *mut *mut c_void,
    apu: *mut u32,
    size: u32,
    align: u32,
    flags: u32,
) -> HRESULT {
    if out.is_null() || size == 0 || align < 4 || !align.is_power_of_two() {
        return E_INVALIDARG;
    }
    const NON_CACHED: u32 = 2;
    let (ptr, address) = match heap_alloc(size as usize, align as usize, flags & NON_CACHED != 0) {
        Ok(block) => block,
        Err(refusal) => {
            refusal.report();
            return E_OUTOFMEMORY;
        }
    };
    // SAFETY: checked non-null; optional out parameter checked below.
    unsafe {
        out.write(ptr.cast());
        if !apu.is_null() {
            apu.write(address);
        }
    }
    S_OK
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ApuHeapState {
    pub bytes_free: u32,
    pub bytes_allocated: u32,
    pub bytes_lost: u32,
    pub largest_free_block: u32,
    pub allocations: u32,
}

pub extern "system" fn ApuHeapGetState(state: *mut ApuHeapState, flags: u32) -> HRESULT {
    const NOT_ALLOCATED: HRESULT = 0x8ACA_0002_u32 as i32;
    let non_cached = match flags {
        1 => false,
        2 => true,
        _ => return E_INVALIDARG,
    };
    if state.is_null() {
        return E_INVALIDARG;
    }
    let heap = lock(&HEAP);
    if !heap.created {
        return NOT_ALLOCATED;
    }
    let mut s = ApuHeapState::default();
    let mut used = 0u64;
    for block in heap.blocks.values().filter(|b| b.non_cached == non_cached) {
        s.allocations += 1;
        s.bytes_allocated = s.bytes_allocated.saturating_add(block.size as u32);
        s.bytes_lost = s
            .bytes_lost
            .saturating_add((block.layout.size() - block.size) as u32);
        used += block.layout.size() as u64;
    }
    s.bytes_free = u64::from(heap.sizes[usize::from(non_cached)]).saturating_sub(used) as u32;
    s.largest_free_block = s.bytes_free;
    // SAFETY: checked non-null.
    unsafe { state.write(s) };
    S_OK
}

pub extern "system" fn ApuFree(ptr: *mut c_void) {
    heap_free(ptr.cast());
}

pub extern "system" fn ApuMapVirtualAddress(ptr: *const c_void) -> u32 {
    heap_map(ptr as usize)
}

pub extern "system" fn ApuIsVirtualAddressValid(ptr: *const c_void, align: u32) -> bool {
    let apu = heap_map(ptr as usize);
    apu != 0 && (align == 0 || apu.is_multiple_of(align))
}

#[repr(C, packed)]
pub struct ShapeContexts {
    pub(in crate::Runtime::Modules::Audio) counts: [u32; 6],
    pub(in crate::Runtime::Modules::Audio) arrays: [*mut c_void; 6],
    pub(in crate::Runtime::Modules::Audio) apu: [u32; 6],
}

pub(in crate::Runtime::Modules::Audio) const CONTEXT_BYTES: [usize; 6] = [32, 256, 256, 16, 64, 256];

pub(in crate::Runtime::Modules::Audio) static CONTEXTS: Mutex<Option<[usize; 6]>> = Mutex::new(None);

pub extern "system" fn AcpHalAllocateShapeContexts(contexts: *mut ShapeContexts) -> HRESULT {
    if contexts.is_null() {
        return E_INVALIDARG;
    }
    let mut allocated = lock(&CONTEXTS);
    if allocated.is_some() {
        return E_FAIL;
    }
    // SAFETY: the title passes its request; packed fields are copied out.
    let counts = unsafe { std::ptr::addr_of!((*contexts).counts).read_unaligned() };
    let mut arrays: [*mut c_void; 6] = [std::ptr::null_mut(); 6];
    let mut addresses = [0u32; 6];
    for i in 0..6 {
        if counts[i] == 0 {
            continue;
        }
        let (ptr, apu) = match heap_alloc(counts[i] as usize * CONTEXT_BYTES[i], 256, false) {
            Ok(block) => block,
            Err(refusal) => {
                arrays.iter().for_each(|&p| heap_free(p.cast()));
                drop(allocated);
                refusal.report();
                return E_OUTOFMEMORY;
            }
        };
        (arrays[i], addresses[i]) = (ptr.cast(), apu);
    }
    // SAFETY: as above.
    unsafe {
        std::ptr::addr_of_mut!((*contexts).arrays).write_unaligned(arrays);
        std::ptr::addr_of_mut!((*contexts).apu).write_unaligned(addresses);
    }
    *allocated = Some(arrays.map(|p| p as usize));
    let mut xma = XMA.write().unwrap_or_else(|e| e.into_inner());
    xma.array = arrays[4] as usize;
    let count = counts[4] as usize;
    xma.voices = (0..count).map(|_| Mutex::new(None)).collect();
    xma.active_mask = (0..count.div_ceil(64)).map(|_| AtomicU64::new(0)).collect();
    drop(xma);

    let mut spare = lock(&BUFFERS);
    spare.reserve(count);
    while spare.len() < count {
        spare.push((
            VecDeque::with_capacity(2 * VOICE_SAMPLES),
            Vec::with_capacity(VOICE_FRAME_BYTES),
        ));
    }
    S_OK
}

pub extern "system" fn AcpHalReleaseShapeContexts() -> HRESULT {
    match lock(&CONTEXTS).take() {
        Some(arrays) => {
            *XMA.write().unwrap_or_else(|e| e.into_inner()) = Xma::EMPTY;
            arrays.iter().for_each(|&p| heap_free(p as *mut u8));
            S_OK
        }
        None => E_FAIL,
    }
}

pub(in crate::Runtime::Modules::Audio) const ENABLE_XMA: u32 = 5;

pub(in crate::Runtime::Modules::Audio) const ENABLE_XMAS: u32 = 6;

pub(in crate::Runtime::Modules::Audio) const DISABLE_XMA: u32 = 7;

pub(in crate::Runtime::Modules::Audio) const DISABLE_XMAS: u32 = 8;

pub(in crate::Runtime::Modules::Audio) const ADVANCE_XMA_READ: u32 = 18;

pub(in crate::Runtime::Modules::Audio) const BLOCK_BYTES: usize = 256;

pub(in crate::Runtime::Modules::Audio) const SAMPLES_PER_BLOCK: usize = BLOCK_BYTES / 2;

pub(in crate::Runtime::Modules::Audio) const INPUT_INVALID: u32 = 4;

pub(in crate::Runtime::Modules::Audio) const CARRY_TAG: [u8; 4] = *b"VXO1";

pub(in crate::Runtime::Modules::Audio) const CARRY_HEADER: usize = 10;

pub(in crate::Runtime::Modules::Audio) fn carry_bytes(channels: usize) -> usize {
    CARRY_HEADER + XmaCodec::FRAME_SAMPLES / 2 * channels * 2
}

pub(in crate::Runtime::Modules::Audio) fn save_carry(context: Context, decoder: &XmaCodec::Decoder) -> bool {
    let address = context.get(8);
    let channels = decoder.channels();
    if address == 0 {
        return false;
    }
    let Some(out) = heap_bytes(address, carry_bytes(channels)) else {
        return false;
    };
    let carry = decoder.carry();
    out[..4].copy_from_slice(&CARRY_TAG);
    out[4] = channels as u8;
    out[5] = 0;
    out[6..8].copy_from_slice(&carry.block_len[0].to_le_bytes());
    out[8..10].copy_from_slice(&carry.block_len[1].to_le_bytes());
    for (pair, s) in out[CARRY_HEADER..]
        .as_chunks_mut::<2>()
        .0
        .iter_mut()
        .zip(&carry.samples)
    {
        pair.copy_from_slice(&s.to_le_bytes());
    }
    true
}

pub(in crate::Runtime::Modules::Audio) fn resume_carry(context: Context, channels: usize, rate: u32) -> Option<XmaCodec::Decoder> {
    let address = context.get(8);
    if address == 0 {
        return None;
    }
    let bytes = heap_bytes(address, carry_bytes(channels))?;
    if bytes[..4] != CARRY_TAG || usize::from(bytes[4]) != channels {
        return None;
    }
    let carry = XmaCodec::Carry {
        block_len: [
            u16::from_le_bytes([bytes[6], bytes[7]]),
            u16::from_le_bytes([bytes[8], bytes[9]]),
        ],
        samples: bytes[CARRY_HEADER..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| i16::from_le_bytes(*p))
            .collect(),
    };
    bytes[..4].fill(0);
    let mut decoder = XmaCodec::Decoder::new(channels, rate);
    decoder.resume(&carry).then_some(decoder)
}

pub(in crate::Runtime::Modules::Audio) fn rate(context: Context) -> u32 {
    const RATES: [u32; 4] = [24_000, 32_000, 44_100, 48_000];
    RATES[context.field(1, 27, 2) as usize]
}

pub(in crate::Runtime::Modules::Audio) struct Voice {
    pub(in crate::Runtime::Modules::Audio) decoder: Option<XmaCodec::Decoder>,

    pub(in crate::Runtime::Modules::Audio) pcm: VecDeque<i16>,

    pub(in crate::Runtime::Modules::Audio) frame_buf: Vec<u8>,

    pub(in crate::Runtime::Modules::Audio) skip: usize,
    pub(in crate::Runtime::Modules::Audio) ended: bool,
    pub(in crate::Runtime::Modules::Audio) trace: Trace,
}

pub(in crate::Runtime::Modules::Audio) struct Trace {
    pub(in crate::Runtime::Modules::Audio) since: Instant,

    pub(in crate::Runtime::Modules::Audio) produced: usize,

    pub(in crate::Runtime::Modules::Audio) taken: usize,
    pub(in crate::Runtime::Modules::Audio) takes: u32,
    pub(in crate::Runtime::Modules::Audio) partial_takes: u32,
    pub(in crate::Runtime::Modules::Audio) frames: u32,
    pub(in crate::Runtime::Modules::Audio) bad_frames: u32,

    pub(in crate::Runtime::Modules::Audio) peak: i16,

    pub(in crate::Runtime::Modules::Audio) ended_ms: Option<u128>,
}

pub(in crate::Runtime::Modules::Audio) struct Xma {
    pub(in crate::Runtime::Modules::Audio) array: usize,

    pub(in crate::Runtime::Modules::Audio) voices: Vec<Mutex<Option<Voice>>>,

    pub(in crate::Runtime::Modules::Audio) active_mask: Vec<AtomicU64>,
}

impl Xma {
    pub(in crate::Runtime::Modules::Audio) const EMPTY: Xma = Xma {
        array: 0,
        voices: Vec::new(),
        active_mask: Vec::new(),
    };

    #[inline]
    pub(in crate::Runtime::Modules::Audio) fn set_active(&self, index: usize, active: bool) {
        if let Some(word) = self.active_mask.get(index >> 6) {
            let bit = 1u64 << (index & 63);
            if active {
                word.fetch_or(bit, Ordering::Release);
            } else {
                word.fetch_and(!bit, Ordering::Release);
            }
        }
    }

    #[inline]
    pub(in crate::Runtime::Modules::Audio) fn any_active(&self) -> bool {
        self.active_mask
            .iter()
            .any(|w| w.load(Ordering::Acquire) != 0)
    }
}
