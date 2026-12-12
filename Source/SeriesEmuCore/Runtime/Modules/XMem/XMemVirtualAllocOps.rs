use super::*;

pub(in crate::Runtime::Modules::XMem) const MIB: usize = 1 << 20;

pub(in crate::Runtime::Modules::XMem) static TRANSFERRED: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Runtime::Modules::XMem) const PAGES_2M: u32 = 0x2000_0000;

pub(in crate::Runtime::Modules::XMem) const PAGES_64K_BIT: u32 = 0x40_0000;

pub(in crate::Runtime::Modules::XMem) const PAGES_64K: u32 = PAGES_2M | PAGES_64K_BIT;

pub(in crate::Runtime::Modules::XMem) const HOST_PROTECTION: u32 = 0x1ff;

pub(in crate::Runtime::Modules::XMem) const GRAPHICS: u64 = 3;

pub(in crate::Runtime::Modules::XMem) const ADDRESS_32BIT: u64 = 4;

pub(in crate::Runtime::Modules::XMem) const MEM_WRITE_WATCH: u32 = 0x20_0000;

pub(in crate::Runtime::Modules::XMem) const MEM_COALESCE_PLACEHOLDERS: u32 = 0x1;

pub(in crate::Runtime::Modules::XMem) fn address_range(flags: u64) -> (usize, usize) {
    let bits = match (flags & ADDRESS_32BIT, flags >> 12 & 7) {
        (0, 0) => 40,
        (0, field) => 47 - field,
        _ => return (0, u32::MAX as usize),
    };
    (1 << 32, (1 << bits) - 1)
}

pub(in crate::Runtime::Modules::XMem) fn own_search() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = !None::<std::ffi::OsString>
            
            .is_some_and(|v| v == "0");
        tracing::info!(
            on,
            "xmem: reservations placed via VirtualQueryEx first-fit walk"
        );
        on
    })
}

pub(in crate::Runtime::Modules::XMem) fn first_fit(
    regions: impl IntoIterator<Item = (usize, usize, bool)>,
    from: usize,
    highest: usize,
    size: usize,
    align: usize,
) -> Option<usize> {
    let align = align.max(64 << 10).next_power_of_two();
    let limit = highest.saturating_add(1);
    regions
        .into_iter()
        .filter(|&(_, _, free)| free)
        .find_map(|(start, len, _)| {
            let end = start.saturating_add(len).min(limit);
            let at = start.max(from).checked_add(align - 1)? & !(align - 1);
            (at < end && end - at >= size).then_some(at)
        })
}

pub(in crate::Runtime::Modules::XMem) fn regions(from: usize, highest: usize) -> impl Iterator<Item = (usize, usize, bool)> {
    const MEM_FREE: u32 = 0x1_0000;
    let mut at = from;
    std::iter::from_fn(move || {
        if at > highest {
            return None;
        }
        // SAFETY: plain data, filled by the call.
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: `info` is an out-parameter of the right size.
        let n = unsafe {
            VirtualQueryEx(
                GetCurrentProcess(),
                at as *const c_void,
                &mut info,
                size_of::<MEMORY_BASIC_INFORMATION>(),
            )
        };
        let start = info.BaseAddress as usize;
        let next = start.saturating_add(info.RegionSize);
        if n == 0 || info.RegionSize == 0 || next <= at {
            return None;
        }
        at = next;
        Some((start, info.RegionSize, info.State == MEM_FREE))
    })
}

pub(in crate::Runtime::Modules::XMem) fn reserve_first_fit(
    lowest: usize,
    highest: usize,
    size: usize,
    align: usize,
    kind: u32,
    protect: u32,
) -> Option<*mut c_void> {
    let step = align.max(64 << 10).next_power_of_two();

    let mut from = lowest.max(step);
    for _ in 0..4 {
        let at = first_fit(regions(from, highest), from, highest, size, align)?;
        // SAFETY: free range just observed in our process; the kernel refuses

        let got = unsafe {
            VirtualAlloc2(
                GetCurrentProcess(),
                at as *const c_void,
                size,
                kind,
                protect,
                std::ptr::null_mut(),
                0,
            )
        };
        if !got.is_null() {
            return Some(got);
        }
        from = at.saturating_add(step);
    }
    None
}

pub(in crate::Runtime::Modules::XMem) static LOW_SPARE: Mutex<usize> = Mutex::new(0);

pub(in crate::Runtime::Modules::XMem) fn reserve_low_spare() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let mb = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            
            .ok()
            .and_then(|v| v.trim().parse::<usize>().ok())
            .unwrap_or(512);
        if mb == 0 {
            return;
        }
        const MEM_TOP_DOWN: u32 = 0x10_0000;
        let mut requirements = MEM_ADDRESS_REQUIREMENTS {
            LowestStartingAddress: 0x1_0000 as *mut c_void,
            HighestEndingAddress: u32::MAX as usize as *mut c_void,
            Alignment: 0,
        };
        let mut parameter = MEM_EXTENDED_PARAMETER::default();
        parameter.Anonymous1._bitfield = MemExtendedParameterAddressRequirements as u64;
        parameter.Anonymous2.Pointer = (&raw mut requirements).cast();
        // SAFETY: fresh PAGE_NOACCESS reservation; `requirements` outlives the call.
        let at = unsafe {
            VirtualAlloc2(
                GetCurrentProcess(),
                std::ptr::null(),
                mb << 20,
                MEM_RESERVE | MEM_TOP_DOWN,
                PAGE_NOACCESS,
                &mut parameter,
                1,
            )
        };
        if at.is_null() {
            tracing::warn!(
                mb,
                error = %std::io::Error::last_os_error(),
                "xmem: no address space below 4 GiB reserved for 32-bit spare"
            );
            return;
        }
        *LOW_SPARE.lock().unwrap_or_else(|e| e.into_inner()) = at as usize;
        tracing::info!(
            mb,
            at = format_args!("{at:p}"),
            "xmem: reserved <4 GiB spare address space for 32-bit allocations"
        );
    });
}

pub(in crate::Runtime::Modules::XMem) fn release_low_spare() -> bool {
    let mut spare = LOW_SPARE.lock().unwrap_or_else(|e| e.into_inner());
    if *spare == 0 {
        return false;
    }
    // SAFETY: our own PAGE_NOACCESS reservation with nothing committed in it.
    let freed = unsafe { VirtualFree(*spare as *mut c_void, 0, MEM_RELEASE) } != 0;
    *spare = 0;
    freed
}

pub extern "system" fn XMemVirtualAlloc(
    base: *mut c_void,
    size: usize,
    kind: u32,
    flags: u64,
    protect: u32,
) -> *mut c_void {
    let (asked_kind, asked_protect) = (kind, protect);
    let (lowest, highest) = address_range(flags);
    let mut requirements = MEM_ADDRESS_REQUIREMENTS {
        LowestStartingAddress: lowest as *mut c_void,
        HighestEndingAddress: highest as *mut c_void,
        Alignment: if kind & (PAGES_2M | PAGES_64K_BIT) == PAGES_2M {
            2 * MIB
        } else {
            0
        },
    };
    let mut protect = match protect & HOST_PROTECTION {
        0 => PAGE_NOACCESS,
        p => p,
    };

    let placeholder = kind & PAGES_64K == PAGES_64K && kind & MEM_COMMIT == 0;
    if placeholder {
        if kind & MEM_REPLACE_PLACEHOLDER != 0 {
            crate::Graphics::Regions::reserved(
                base as usize,
                size,
                asked_kind,
                flags,
                asked_protect,
                true,
            );
            return base;
        }
        protect = PAGE_NOACCESS;
    }
    let mut kind = kind & !(PAGES_2M | PAGES_64K_BIT);

    let on_demand =
        base.is_null() && crate::Graphics::Wcdemand::on_demand(asked_kind, flags, asked_protect);
    if on_demand {
        kind &= !MEM_COMMIT;
    }
    if placeholder {
        kind |= MEM_RESERVE | MEM_RESERVE_PLACEHOLDER;
    }
    let mut parameter = MEM_EXTENDED_PARAMETER::default();
    parameter.Anonymous1._bitfield = MemExtendedParameterAddressRequirements as u64;
    parameter.Anonymous2.Pointer = (&raw mut requirements).cast();

    let constrained = base.is_null();
    if constrained {
        kind |= MEM_RESERVE;

        if kind & MEM_RESERVE_PLACEHOLDER == 0 {
            kind |= MEM_WRITE_WATCH;
        }
    }
    const MEM_TOP_DOWN: u32 = 0x10_0000;
    let align = requirements.Alignment;
    let mut allocate = |alloc_kind: u32| {
        if constrained
            && alloc_kind & MEM_TOP_DOWN == 0
            && own_search()
            && let Some(at) = reserve_first_fit(lowest, highest, size, align, alloc_kind, protect)
        {
            return at;
        }
        // SAFETY: app own arguments, cleaned of console bits; the

        unsafe {
            VirtualAlloc2(
                GetCurrentProcess(),
                base,
                size,
                alloc_kind,
                protect,
                if constrained {
                    &mut parameter
                } else {
                    std::ptr::null_mut()
                },
                constrained.into(),
            )
        }
    };
    let mut at = allocate(kind);
    if at.is_null() && constrained && flags & ADDRESS_32BIT != 0 && release_low_spare() {
        tracing::info!(
            size,
            "XMemVirtualAlloc: released <4 GiB address-space spare after refusal, retrying"
        );
        at = allocate(kind);
    }
    if base.is_null() {
        tracing::debug!(
            size,
            kind = format_args!("{kind:#x}"),
            flags = format_args!("{flags:#x}"),
            at = format_args!("{at:p}"),
            "XMemVirtualAlloc: placed by the host"
        );
    }
    if !at.is_null() {
        crate::Graphics::Regions::reserved(
            at as usize,
            size,
            asked_kind,
            flags,
            asked_protect,
            !base.is_null(),
        );
    }
    if on_demand && !at.is_null() {
        crate::Graphics::Wcdemand::reserved(at as usize, size, protect);
    }

    if kind & MEM_RESERVE_PLACEHOLDER != 0 && !at.is_null() {
        physical().reservations.insert(at as usize, size);
    }
    at
}

#[repr(C)]
pub struct BasicInformation {
    pub(in crate::Runtime::Modules::XMem) host: MEMORY_BASIC_INFORMATION,
    pub(in crate::Runtime::Modules::XMem) flags: u64,
    pub(in crate::Runtime::Modules::XMem) tag_code: u32,
    pub(in crate::Runtime::Modules::XMem) tag: [u8; 4],
}

pub extern "system" fn XMemVirtualQuery(
    process: HANDLE,
    address: *const c_void,
    out: *mut BasicInformation,
) -> BOOL {
    let size = size_of::<MEMORY_BASIC_INFORMATION>();
    // SAFETY: the title passes room for the whole structure; the host

    unsafe {
        if VirtualQueryEx(process, address, out.cast(), size) == 0 {
            return 0;
        }
        let info = &mut *out;
        info.flags = if info.host.State == MEM_COMMIT {
            GRAPHICS
        } else {
            0
        };
        info.tag_code = 0;
        info.tag = [0; 4];
    }
    1
}

pub(in crate::Runtime::Modules::XMem) const ALIGNMENT_SHIFT: u64 = 24;

pub(in crate::Runtime::Modules::XMem) const ALLOC_32BIT: u64 = 1 << 33;

pub(in crate::Runtime::Modules::XMem) const HEADER: usize = 2 * size_of::<usize>();

pub(in crate::Runtime::Modules::XMem) fn layout(size: usize, attributes: u64) -> Option<Layout> {
    let align = 1usize << (attributes >> ALIGNMENT_SHIFT & 0x1f).max(4);
    Layout::from_size_align(size.checked_add(align)?, align).ok()
}

pub(in crate::Runtime::Modules::XMem) type AllocRoutine = extern "system" fn(usize, u64) -> *mut c_void;

pub(in crate::Runtime::Modules::XMem) type FreeRoutine = extern "system" fn(*mut c_void, u64);

pub(in crate::Runtime::Modules::XMem) fn hooks() -> [usize; 2] {
    static AT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let at = match AT.get() {
        Some(&at) => at,

        None => match crate::Runtime::Runtime::main_image() {
            Some(base) => *AT.get_or_init(|| {
                use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
                // SAFETY: a mapped image and a NUL-terminated name.
                let at = unsafe {
                    GetProcAddress(base as _, c"__XMemAllocationHooks__".as_ptr().cast())
                }
                .map_or(0, |f| f as usize);
                tracing::debug!(found = at != 0, "xmem allocation hooks: looked up");
                at
            }),
            None => 0,
        },
    };
    if at == 0 {
        return [0; 2];
    }
    // SAFETY: the export is two routine pointers.
    unsafe { (at as *const [usize; 2]).read() }
}

pub extern "system" fn XMemAlloc(size: usize, attributes: u64) -> *mut c_void {
    match hooks()[0] {
        0 => XMemAllocDefault(size, attributes),
        hook => {
            // SAFETY: app own routine of this type.
            let alloc: AllocRoutine = unsafe { std::mem::transmute(hook) };
            alloc(size, attributes)
        }
    }
}

pub extern "system" fn XMemFree(address: *mut c_void, attributes: u64) {
    match hooks()[1] {
        0 => XMemFreeDefault(address, attributes),
        hook => {
            // SAFETY: app own routine of this type.
            let free: FreeRoutine = unsafe { std::mem::transmute(hook) };
            free(address, attributes)
        }
    }
}

pub extern "system" fn XMemAllocDefault(size: usize, attributes: u64) -> *mut c_void {
    if attributes & ALLOC_32BIT != 0 {
        return XMemVirtualAlloc(
            std::ptr::null_mut(),
            size,
            MEM_RESERVE | MEM_COMMIT,
            GRAPHICS | ADDRESS_32BIT,
            PAGE_READWRITE,
        );
    }
    let Some(layout) = layout(size, attributes) else {
        return std::ptr::null_mut();
    };

    // SAFETY: the layout has a non-zero size.
    let block = unsafe { alloc(layout) };
    if block.is_null() {
        return block.cast();
    }
    // SAFETY: the block holds the alignment (at least the header) and then

    unsafe {
        let user = block.add(layout.align());
        user.sub(HEADER)
            .cast::<[usize; 2]>()
            .write([layout.size(), layout.align()]);
        user.cast()
    }
}

pub extern "system" fn XMemFreeDefault(address: *mut c_void, attributes: u64) {
    if address.is_null() {
        return;
    }
    // SAFETY: the address came from `XMemAlloc` with these attributes: a

    unsafe {
        if attributes & ALLOC_32BIT != 0 {
            VirtualFree(address, 0, MEM_RELEASE);
            return;
        }
        let user = address.cast::<u8>();
        let [size, align] = user.sub(HEADER).cast::<[usize; 2]>().read();
        dealloc(
            user.sub(align),
            Layout::from_size_align_unchecked(size, align),
        );
    }
}

pub extern "system" fn XMemIsToolsMemAvailable() -> BOOL {
    0
}

pub(in crate::Runtime::Modules::XMem) const PAGE: usize = 64 << 10;

pub(in crate::Runtime::Modules::XMem) struct Section(
    pub(in crate::Runtime::Modules::XMem) HANDLE,
    pub(in crate::Runtime::Modules::XMem) Box<[std::sync::atomic::AtomicU64]>,
    pub(in crate::Runtime::Modules::XMem) usize,
    pub(in crate::Runtime::Modules::XMem) Mutex<Places>,
    pub(in crate::Runtime::Modules::XMem) bool,
);

pub(in crate::Runtime::Modules::XMem) static ALIAS_POOL_PAGES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub(in crate::Runtime::Modules::XMem) static ALIAS_POOL_TOUCHED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn alias_pool_pages(count: usize) {
    ALIAS_POOL_PAGES.store(count, std::sync::atomic::Ordering::Relaxed);
    use windows_sys::Win32::Foundation::{EXCEPTION_ACCESS_VIOLATION, NTSTATUS};
    use windows_sys::Win32::System::Diagnostics::Debug::{
        AddVectoredExceptionHandler, EXCEPTION_CONTINUE_EXECUTION, EXCEPTION_CONTINUE_SEARCH,
        EXCEPTION_POINTERS,
    };
    unsafe extern "system" fn touched(info: *mut EXCEPTION_POINTERS) -> i32 {
        // SAFETY: the system passes the exception being dispatched.
        let r = unsafe { &*(*info).ExceptionRecord };
        if r.ExceptionCode != EXCEPTION_ACCESS_VIOLATION as NTSTATUS
            || r.NumberParameters < 2
            || r.ExceptionInformation[0] > 1
        {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        let at = r.ExceptionInformation[1];

        use windows_sys::Win32::System::Memory::{MEM_MAPPED, VirtualQuery};
        let page = at & !0xFFF;
        // SAFETY: MEMORY_BASIC_INFORMATION is plain data.
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: queries the process's own address space into `info`.
        let known = unsafe {
            VirtualQuery(
                page as *const c_void,
                &mut info,
                size_of::<MEMORY_BASIC_INFORMATION>(),
            )
        } != 0;
        if !known || info.Type != MEM_MAPPED || info.State != MEM_RESERVE {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        // SAFETY: a reserved page of a view of the pool's reserved section.

        if unsafe { VirtualAlloc(page as *const c_void, 0x1000, MEM_COMMIT, PAGE_READWRITE) }
            .is_null()
        {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        let n = ALIAS_POOL_TOUCHED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        if n <= 8 || n.is_power_of_two() {
            tracing::warn!(
                n,
                at = format_args!("{at:#x}"),
                code = format_args!("{:#x}", r.ExceptionAddress as usize),
                write = r.ExceptionInformation[0] == 1,
                "alias pool: the title accessed its memory, the page committed"
            );
        }
        EXCEPTION_CONTINUE_EXECUTION
    }
    static ONCE: std::sync::Once = std::sync::Once::new();
    // SAFETY: a handler that reads the record it is given and commits

    ONCE.call_once(|| unsafe {
        AddVectoredExceptionHandler(1, Some(touched));
    });
}

#[derive(Default)]
pub(in crate::Runtime::Modules::XMem) struct Places {
    pub(in crate::Runtime::Modules::XMem) taken: Vec<u64>,
    pub(in crate::Runtime::Modules::XMem) next: usize,
}
