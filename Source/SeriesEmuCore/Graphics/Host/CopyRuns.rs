use super::*;

#[inline(always)]
pub(crate) const fn pc_state(state: u32) -> u32 {
    state & 0x01ff_ffff
}

#[inline(always)]
pub(crate) const fn texture_state(state: u32) -> u32 {
    const BUFFER_ONLY: u32 = 0x1 | 0x2 | 0x100 | 0x200;
    pc_state(state) & !BUFFER_ONLY
}

pub(in crate::Graphics::Host) const TARGET_SLOTS: u32 = D3D12_SIMULTANEOUS_RENDER_TARGET_COUNT;

pub(in crate::Graphics::Host) struct TargetViews {
    pub(in crate::Graphics::Host) rtvs: ID3D12DescriptorHeap,
    pub(in crate::Graphics::Host) dsvs: ID3D12DescriptorHeap,
}

pub(crate) struct Host {
    pub(crate) device: ID3D12Device,
    pub(in crate::Graphics::Host) queues: [ID3D12CommandQueue; 2],
    pub(in crate::Graphics::Host) fences: [ID3D12Fence; 2],
    pub(in crate::Graphics::Host) submitted: Mutex<[u64; 2]>,
    pub(in crate::Graphics::Host) signalled: [std::sync::atomic::AtomicU64; 2],
    pub(in crate::Graphics::Host) waited: Mutex<[u64; 2]>,
    pub(in crate::Graphics::Host) ordered: [std::sync::atomic::AtomicU64; 2],
    pub(in crate::Graphics::Host) sends_made: std::sync::atomic::AtomicBool,
    pub(in crate::Graphics::Host) sends_at: std::sync::atomic::AtomicU64,
    pub(in crate::Graphics::Host) copy_queue: ID3D12CommandQueue,
    pub(in crate::Graphics::Host) copy_fence: ID3D12Fence,
    pub(in crate::Graphics::Host) copy_sent: std::sync::atomic::AtomicU64,
    pub(in crate::Graphics::Host) copy_waited: Mutex<[u64; 2]>,
    pub(in crate::Graphics::Host) tiles_fence: ID3D12Fence,
    pub(in crate::Graphics::Host) tiles_sent: std::sync::atomic::AtomicU64,
    pub(in crate::Graphics::Host) tiles_waited: std::sync::atomic::AtomicU64,
    pub(in crate::Graphics::Host) event: HANDLE,
    pub(in crate::Graphics::Host) rtv_size: u32,
    pub(in crate::Graphics::Host) messages: Option<ID3D12InfoQueue>,
    pub(in crate::Graphics::Host) presenter: Mutex<Option<Presenter>>,
    pub(in crate::Graphics::Host) adapter: Option<IDXGIAdapter3>,
}

// SAFETY: D3D12 devices, queues, fences and descriptor heaps are free-threaded.
unsafe impl Send for Host {}
// SAFETY: as above.
unsafe impl Sync for Host {}

pub(in crate::Graphics::Host) static RETIRED: Mutex<Vec<(u64, Retired)>> = Mutex::new(Vec::new());

pub(in crate::Graphics::Host) static STARTED: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

pub(in crate::Graphics::Host) static FINISHED: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

#[inline(always)]
pub(crate) fn submissions() -> (u64, u64) {
    (
        STARTED.load(Ordering::Acquire),
        FINISHED.load(Ordering::Acquire),
    )
}

pub(in crate::Graphics::Host) type Small =
    (crate::Graphics::Allocators::Lease, ID3D12GraphicsCommandList);

pub(in crate::Graphics::Host) type SmallList = (
    u64,
    Option<crate::Graphics::Allocators::Lease>,
    ID3D12GraphicsCommandList,
    Vec<std::sync::Arc<crate::Graphics::Shadow::Shadow>>,
);

pub(in crate::Graphics::Host) static SMALL_LISTS: Mutex<Vec<SmallList>> = Mutex::new(Vec::new());

pub(in crate::Graphics::Host) type CopyList = (
    u64,
    Option<crate::Graphics::Allocators::Lease>,
    ID3D12GraphicsCommandList,
);

pub(in crate::Graphics::Host) static COPY_LISTS: Mutex<Vec<CopyList>> = Mutex::new(Vec::new());

#[inline]
pub(in crate::Graphics::Host) fn keep_small(
    number: u64,
    (lease, list): Small,
    held: Vec<std::sync::Arc<crate::Graphics::Shadow::Shadow>>,
) {
    lease.closed();
    SMALL_LISTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push((number, Some(lease), list, held));
}

#[inline]
pub(in crate::Graphics::Host) fn keep_copy(number: u64, (lease, list): Small) {
    lease.closed();
    COPY_LISTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push((number, Some(lease), list));
}

pub(in crate::Graphics::Host) static COPIES_UNSIGNALLED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub(in crate::Graphics::Host) static COPY_WAITS: [std::sync::atomic::AtomicU64; 2] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 2];

pub(in crate::Graphics::Host) static COPY_COUNTS: [std::sync::atomic::AtomicU64;
    2 * COPY_CLASSES + 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2 * COPY_CLASSES + 2];

pub(in crate::Graphics::Host) const COPY_LIST_COUNT: usize = 2 * COPY_CLASSES;
pub(in crate::Graphics::Host) const COPY_SIGNAL_COUNT: usize = 2 * COPY_CLASSES + 1;

#[derive(Clone, Copy)]
#[repr(usize)]
pub(crate) enum CopyClass {
    Heap = 0,
    Object = 1,
    Taken = 2,
    Pieces = 3,
}

pub(in crate::Graphics::Host) const COPY_CLASSES: usize = 4;

pub(crate) struct CopyUp {
    pub(crate) class: CopyClass,
    pub(crate) to: ID3D12Resource,
    pub(crate) from: ID3D12Resource,
    pub(crate) offset: u64,
    pub(crate) at: u64,
    pub(crate) len: u64,
}

#[derive(Default)]
pub(in crate::Graphics::Host) struct Intervals(pub(in crate::Graphics::Host) Vec<(u64, u64)>);

impl Intervals {
    #[inline]
    pub(in crate::Graphics::Host) fn covers(&self, from: u64, to: u64) -> bool {
        let idx = self.0.partition_point(|&(a, _)| a <= from);
        idx > 0 && self.0[idx - 1].1 >= to
    }

    #[inline]
    pub(in crate::Graphics::Host) fn meets(&self, from: u64, to: u64) -> bool {
        let idx = self.0.partition_point(|&(a, _)| a < to);
        idx > 0 && self.0[idx - 1].1 > from
    }

    #[inline]
    pub(in crate::Graphics::Host) fn add(&mut self, mut from: u64, mut to: u64) {
        let first = self.0.partition_point(|&(_, b)| b < from);
        let mut last = first;
        while last < self.0.len() && self.0[last].0 <= to {
            from = from.min(self.0[last].0);
            to = to.max(self.0[last].1);
            last += 1;
        }
        if first == last {
            self.0.insert(first, (from, to));
        } else {
            self.0[first] = (from, to);
            self.0.drain(first + 1..last);
        }
    }

    #[inline(always)]
    pub(in crate::Graphics::Host) fn clear(&mut self) {
        self.0.clear();
    }
}

pub(in crate::Graphics) fn copy_runs(copies: &[(usize, u64, u64)]) -> Vec<Vec<usize>> {
    let n = copies.len();
    if n == 0 {
        return Vec::new();
    }
    if n == 1 {
        return vec![vec![0]];
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_unstable_by(|&a, &b| {
        let (to_a, at_a, len_a) = copies[a];
        let (to_b, at_b, len_b) = copies[b];
        to_a.cmp(&to_b)
            .then_with(|| at_a.cmp(&at_b))
            .then_with(|| len_b.cmp(&len_a))
    });

    let mut any_overlap = false;
    let mut prev_to = copies[order[0]].0;
    let mut max_end = copies[order[0]].1.saturating_add(copies[order[0]].2);
    for &idx in &order[1..] {
        let (to, at, len) = copies[idx];
        let end = at.saturating_add(len);
        if to == prev_to && (at < max_end || (len == 0 && at == max_end)) {
            any_overlap = true;
            break;
        }
        if to != prev_to {
            prev_to = to;
            max_end = end;
        } else {
            max_end = max_end.max(end);
        }
    }
    if !any_overlap {
        return vec![(0..n).collect()];
    }

    let mut run_of: Vec<Option<usize>> = vec![Some(0); n];
    let mut max_run = 0usize;
    let mut later = Intervals::default();
    let mut active = Intervals::default();

    let mut start = 0;
    while start < n {
        let cur_to = copies[order[start]].0;
        let mut cur_max_end = copies[order[start]]
            .1
            .saturating_add(copies[order[start]].2);
        let mut end = start + 1;
        while end < n {
            let (to, at, len) = copies[order[end]];
            if to != cur_to || !(at < cur_max_end || (len == 0 && at == cur_max_end)) {
                break;
            }
            cur_max_end = cur_max_end.max(at.saturating_add(len));
            end += 1;
        }
        if end - start > 1 {
            let cluster = &mut order[start..end];
            let (_, first_at, first_len) = copies[cluster[0]];
            if first_len > 0
                && cluster[1..]
                    .iter()
                    .all(|&i| copies[i].1 == first_at && copies[i].2 == first_len)
            {
                let mut last = 0usize;
                for &i in cluster.iter() {
                    run_of[i] = None;
                    last = last.max(i);
                }
                run_of[last] = Some(0);
                start = end;
                continue;
            }
            cluster.sort_unstable();
            later.clear();
            for &i in cluster.iter().rev() {
                let (_, at, len) = copies[i];
                let stop = at.saturating_add(len);
                if later.covers(at, stop) {
                    run_of[i] = None;
                } else {
                    later.add(at, stop);
                }
            }
            active.clear();
            let mut r = 0usize;
            for &i in cluster.iter() {
                if run_of[i].is_none() {
                    continue;
                }
                let (_, at, len) = copies[i];
                let stop = at.saturating_add(len);
                if active.meets(at, stop) {
                    r += 1;
                    active.clear();
                }
                active.add(at, stop);
                run_of[i] = Some(r);
            }
            max_run = max_run.max(r);
        }
        start = end;
    }

    let mut runs: Vec<Vec<usize>> = (0..=max_run).map(|_| Vec::new()).collect();
    if max_run == 0 {
        runs[0].reserve(n);
    }
    for (i, r) in run_of.into_iter().enumerate() {
        if let Some(r) = r {
            runs[r].push(i);
        }
    }
    runs.retain(|r| !r.is_empty());
    runs
}

pub(crate) fn copy_line(frames: f64) {
    let c: [u64; 2 * COPY_CLASSES + 2] = std::array::from_fn(|i| {
        if COPY_COUNTS[i].load(Ordering::Relaxed) != 0 {
            COPY_COUNTS[i].swap(0, Ordering::Relaxed)
        } else {
            0
        }
    });
    let waits = COPY_WAITS.each_ref().map(|c| {
        if c.load(Ordering::Relaxed) != 0 {
            c.swap(0, Ordering::Relaxed)
        } else {
            0
        }
    });
    if c.iter().all(|&v| v == 0) && waits == [0, 0] {
        return;
    }
    let n = |v: u64| v as f64 / frames;
    let mb = |v: u64| v as f64 / 1e6 / frames;
    let class = |k: CopyClass| (n(c[2 * k as usize]), mb(c[2 * k as usize + 1]));
    let [h, o, t, w] = [
        CopyClass::Heap,
        CopyClass::Object,
        CopyClass::Taken,
        CopyClass::Pieces,
    ]
    .map(class);
    tracing::debug!(
        "the copy queue per frame: copies sent (MB) of the fed graphics heap {:.1} ({:.2}), of buffer objects {:.1} \
         ({:.2}), of taken buffers {:.1} ({:.2}), of pieces {:.1} ({:.2}); {:.1} lists, {:.1} fence \
         signals; host submissions put behind it {:.1}, of them {:.1} it had not reached",
        h.0,
        h.1,
        o.0,
        o.1,
        t.0,
        t.1,
        w.0,
        w.1,
        n(c[COPY_LIST_COUNT]),
        n(c[COPY_SIGNAL_COUNT]),
        n(waits[0]),
        n(waits[1]),
    );
}

pub(in crate::Graphics::Host) struct Retired(
    #[allow(dead_code)] pub(in crate::Graphics::Host) Box<dyn std::any::Any>,
);

// SAFETY: retired payloads are free-threaded D3D12 objects or owned allocations.
unsafe impl Send for Retired {}

#[inline]
pub(crate) fn now_ms() -> u64 {
    static EPOCH: OnceLock<std::time::Instant> = OnceLock::new();
    EPOCH
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_millis() as u64
}

pub(in crate::Graphics::Host) static COARSE_MS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

#[inline]
pub(crate) fn tick() {
    let ms = now_ms();
    if ms > COARSE_MS.load(Ordering::Relaxed) {
        COARSE_MS.fetch_max(ms, Ordering::Relaxed);
    }
}

#[inline]
pub(crate) fn moment() -> u64 {
    let ms = match COARSE_MS.load(Ordering::Relaxed) {
        0 => now_ms(),
        ms => ms,
    };
    (crate::Graphics::Frame::current() << 32) | ((ms / 100) & 0xffff_ffff)
}

#[inline(always)]
pub(crate) fn fresh_id() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

#[inline(always)]
pub(crate) fn note_used(used: &std::sync::atomic::AtomicU64) {
    let now = moment();
    if used.load(Ordering::Relaxed) != now {
        used.store(now, Ordering::Relaxed);
    }
}

#[inline]
pub(crate) fn long_ago(moment: u64, ms: u64, frames: u64) -> bool {
    let now = super::moment();
    let tenths = (now & 0xffff_ffff).saturating_sub(moment & 0xffff_ffff);
    (now >> 32).saturating_sub(moment >> 32) >= frames && tenths * 100 >= ms
}

pub(crate) fn available_physical_ram() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: plain POD structure zero-initialized with `dwLength` set.
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    // SAFETY: valid sized pointer.
    let ok = unsafe { GlobalMemoryStatusEx(&mut m) } != 0;
    ok.then_some(m.ullAvailPhys)
}

#[inline(always)]
pub(crate) const fn ram_idle_ms(avail_phys: Option<u64>) -> u64 {
    const GIB: u64 = 1024 * 1024 * 1024;
    const NORMAL_MS: u64 = 3_000;
    const MODERATE_MS: u64 = 1_500;
    const HIGH_MS: u64 = 750;
    let Some(avail) = avail_phys else {
        return NORMAL_MS;
    };
    if avail < 4 * GIB {
        HIGH_MS
    } else if avail < 6 * GIB {
        MODERATE_MS
    } else {
        NORMAL_MS
    }
}

#[inline]
pub(crate) fn references(object: &impl Interface) -> u32 {
    type Method = unsafe extern "system" fn(*mut std::ffi::c_void) -> u32;
    let raw = object.as_raw();
    // SAFETY: live COM object whose vtable begins with `IUnknown` methods.
    unsafe {
        let methods = *raw.cast::<*const [Method; 3]>();
        ((*methods)[1])(raw);
        ((*methods)[2])(raw)
    }
}

#[inline]
pub(in crate::Graphics::Host) fn sweep_outside_lock() {
    static SWEEPING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    struct Sweeping;
    impl Drop for Sweeping {
        fn drop(&mut self) {
            SWEEPING.store(false, Ordering::Release);
        }
    }
    if SWEEPING.load(Ordering::Relaxed) || SWEEPING.swap(true, Ordering::Acquire) {
        return;
    }
    let _sweeping = Sweeping;
    sweep();
}

pub(in crate::Graphics::Host) fn sweep() {
    let _zone = crate::Profiling::zone!("host: sweep");
    tick();

    crate::Graphics::Descriptor::Stage::sweep();
    static LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let now = now_ms();
    let last = LAST.load(Ordering::Relaxed);
    if now < last + 1000
        || LAST
            .compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed)
            .is_err()
    {
        return;
    }
    crate::Graphics::Pipeline::save_lists_soon();
    crate::Graphics::Shadow::let_go_idle();
    trim_cold_working_set(now);
}

pub(in crate::Graphics::Host) fn trim_cold_working_set(now_ms: u64) {
    const LOW_AVAIL: u64 = 4_608 << 20;
    const INTERVAL_MS: u64 = 20_000;
    static LAST_TRIM: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let prev = LAST_TRIM.load(Ordering::Relaxed);
    if now_ms < prev + INTERVAL_MS {
        return;
    }
    if available_physical_ram().is_none_or(|avail| avail >= LOW_AVAIL) {
        return;
    }
    if LAST_TRIM
        .compare_exchange(prev, now_ms, Ordering::Relaxed, Ordering::Relaxed)
        .is_err()
    {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("SeriesEmu-ram-trim".into())
        .spawn(|| {
            use windows_sys::Win32::System::Memory::SetProcessWorkingSetSizeEx;
            use windows_sys::Win32::System::Threading::GetCurrentProcess;
            // SAFETY: `(usize::MAX, usize::MAX, 0)` trims cold unreferenced pages only.
            unsafe {
                let _ = SetProcessWorkingSetSizeEx(GetCurrentProcess(), usize::MAX, usize::MAX, 0);
            }
        });
}

#[inline(always)]
pub(crate) fn finished() -> u64 {
    FINISHED.load(Ordering::Acquire)
}

#[inline(always)]
pub(crate) fn started() -> u64 {
    STARTED.load(Ordering::Acquire)
}

#[inline(always)]
pub(in crate::Graphics::Host) const fn notes_on() -> bool {
    false
}

#[inline]
pub(crate) fn note_buffer(what: &'static str, buffer: &ID3D12Resource, size: u64) {
    if !notes_on() || size < (1 << 20) {
        return;
    }
    // SAFETY: plain query of a live buffer.
    let at = unsafe { buffer.GetGPUVirtualAddress() };
    tracing::debug!(
        what,
        size,
        at = format_args!("{at:#x}"),
        "noted host objects: a buffer made"
    );
    Gone::attach(buffer, what, format!("size={size} at={at:#x}"));
}

#[inline]
pub(crate) fn note_texture(what: &'static str, texture: &ID3D12Resource) {
    if !notes_on() {
        return;
    }
    let Some(host) = host() else { return };
    // SAFETY: plain queries on live texture and device.
    let (desc, size) = unsafe {
        let desc = texture.GetDesc();
        (
            desc,
            host.device
                .GetResourceAllocationInfo(0, &[desc])
                .SizeInBytes,
        )
    };
    if size < (1 << 20) {
        return;
    }
    let shape = format!(
        "size={size} {}x{}x{} levels={} format={} flags={:#x}",
        desc.Width, desc.Height, desc.DepthOrArraySize, desc.MipLevels, desc.Format.0, desc.Flags.0
    );
    tracing::debug!(what, "noted host objects: a texture made, {shape}");
    Gone::attach(texture, what, shape);
}

#[repr(C)]
pub(in crate::Graphics::Host) struct Gone {
    pub(in crate::Graphics::Host) methods: &'static GoneMethods,
    pub(in crate::Graphics::Host) refs: AtomicU32,
    pub(in crate::Graphics::Host) what: &'static str,
    pub(in crate::Graphics::Host) shape: String,
}
