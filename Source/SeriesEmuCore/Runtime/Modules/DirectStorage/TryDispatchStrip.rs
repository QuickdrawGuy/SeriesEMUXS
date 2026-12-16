use super::*;

pub(in crate::Runtime::Modules::DirectStorage) const FACTORY: Guid = Guid::new(
    0x6295_9d11,
    0xd45f,
    0x4884,
    [0xa0, 0xa3, 0xf7, 0x86, 0x2e, 0xa2, 0x43, 0xae],
);

pub(in crate::Runtime::Modules::DirectStorage) const E_NOINTERFACE: HRESULT = 0x8000_4002_u32 as i32;

pub(in crate::Runtime::Modules::DirectStorage) const E_OUTOFMEMORY: HRESULT = 0x8007_000E_u32 as i32;

pub(in crate::Runtime::Modules::DirectStorage) const END_OF_FILE: HRESULT = 0x8007_0026_u32 as i32;

pub(in crate::Runtime::Modules::DirectStorage) const INVALID_DATA: HRESULT = 0x8007_000D_u32 as i32;

pub(in crate::Runtime::Modules::DirectStorage) type Out = *mut *mut c_void;

pub(in crate::Runtime::Modules::DirectStorage) static FACTORY_OBJECT: Object = Object::new("dstorage factory", &FACTORY_VTABLE);

pub extern "system" fn DStorageGetFactory(iid: *const Guid, out: Out) -> HRESULT {
    // SAFETY: the title passes a GUID (null tolerated).
    match unsafe { iid.as_ref() } {
        Some(&iid) if iid == FACTORY => {
            put(out, std::ptr::from_ref(&FACTORY_OBJECT).cast_mut().cast())
        }
        iid => {
            tracing::warn!(iid = ?iid.map(Guid::to_string), "DStorageGetFactory: unknown interface");
            E_NOINTERFACE
        }
    }
}

#[repr(C)]
pub(in crate::Runtime::Modules::DirectStorage) struct Instance<T> {
    pub(in crate::Runtime::Modules::DirectStorage) base: Object,
    pub(in crate::Runtime::Modules::DirectStorage) refs: AtomicU32,
    pub(in crate::Runtime::Modules::DirectStorage) state: T,
}

impl<T> Instance<T> {
    pub(in crate::Runtime::Modules::DirectStorage) fn create(base: Object, state: T) -> *mut c_void {
        Box::into_raw(Box::new(Instance {
            base,
            refs: AtomicU32::new(1),
            state,
        }))
        .cast()
    }
}

pub(in crate::Runtime::Modules::DirectStorage) extern "system" fn add_ref_instance<T>(this: *const Instance<T>) -> u32 {
    // SAFETY: an instance we created and the title still holds.
    unsafe { &*this }.refs.fetch_add(1, Ordering::Relaxed) + 1
}

pub(in crate::Runtime::Modules::DirectStorage) extern "system" fn release<T>(this: *mut Instance<T>) -> u32 {
    // SAFETY: as above.
    let left = unsafe { &*this }.refs.fetch_sub(1, Ordering::AcqRel) - 1;
    if left == 0 {
        // SAFETY: the last reference; created by `Instance::create`.
        drop(unsafe { Box::from_raw(this) });
    }
    left
}

pub(in crate::Runtime::Modules::DirectStorage) fn iid_text(iid: *const Guid) -> String {
    // SAFETY: the title passes a GUID (null tolerated).
    unsafe { iid.as_ref() }.map_or_else(|| "null".into(), Guid::to_string)
}

pub(in crate::Runtime::Modules::DirectStorage) fn from_win32(error: &std::io::Error) -> HRESULT {
    error
        .raw_os_error()
        .map_or(E_INVALIDARG, |e| (0x8007_0000 | (e as u32 & 0xffff)) as i32)
}

pub(in crate::Runtime::Modules::DirectStorage) type Factory = *const Object;

pub(in crate::Runtime::Modules::DirectStorage) extern "system" fn open_file(_: Factory, path: *const u16, iid: *const Guid, out: Out) -> HRESULT {
    const GENERIC_READ: u32 = 0x8000_0000;
    const FILE_SHARE_READ: u32 = 1;
    const OPEN_EXISTING: u32 = 3;
    const FILE_FLAG_OVERLAPPED: u32 = 0x4000_0000;
    const FILE_FLAG_RANDOM_ACCESS: u32 = 0x1000_0000;
    if path.is_null() {
        return E_INVALIDARG;
    }

    let handle = super::super::Files::CreateFileW(
        path,
        GENERIC_READ,
        FILE_SHARE_READ,
        std::ptr::null(),
        OPEN_EXISTING,
        FILE_FLAG_OVERLAPPED | FILE_FLAG_RANDOM_ACCESS,
        std::ptr::null_mut(),
    );
    // SAFETY: the title passes a NUL-terminated path.
    let name = unsafe {
        let len = (0..).take_while(|&i| *path.add(i) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(path, len))
    };
    if handle as isize == -1 {
        let error = std::io::Error::last_os_error();
        tracing::warn!(path = name, %error, "dstorage: opening a file failed");
        return from_win32(&error);
    }
    tracing::debug!(path = name, iid = iid_text(iid), "dstorage: file opened");
    // SAFETY: a handle we just opened and nobody else owns.
    let file = unsafe { std::fs::File::from_raw_handle(handle) };
    let id = Store::FileId::of(&name, &file);
    let file = Instance::create(
        Object::new("dstorage file", &FILE_VTABLE),
        File { file, id },
    );
    put(out, file)
}

pub(in crate::Runtime::Modules::DirectStorage) extern "system" fn create_status_array(
    _: Factory,
    capacity: u32,
    name: *const c_char,
    iid: *const Guid,
    out: Out,
) -> HRESULT {
    tracing::debug!(
        capacity,
        name = text(name),
        iid = iid_text(iid),
        "dstorage: status array"
    );
    let entries = (0..capacity).map(|_| AtomicI32::new(S_OK)).collect();
    let array = Instance::create(
        Object::new("dstorage status array", &STATUS_VTABLE),
        StatusArray { entries },
    );
    put(out, array)
}

#[repr(C)]
pub(in crate::Runtime::Modules::DirectStorage) struct QueueDesc {
    pub(in crate::Runtime::Modules::DirectStorage) source_type: u64,
    pub(in crate::Runtime::Modules::DirectStorage) capacity: u16,
    pub(in crate::Runtime::Modules::DirectStorage) priority: i8,
    pub(in crate::Runtime::Modules::DirectStorage) name: *const c_char,
    pub(in crate::Runtime::Modules::DirectStorage) unknown: u64,
}

pub(in crate::Runtime::Modules::DirectStorage) extern "system" fn create_queue(
    _: Factory,
    desc: *const QueueDesc,
    iid: *const Guid,
    out: Out,
) -> HRESULT {
    // SAFETY: the title passes its description (null tolerated).
    let Some(desc) = (unsafe { desc.as_ref() }) else {
        return E_INVALIDARG;
    };
    let name = text(desc.name);
    tracing::debug!(
        source = desc.source_type,
        capacity = desc.capacity,
        priority = desc.priority,
        name,
        unknown = desc.unknown,
        iid = iid_text(iid),
        "dstorage: queue"
    );
    let Some(scheduler) = scheduler() else {
        return E_OUTOFMEMORY;
    };
    let mut lanes = scheduler.lock();
    let id = lanes.next_id;
    lanes.next_id += 1;
    let lane = Lane::new(desc.priority, desc.capacity);
    lanes.lanes.insert(id, lane);
    drop(lanes);
    put(
        out,
        Instance::create(Object::new("dstorage queue", &QUEUE_VTABLE), Queue { id }),
    )
}

#[repr(C)]
pub(in crate::Runtime::Modules::DirectStorage) struct MemoryStatusEx {
    pub(in crate::Runtime::Modules::DirectStorage) dw_length: u32,
    pub(in crate::Runtime::Modules::DirectStorage) dw_memory_load: u32,
    pub(in crate::Runtime::Modules::DirectStorage) ull_total_phys: u64,
    pub(in crate::Runtime::Modules::DirectStorage) ull_avail_phys: u64,
    pub(in crate::Runtime::Modules::DirectStorage) ull_total_page_file: u64,
    pub(in crate::Runtime::Modules::DirectStorage) ull_avail_page_file: u64,
    pub(in crate::Runtime::Modules::DirectStorage) ull_total_virtual: u64,
    pub(in crate::Runtime::Modules::DirectStorage) ull_avail_virtual: u64,
    pub(in crate::Runtime::Modules::DirectStorage) ull_avail_extended_virtual: u64,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    pub(in crate::Runtime::Modules::DirectStorage) fn GlobalMemoryStatusEx(lp_buffer: *mut MemoryStatusEx) -> i32;
}

pub(in crate::Runtime::Modules::DirectStorage) fn query_host_memory() -> Option<(u64, u64)> {
    let mut ms = MemoryStatusEx {
        dw_length: std::mem::size_of::<MemoryStatusEx>() as u32,
        dw_memory_load: 0,
        ull_total_phys: 0,
        ull_avail_phys: 0,
        ull_total_page_file: 0,
        ull_avail_page_file: 0,
        ull_total_virtual: 0,
        ull_avail_virtual: 0,
        ull_avail_extended_virtual: 0,
    };
    // SAFETY: properly sized `MEMORYSTATUSEX` struct.
    if unsafe { GlobalMemoryStatusEx(&mut ms) } != 0 {
        Some((ms.ull_total_phys, ms.ull_avail_phys))
    } else {
        None
    }
}

pub(in crate::Runtime::Modules::DirectStorage) fn total_phys_bytes() -> u64 {
    static TOTAL: OnceLock<u64> = OnceLock::new();
    *TOTAL.get_or_init(|| query_host_memory().map_or(0, |(t, _)| t))
}

pub(in crate::Runtime::Modules::DirectStorage) fn is_low_ram_host() -> bool {
    let total = total_phys_bytes();
    total > 0 && total < (20 << 30)
}

pub(in crate::Runtime::Modules::DirectStorage) fn avail_phys_bytes() -> u64 {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    static LAST_MS: AtomicU64 = AtomicU64::new(0);
    static CACHED: AtomicU64 = AtomicU64::new(u64::MAX);
    let now = EPOCH.get_or_init(Instant::now).elapsed().as_millis() as u64;
    let last = LAST_MS.load(Ordering::Relaxed);
    let cached = CACHED.load(Ordering::Relaxed);
    if cached != u64::MAX && now.saturating_sub(last) < 250 {
        return cached;
    }
    if let Some((_, avail)) = query_host_memory() {
        CACHED.store(avail, Ordering::Relaxed);
        LAST_MS.store(now, Ordering::Relaxed);
        avail
    } else {
        cached
    }
}

pub(in crate::Runtime::Modules::DirectStorage) fn staging_override() -> Option<u64> {
    static BYTES: OnceLock<Option<u64>> = OnceLock::new();
    *BYTES.get_or_init(|| {
        Ok::<String, std::env::VarError>("32".to_owned())
            .or_else(|_| Ok::<String, std::env::VarError>("32".to_owned()))
            .or_else(|_| Ok::<String, std::env::VarError>("32".to_owned()))
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .map(|mb| mb.clamp(16, 512) << 20)
    })
}

pub(in crate::Runtime::Modules::DirectStorage) fn staging_cap() -> Option<u64> {
    static CAP: OnceLock<Option<u64>> = OnceLock::new();
    *CAP.get_or_init(|| {
        let explicit = Ok::<String, std::env::VarError>("64".to_owned())
            .or_else(|_| Ok::<String, std::env::VarError>("64".to_owned()))
            .ok();
        match explicit.as_deref().map(str::trim) {
            Some("0") => None,
            Some(s) => s.parse::<u64>().ok().map(|mb| mb.clamp(16, 512) << 20),
            None => {
                if is_low_ram_host() {
                    let cap = 64u64 << 20;
                    tracing::info!(
                        cap_mb = cap >> 20,
                        ram_gb = total_phys_bytes() >> 30,
                        "dstorage: auto staging ceiling for <20 GB RAM host"
                    );
                    Some(cap)
                } else {
                    None
                }
            }
        }
    })
}

pub(in crate::Runtime::Modules::DirectStorage) fn effective_staging_limit(configured: u64) -> u64 {
    if let Some(fixed) = staging_override() {
        return fixed;
    }
    let Some(cap) = staging_cap() else {
        return configured;
    };
    let mut limit = configured.min(cap);
    let avail = avail_phys_bytes();
    if avail < (1 << 30) {
        limit = limit.min(32 << 20);
    } else if avail < (2 << 30) {
        limit = limit.min(64 << 20);
    }
    limit
}

pub(in crate::Runtime::Modules::DirectStorage) enum SourceBytes {
    Borrowed(&'static [u8]),
    Pooled(BufferPool::PooledBuf),
}

impl Deref for SourceBytes {
    type Target = [u8];

    #[inline]
    fn deref(&self) -> &[u8] {
        match self {
            Self::Borrowed(s) => s,
            Self::Pooled(p) => p,
        }
    }
}

pub(in crate::Runtime::Modules::DirectStorage) fn bcpack_fast_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let v = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            
            .ok();
        let on = !matches!(v.as_deref().map(str::trim), Some("0"));
        tracing::debug!(
            on,
            "dstorage: fast zero-alloc BCPack decoder"
        );
        on
    })
}

pub(in crate::Runtime::Modules::DirectStorage) fn try_dispatch_strip(task: Box<dyn FnOnce() + Send>) -> Result<(), Box<dyn FnOnce() + Send>> {
    struct Slot {
        busy: AtomicBool,
        tx: std::sync::mpsc::SyncSender<Box<dyn FnOnce() + Send>>,
    }
    static HELPER: OnceLock<Option<Slot>> = OnceLock::new();
    let Some(slot) = HELPER.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::sync_channel::<Box<dyn FnOnce() + Send>>(1);
        std::thread::Builder::new()
            .name("SeriesEmu-bcpack-strip".into())
            .spawn(move || {
                crate::System::Threads::hint_background();
                #[cfg(windows)]
                {
                    use windows_sys::Win32::System::Threading::{
                        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
                    };
                    // SAFETY: this thread's own priority.
                    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
                }
                while let Ok(job) = rx.recv() {
                    job();
                }
            })
            .ok()
            .map(|_| Slot {
                busy: AtomicBool::new(false),
                tx,
            })
    }) else {
        return Err(task);
    };
    if slot
        .busy
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed)
        .is_err()
    {
        return Err(task);
    }
    let busy_ptr = &slot.busy as *const AtomicBool as usize;
    let wrapped: Box<dyn FnOnce() + Send> = Box::new(move || {
        struct Clear(usize);
        impl Drop for Clear {
            fn drop(&mut self) {
                // SAFETY: `HELPER` lives for `'static`.
                let flag = unsafe { &*(self.0 as *const AtomicBool) };
                flag.store(false, Ordering::Release);
            }
        }
        let _clear = Clear(busy_ptr);
        task();
    });
    match slot.tx.try_send(wrapped) {
        Ok(()) => Ok(()),
        Err(
            std::sync::mpsc::TrySendError::Full(job)
            | std::sync::mpsc::TrySendError::Disconnected(job),
        ) => {
            slot.busy.store(false, Ordering::Release);
            Err(job)
        }
    }
}

pub(in crate::Runtime::Modules::DirectStorage) extern "system" fn set_staging_buffer_size(_: Factory, size: u32) -> HRESULT {
    let effective = staging_override().unwrap_or_else(|| {
        let req = u64::from(size);
        staging_cap().map_or(req, |cap| req.min(cap))
    });
    tracing::debug!(requested = size, effective, "dstorage: staging buffer size");
    if let Some(scheduler) = scheduler() {
        scheduler.lock().staging = effective;
    }
    S_OK
}

pub(in crate::Runtime::Modules::DirectStorage) fn text(name: *const c_char) -> String {
    if name.is_null() {
        return String::new();
    }
    // SAFETY: a NUL-terminated name from the title.
    unsafe { CStr::from_ptr(name) }
        .to_string_lossy()
        .into_owned()
}

pub(in crate::Runtime::Modules::DirectStorage) static FACTORY_VTABLE: Methods<16> = Methods([
    missing::<0> as *const (),
    add_ref as *const (),
    add_ref as *const (),
    missing::<3> as *const (),
    open_file as *const (),
    create_status_array as *const (),
    missing::<6> as *const (),
    missing::<7> as *const (),
    set_staging_buffer_size as *const (),
    missing::<9> as *const (),
    create_queue as *const (),
    missing::<11> as *const (),
    missing::<12> as *const (),
    missing::<13> as *const (),
    missing::<14> as *const (),
    missing::<15> as *const (),
]);

pub(in crate::Runtime::Modules::DirectStorage) struct File {
    pub(in crate::Runtime::Modules::DirectStorage) file: std::fs::File,

    pub(in crate::Runtime::Modules::DirectStorage) id: Option<Store::FileId>,
}

pub(in crate::Runtime::Modules::DirectStorage) static FILE_VTABLE: Methods<8> = Methods([
    missing::<0> as *const (),
    add_ref_instance::<File> as *const (),
    release::<File> as *const (),
    missing::<3> as *const (),
    missing::<4> as *const (),
    missing::<5> as *const (),
    missing::<6> as *const (),
    missing::<7> as *const (),
]);

pub(in crate::Runtime::Modules::DirectStorage) struct StatusArray {
    pub(in crate::Runtime::Modules::DirectStorage) entries: Box<[AtomicI32]>,
}

pub(in crate::Runtime::Modules::DirectStorage) type Array = *mut Instance<StatusArray>;

pub(in crate::Runtime::Modules::DirectStorage) extern "system" fn status_result(this: Array, index: u32) -> HRESULT {
    // SAFETY: an array we created and the title still holds.
    let entries = &unsafe { &*this }.state.entries;
    entries
        .get(index as usize)
        .map_or(E_INVALIDARG, |e| e.load(Ordering::Acquire))
}

pub(in crate::Runtime::Modules::DirectStorage) extern "system" fn is_complete(this: Array, index: u32) -> bool {
    status_result(this, index) != E_PENDING
}

pub(in crate::Runtime::Modules::DirectStorage) static STATUS_VTABLE: Methods<5> = Methods([
    missing::<0> as *const (),
    add_ref_instance::<StatusArray> as *const (),
    release::<StatusArray> as *const (),
    is_complete as *const (),
    status_result as *const (),
]);

pub(in crate::Runtime::Modules::DirectStorage) struct Queue {
    pub(in crate::Runtime::Modules::DirectStorage) id: u64,
}

impl Drop for Queue {
    fn drop(&mut self) {
        close_lane(self.id);
    }
}

pub(in crate::Runtime::Modules::DirectStorage) type QueueRef = *const Instance<Queue>;

pub(in crate::Runtime::Modules::DirectStorage) struct Scheduler {
    pub(in crate::Runtime::Modules::DirectStorage) lanes: Mutex<Lanes>,

    pub(in crate::Runtime::Modules::DirectStorage) work: Condvar,

    pub(in crate::Runtime::Modules::DirectStorage) finished: Condvar,

    pub(in crate::Runtime::Modules::DirectStorage) workers: AtomicUsize,
}

pub(in crate::Runtime::Modules::DirectStorage) const COST: [u64; 4] = [200, 25, 4, 1];

pub(in crate::Runtime::Modules::DirectStorage) const STAGING: u64 = 32 << 20;

pub(in crate::Runtime::Modules::DirectStorage) fn lpt_batch_sort_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| true)
}

pub(in crate::Runtime::Modules::DirectStorage) fn read_cost(request: &Request) -> u64 {
    let options = request.options;
    let io_cost = if options & MEMORY_SOURCE != 0 {
        0
    } else {
        2 * u64::from(request.source_size) + 50_000
    };

    let per_byte_ps = match ((options & BCPACK) >> 1, options & ZLIB != 0) {
        (0, true) => 1_200,
        (0, false) => 100,
        (bc, zlib) => {
            let bc_ps = match bc {
                1 | 4 => 4_100,
                3 | 5 => 4_500,
                _ => 7_400,
            };
            bc_ps + if zlib { 800 } else { 0 }
        }
    };
    io_cost + u64::from(request.destination_size) * per_byte_ps / 1000
}
