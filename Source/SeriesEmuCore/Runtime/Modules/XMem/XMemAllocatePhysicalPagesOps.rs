use super::*;

impl Section {
    pub(in crate::Runtime::Modules::XMem) fn take(&self, wanted: Option<usize>) -> usize {
        let n = self.2 / PAGE;
        let mut places = self.3.lock().unwrap_or_else(|e| e.into_inner());
        if places.taken.is_empty() {
            places.taken = vec![0; n.div_ceil(64)];
        }
        let free = |places: &Places, i: usize| places.taken[i / 64] >> (i % 64) & 1 == 0;
        let at = match wanted.filter(|&i| i < n && free(&places, i)) {
            Some(i) => i,
            None => {
                while places.next < n && !free(&places, places.next) {
                    places.next += 1;
                }
                places.next.min(n.saturating_sub(1))
            }
        };
        places.taken[at / 64] |= 1 << (at % 64);
        at
    }
}

// SAFETY: a section handle may be used from any thread.
unsafe impl Send for Section {}

// SAFETY: as above.
unsafe impl Sync for Section {}

impl Drop for Section {
    fn drop(&mut self) {
        // SAFETY: our handle; views keep the section alive on their own.
        unsafe { CloseHandle(self.0) };
    }
}

#[derive(Clone)]
pub(in crate::Runtime::Modules::XMem) struct Slice {
    pub(in crate::Runtime::Modules::XMem) section: Arc<Section>,
    pub(in crate::Runtime::Modules::XMem) index: usize,
}

pub(in crate::Runtime::Modules::XMem) struct Page {
    pub(in crate::Runtime::Modules::XMem) section: Arc<Section>,
    pub(in crate::Runtime::Modules::XMem) place: Option<usize>,
}

#[derive(Default)]
pub(in crate::Runtime::Modules::XMem) struct Physical {
    pub(in crate::Runtime::Modules::XMem) next_page: usize,
    pub(in crate::Runtime::Modules::XMem) pages: HashMap<usize, Page>,

    pub(in crate::Runtime::Modules::XMem) reservations: BTreeMap<usize, usize>,

    pub(in crate::Runtime::Modules::XMem) views: BTreeMap<usize, (usize, Slice)>,

    pub(in crate::Runtime::Modules::XMem) placeholders: Placeholders,
}

#[derive(Default)]
pub(in crate::Runtime::Modules::XMem) struct Placeholders(pub(in crate::Runtime::Modules::XMem) BTreeMap<usize, usize>);

impl Placeholders {
    pub(in crate::Runtime::Modules::XMem) fn exact(&self, base: usize, len: usize) -> bool {
        self.0.get(&base) == Some(&len)
    }

    pub(in crate::Runtime::Modules::XMem) fn forget(&mut self, base: usize, len: usize) {
        let end = base + len;
        if let Some((&at, &size)) = self.0.range(..base).next_back()
            && at + size > base
        {
            self.0.remove(&at);
        }
        let inside: Vec<usize> = self.0.range(base..end).map(|(&at, _)| at).collect();
        for at in inside {
            self.0.remove(&at);
        }
    }

    pub(in crate::Runtime::Modules::XMem) fn one(&mut self, base: usize, len: usize) {
        self.forget(base, len);
        self.0.insert(base, len);
    }

    pub(in crate::Runtime::Modules::XMem) fn split(&mut self, base: usize, len: usize) {
        let end = base + len;
        let holder = self
            .0
            .range(..=base)
            .next_back()
            .map(|(&at, &size)| (at, at + size))
            .filter(|&(_, past)| past >= end);
        self.one(base, len);
        if let Some((at, past)) = holder {
            if at < base {
                self.0.insert(at, base - at);
            }
            if past > end {
                self.0.insert(end, past - end);
            }
        }
    }
}

impl Physical {
    pub(in crate::Runtime::Modules::XMem) fn slice(&mut self, page: usize, wanted: Option<usize>) -> Option<Slice> {
        let p = self.pages.get_mut(&page)?;
        let index = match p.place {
            Some(index) => index,
            None => {
                let index = p.section.take(wanted);
                p.place = Some(index);
                index
            }
        };
        Some(Slice {
            section: p.section.clone(),
            index,
        })
    }

    pub(in crate::Runtime::Modules::XMem) fn placed(&self, page: usize) -> Option<Slice> {
        let p = self.pages.get(&page)?;
        Some(Slice {
            section: p.section.clone(),
            index: p.place?,
        })
    }

    pub(in crate::Runtime::Modules::XMem) fn wanted(&self, address: usize) -> Option<usize> {
        let (&base, &len) = self.reservations.range(..=address).next_back()?;
        (address < base + len).then(|| (address - base) / PAGE)
    }
}

pub(in crate::Runtime::Modules::XMem) static PHYSICAL: LazyLock<Mutex<Physical>> = LazyLock::new(|| {
    Mutex::new(Physical {
        next_page: 0x10_0000,
        ..Default::default()
    })
});

pub(in crate::Runtime::Modules::XMem) fn physical() -> MutexGuard<'static, Physical> {
    PHYSICAL.lock().unwrap_or_else(|e| e.into_inner())
}

pub(in crate::Runtime::Modules::XMem) const LAZY_COMMIT_UNDER_RAM: u64 = 20 << 30;

pub(in crate::Runtime::Modules::XMem) fn parse_lazy_commit(raw: Option<&str>, total_phys_bytes: u64) -> bool {
    if let Some(v) = raw {
        let t = v.trim();
        if t.eq_ignore_ascii_case("0")
            || t.eq_ignore_ascii_case("off")
            || t.eq_ignore_ascii_case("false")
        {
            return false;
        }
        if t.eq_ignore_ascii_case("1")
            || t.eq_ignore_ascii_case("on")
            || t.eq_ignore_ascii_case("true")
        {
            return true;
        }
    }
    total_phys_bytes > 0 && total_phys_bytes < LAZY_COMMIT_UNDER_RAM
}

pub(in crate::Runtime::Modules::XMem) fn lazy_commit_on_low_ram() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let env_raw = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            .ok()
            .or_else(|| Err::<String, std::env::VarError>(std::env::VarError::NotPresent).ok());
        // SAFETY: zero-initialized PERFORMANCE_INFORMATION with cb set.
        let mut perf: PERFORMANCE_INFORMATION = unsafe { std::mem::zeroed() };
        perf.cb = size_of::<PERFORMANCE_INFORMATION>() as u32;
        let total_phys = if unsafe { K32GetPerformanceInfo(&mut perf, perf.cb) } != 0 {
            (perf.PhysicalTotal as u64).saturating_mul(perf.PageSize as u64)
        } else {
            0
        };
        let on = parse_lazy_commit(env_raw.as_deref(), total_phys);
        if on {
            tracing::info!(
                total_ram_mb = total_phys >> 20,
                "xmem: lazy SEC_RESERVE enabled for physical page sections on <20 GiB RAM"
            );
        }
        on
    })
}

pub extern "system" fn XMemAllocatePhysicalPages(
    flags: u64,
    count: *mut usize,
    pages: *mut usize,
) -> BOOL {
    if count.is_null() || pages.is_null() {
        return 0;
    }
    // SAFETY: checked non-null.
    let n = unsafe { *count };
    let Some(size) = n.checked_mul(PAGE).filter(|&s| s > 0) else {
        return 0;
    };

    let make = |kind| {
        // SAFETY: plain section creation.
        unsafe {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                std::ptr::null(),
                PAGE_READWRITE | kind,
                (size as u64 >> 32) as u32,
                size as u32,
                std::ptr::null(),
            )
        }
    };
    let pool = n == ALIAS_POOL_PAGES.load(std::sync::atomic::Ordering::Relaxed);
    let lazy = pool || lazy_commit_on_low_ram();
    let mut handle = if lazy {
        make(SEC_RESERVE)
    } else {
        make(SEC_COMMIT)
    };
    let whole = !lazy && !handle.is_null();
    if !whole && !lazy {
        let error = std::io::Error::last_os_error();
        tracing::warn!(
            n,
            %error,
            "physical pages: a section could not be committed whole, made reserved with its pages committed as they are mapped"
        );
        handle = make(SEC_RESERVE);
    }
    if handle.is_null() {
        let error = std::io::Error::last_os_error();
        tracing::warn!(n, %error, "XMemAllocatePhysicalPages: failed");
        // SAFETY: checked non-null.
        unsafe { count.write(0) };
        return 0;
    }
    tracing::debug!(
        n,
        flags = format_args!("{flags:#x}"),
        "XMemAllocatePhysicalPages: allocated"
    );

    let committed = (0..n.div_ceil(64))
        .map(|_| std::sync::atomic::AtomicU64::new(if whole { u64::MAX } else { 0 }))
        .collect();
    let section = Arc::new(Section(handle, committed, size, Mutex::default(), pool));
    let mut physical = physical();
    let first = physical.next_page;
    physical.next_page += n * FRAMES;
    for index in 0..n {
        let number = first + index * FRAMES;
        physical.pages.insert(
            number,
            Page {
                section: section.clone(),
                place: None,
            },
        );
        // SAFETY: the title passes room for `n` page numbers.
        unsafe { pages.add(index).write(number) };
    }
    1
}

pub(in crate::Runtime::Modules::XMem) const FRAMES: usize = PAGE >> 12;

pub extern "system" fn XMemFreePhysicalPages(n: usize, pages: *const usize) -> BOOL {
    if pages.is_null() {
        return 0;
    }
    let mut physical = physical();
    for i in 0..n {
        // SAFETY: the title passes `n` page numbers.
        physical.pages.remove(&unsafe { *pages.add(i) });
    }
    1
}

pub extern "system" fn XMemMapPhysicalPages(
    address: *mut c_void,
    n: usize,
    pages: *const usize,
) -> *mut c_void {
    let base = address as usize;
    let mut physical = physical();

    if !pages.is_null() && n > 0 {
        // SAFETY: the title passes `n` page numbers.
        let wanted = unsafe { std::slice::from_raw_parts(pages, n) };
        if shown_already(&physical, base, wanted) {
            crate::Graphics::mapping_note(3, n as u64);
            return address;
        }
    }

    let (from, to) = reach(&physical, base, n * PAGE);
    let (from, to) = if pages.is_null() {
        (from, to)
    } else {
        joins(&physical, from, to)
    };
    let _changing = crate::Graphics::title_memory_remapping(from, to - from);
    unmap(&mut physical, base, n * PAGE);
    if pages.is_null() {
        return address;
    }
    // SAFETY: the title passes `n` page numbers.
    let pages = unsafe { std::slice::from_raw_parts(pages, n) };

    let wanted = physical.wanted(base);
    for (k, page) in pages.iter().enumerate() {
        physical.slice(*page, wanted.map(|w| w + k));
    }
    let mut i = 0;
    while i < n {
        let Some(first) = physical.placed(pages[i]) else {
            tracing::warn!(page = pages[i], "XMemMapPhysicalPages: unknown page");
            return std::ptr::null_mut();
        };

        let run = 1 + pages[i + 1..]
            .iter()
            .zip(1..)
            .take_while(|&(page, k)| {
                physical.placed(*page).is_some_and(|s| {
                    Arc::ptr_eq(&s.section, &first.section) && s.index == first.index + k
                })
            })
            .count();
        if let Some(next) = pages.get(i + run).and_then(|page| physical.placed(*page)) {
            let why = if Arc::ptr_eq(&next.section, &first.section) {
                crate::Graphics::ViewShort::Place
            } else {
                crate::Graphics::ViewShort::Section
            };
            crate::Graphics::title_memory_view_short(why, 1);
        }
        if !map_joined(&mut physical, base + i * PAGE, run * PAGE, first) {
            return std::ptr::null_mut();
        }
        i += run;
    }
    address
}

pub(in crate::Runtime::Modules::XMem) fn mapped_pages(from: usize, to: usize, out: &mut Vec<(usize, [usize; 2])>) -> bool {
    let physical = match PHYSICAL.try_lock() {
        Ok(physical) => physical,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return false,
    };
    let first = physical
        .views
        .range(..=from)
        .next_back()
        .filter(|(base, (len, _))| **base + len > from)
        .map_or(from, |(&base, _)| base);
    for (&base, (len, slice)) in physical.views.range(first..to) {
        let section = Arc::as_ptr(&slice.section) as usize;
        let mut at = if base < from {
            base + (from - base).next_multiple_of(PAGE)
        } else {
            base
        };
        while at < (base + len).min(to) {
            out.push((at, [section, slice.index + (at - base) / PAGE]));
            at += PAGE;
        }
    }
    true
}

pub(in crate::Runtime::Modules::XMem) fn shown_already(physical: &Physical, base: usize, pages: &[usize]) -> bool {
    pages.iter().enumerate().all(|(k, page)| {
        let at = base + k * PAGE;
        let Some(want) = physical.placed(*page) else {
            return false;
        };
        physical
            .views
            .range(..=at)
            .next_back()
            .filter(|(start, (size, _))| at < *start + size)
            .is_some_and(|(start, (_, slice))| {
                Arc::ptr_eq(&slice.section, &want.section)
                    && slice.index + (at - start) / PAGE == want.index
            })
    })
}

pub extern "system" fn XMemMapPhysicalPagesScatter(
    addresses: *const *mut c_void,
    n: usize,
    pages: *const usize,
) -> BOOL {
    if addresses.is_null() {
        return 0;
    }


    // SAFETY: the title passes `n` addresses and, unless null, `n` pages.
    let address = |i: usize| unsafe { *addresses.add(i) };
    // SAFETY: as above.
    let clear = |i: usize| pages.is_null() || unsafe { *pages.add(i) } == 0;

    let shown: Vec<bool> = {
        let physical = physical();
        (0..n)
            .map(|i| {
                // SAFETY: inside app `n` pages.
                !clear(i)
                    && shown_already(&physical, address(i) as usize, unsafe {
                        std::slice::from_raw_parts(pages.add(i), 1)
                    })
            })
            .collect()
    };
    let mut i = 0;
    while i < n {
        if shown[i] {
            crate::Graphics::mapping_note(3, 1);
            i += 1;
            continue;
        }
        let mut run = 1;
        while i + run < n
            && !shown[i + run]
            && address(i + run) as usize == address(i) as usize + run * PAGE
            && clear(i + run) == clear(i)
        {
            run += 1;
        }
        // SAFETY: inside app `n` pages.
        let page = if clear(i) {
            std::ptr::null()
        } else {
            unsafe { pages.add(i) }
        };
        if XMemMapPhysicalPages(address(i), run, page).is_null() {
            return 0;
        }
        i += run;
    }
    1
}

pub(in crate::Runtime::Modules::XMem) const VIEW_MOST: usize = 64 * PAGE;

pub(in crate::Runtime::Modules::XMem) fn map_joined(physical: &mut Physical, mut base: usize, mut len: usize, mut slice: Slice) -> bool {
    let fresh = (base, base + len);
    let mut joined = 0;
    if let Some((&at, (size, s))) = physical.views.range(..base).next_back()
        && at + size == base
        && size + len <= VIEW_MOST
        && Arc::ptr_eq(&s.section, &slice.section)
        && s.index + size / PAGE == slice.index
    {
        let (size, s) = (*size, s.clone());
        lift(physical, at);
        (base, len, slice) = (at, len + size, s);
        joined += 1;
    }
    if let Some((size, s)) = physical.views.get(&(base + len))
        && size + len <= VIEW_MOST
        && Arc::ptr_eq(&s.section, &slice.section)
        && s.index == slice.index + len / PAGE
    {
        let size = *size;
        lift(physical, base + len);
        len += size;
        joined += 1;
    }
    if joined > 0 {
        crate::Graphics::title_memory_view_short(crate::Graphics::ViewShort::Joined, joined);

        join(physical, base, len);
    }
    map(physical, base, len, slice, fresh)
}

pub(in crate::Runtime::Modules::XMem) fn joins(physical: &Physical, from: usize, to: usize) -> (usize, usize) {
    let mut reach = (from, to);
    if let Some((&at, &(size, _))) = physical.views.range(..from).next_back()
        && at + size == from
        && size < VIEW_MOST
    {
        reach.0 = at;
    }
    if let Some(&(size, _)) = physical.views.get(&to)
        && size < VIEW_MOST
    {
        reach.1 = to + size;
    }
    reach
}

pub(in crate::Runtime::Modules::XMem) fn lift(physical: &mut Physical, at: usize) {
    let Some((size, _)) = physical.views.remove(&at) else {
        return;
    };
    crate::Graphics::title_memory_view_again(at, size);
    // SAFETY: a view we mapped; it becomes a placeholder again.
    let unmapped = crate::Graphics::mapping_call(true, || unsafe {
        UnmapViewOfFile2(
            GetCurrentProcess(),
            MEMORY_MAPPED_VIEW_ADDRESS {
                Value: at as *mut c_void,
            },
            MEM_PRESERVE_PLACEHOLDER,
        )
    });
    if unmapped != 0 {
        physical.placeholders.one(at, size);
    }
    crate::Graphics::title_memory_view_call(false, size / PAGE, physical.views.len());
}
