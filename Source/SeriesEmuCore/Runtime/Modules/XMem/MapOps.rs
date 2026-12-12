use super::*;

pub(in crate::Runtime::Modules::XMem) fn join(physical: &mut Physical, base: usize, len: usize) -> bool {
    if physical.placeholders.exact(base, len) {
        return true;
    }
    for edge in [base, base + len - PAGE] {
        // SAFETY: splits a placeholder around one page (failing harmlessly

        let split = crate::Graphics::mapping_call_of(
            crate::Graphics::MappingCall::Split,
            || unsafe {
                VirtualFree(
                    edge as *mut c_void,
                    PAGE,
                    MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER,
                ) != 0
            },
            |&split| split,
        );
        if split {
            physical.placeholders.split(edge, PAGE);
        }
    }
    // SAFETY: joins placeholders that lie side by side over exactly the

    let joined = crate::Graphics::mapping_call_of(
        crate::Graphics::MappingCall::Split,
        || unsafe {
            VirtualFree(
                base as *mut c_void,
                len,
                MEM_RELEASE | MEM_COALESCE_PLACEHOLDERS,
            ) != 0
        },
        |&joined| joined,
    );
    if joined {
        physical.placeholders.one(base, len);
    }
    joined
}

pub(in crate::Runtime::Modules::XMem) fn map(
    physical: &mut Physical,
    base: usize,
    len: usize,
    slice: Slice,
    fresh: (usize, usize),
) -> bool {
    // SAFETY: maps the section in place of the placeholder that is exactly

    let replace = || {
        crate::Graphics::mapping_call(false, || unsafe {
            MapViewOfFile3(
                slice.section.0,
                GetCurrentProcess(),
                base as *const c_void,
                (slice.index * PAGE) as u64,
                len,
                MEM_REPLACE_PLACEHOLDER,
                PAGE_READWRITE,
                std::ptr::null_mut(),
                0,
            )
        })
    };

    let mut view = MEMORY_MAPPED_VIEW_ADDRESS {
        Value: std::ptr::null_mut(),
    };
    if physical.placeholders.exact(base, len) {
        crate::Graphics::mapping_note(4, 1);
        view = replace();
        if view.Value as usize != base {
            crate::Graphics::mapping_note(5, 1);
            physical.placeholders.forget(base, len);
        }
    }
    if view.Value as usize != base {
        // SAFETY: splits the placeholder around the range (failing

        let split = crate::Graphics::mapping_call_of(
            crate::Graphics::MappingCall::Split,
            || unsafe {
                VirtualFree(
                    base as *mut c_void,
                    len,
                    MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER,
                ) != 0
            },
            |&split| split,
        );
        if split {
            physical.placeholders.split(base, len);
        }
        view = replace();
    }

    if view.Value as usize != base && len > PAGE && join(physical, base, len) {
        view = replace();
    }

    if view.Value as usize != base && len > PAGE {
        crate::Graphics::title_memory_view_short(crate::Graphics::ViewShort::Placeholders, len / PAGE);
        return (0..len / PAGE).all(|k| {
            let slice = Slice {
                index: slice.index + k,
                section: slice.section.clone(),
            };
            map(physical, base + k * PAGE, PAGE, slice, fresh)
        });
    }
    if view.Value as usize != base {
        tracing::warn!(
            address = format_args!("{base:#x}"),
            len,
            error = %std::io::Error::last_os_error(),
            "physical pages: mapping failed"
        );
        return false;
    }

    physical.placeholders.forget(base, len);
    if !commit(base, len, &slice) {
        // SAFETY: the view just mapped, back to a placeholder.
        if unsafe { UnmapViewOfFile2(GetCurrentProcess(), view, MEM_PRESERVE_PLACEHOLDER) } != 0 {
            physical.placeholders.one(base, len);
        }
        return false;
    }

    let (from, to) = (
        fresh.0.clamp(base, base + len),
        fresh.1.clamp(base, base + len),
    );
    if from < to {
        crate::Graphics::title_memory_remapped(from, to - from);
    }

    crate::Graphics::title_memory_view(
        base,
        len,
        slice.section.0 as usize,
        (slice.index * PAGE) as u64,
    );
    physical.views.insert(base, (len, slice));
    crate::Graphics::title_memory_view_call(true, len / PAGE, physical.views.len());
    true
}

pub(in crate::Runtime::Modules::XMem) fn commit(base: usize, len: usize, slice: &Slice) -> bool {
    use std::sync::atomic::Ordering::{Acquire, Release};
    let pages = slice.index..slice.index + len.div_ceil(PAGE);
    if slice.section.4 {
        return true;
    }
    let committed = &slice.section.1;
    if pages
        .clone()
        .all(|i| committed[i / 64].load(Acquire) >> (i % 64) & 1 != 0)
    {
        return true;
    }
    // SAFETY: `[base, base + len)` is a view of a reserved section.
    if !unsafe { VirtualAlloc(base as *const c_void, len, MEM_COMMIT, PAGE_READWRITE) }.is_null() {
        for i in pages {
            committed[i / 64].fetch_or(1 << (i % 64), Release);
        }
        return true;
    }
    let error = std::io::Error::last_os_error();
    if error.raw_os_error() == Some(ERROR_COMMITMENT_LIMIT as i32) {
        let mut info = PERFORMANCE_INFORMATION {
            cb: size_of::<PERFORMANCE_INFORMATION>() as u32,
            ..Default::default()
        };
        // SAFETY: the buffer and size describe a writable PERFORMANCE_INFORMATION.
        let queried = unsafe { K32GetPerformanceInfo(&mut info, info.cb) } != 0;
        crate::Execution::log_crash(&commit_limit_message(len, &error, queried.then_some(&info)));
    } else {
        tracing::warn!(len, %error, "physical pages: committing failed");
    }
    false
}

pub(in crate::Runtime::Modules::XMem) fn commit_limit_message(
    len: usize,
    error: &std::io::Error,
    info: Option<&PERFORMANCE_INFORMATION>,
) -> String {
    let mut message = format!(
        "SeriesEmu: Windows commit limit reached while committing {len} bytes of physical pages: {error}.\n"
    );
    if let Some(info) = info {
        use std::fmt::Write;

        let committed = info.CommitTotal * info.PageSize / MIB;
        let limit = info.CommitLimit * info.PageSize / MIB;
        let _ = writeln!(
            message,
            "System commit: {committed} MiB of {limit} MiB in use."
        );
    }
    message.push_str(
        "Close other applications or increase the Windows paging file size, then retry.\n",
    );
    message
}

pub(in crate::Runtime::Modules::XMem) fn reach(physical: &Physical, base: usize, len: usize) -> (usize, usize) {
    let end = base.saturating_add(len);
    if len == 0 {
        return (base, end);
    }
    let mut reach = (base, end);

    if let Some((&at, &(size, _))) = physical.views.range(..=base).next_back()
        && at + size > base
    {
        reach = (at, end.max(at + size));
    }
    if let Some((&at, &(size, _))) = physical.views.range(base + 1..end).next_back() {
        reach.1 = reach.1.max(at + size);
    }
    reach
}

pub(in crate::Runtime::Modules::XMem) fn unmap(physical: &mut Physical, base: usize, len: usize) {
    if len == 0 {
        return;
    }
    let end = base + len;

    let first = physical
        .views
        .range(..=base)
        .next_back()
        .filter(|(at, (size, _))| *at + size > base)
        .map(|(at, _)| *at);
    let hit: Vec<usize> = first
        .into_iter()
        .chain(physical.views.range(base + 1..end).map(|(at, _)| *at))
        .collect();
    for at in hit {
        let Some((size, slice)) = physical.views.remove(&at) else {
            continue;
        };

        let (gone, gone_end) = (at.max(base), (at + size).min(end));
        crate::Graphics::title_memory_remapped(gone, gone_end - gone);
        if at < gone {
            crate::Graphics::title_memory_view_again(at, gone - at);
        }
        if gone_end < at + size {
            crate::Graphics::title_memory_view_again(gone_end, at + size - gone_end);
        }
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
        let again = base.saturating_sub(at) + (at + size).saturating_sub(end);
        if again > 0 {
            crate::Graphics::title_memory_view_cut(again / PAGE);
        }
        if at < base {
            map(physical, at, base - at, slice.clone(), (at, at));
        }
        if at + size > end {
            let index = slice.index + (end - at) / PAGE;
            map(
                physical,
                end,
                at + size - end,
                Slice { index, ..slice },
                (end, end),
            );
        }
    }
}

#[repr(C)]
#[derive(Debug, Default)]
pub struct WorkingSet {
    pub title_limit: usize,
    pub title_used: usize,
    pub tools_limit: usize,
    pub tools_used: usize,
    pub stack_used: u32,
    pub physical_pages: u32,
    pub gpu_optimal_limit: usize,
    pub gpu_optimal_used: usize,
    pub tools_gpu_optimal_limit: usize,
    pub tools_gpu_optimal_used: usize,
    pub kernel_pool_used: u32,
    pub kernel_pool_limit: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::Runtime::Modules::XMem) enum TitleMemoryMode {
    Capped,

    Process,
}

pub(in crate::Runtime::Modules::XMem) fn parse_title_memory_mode(raw: Option<&str>) -> TitleMemoryMode {
    match raw.map(str::trim) {
        Some(v) if v.eq_ignore_ascii_case("process") => TitleMemoryMode::Process,
        _ => TitleMemoryMode::Capped,
    }
}

pub(in crate::Runtime::Modules::XMem) fn title_memory_mode() -> TitleMemoryMode {
    static MODE: OnceLock<TitleMemoryMode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let raw = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            .ok()
            .filter(|v| !v.trim().is_empty())
            .or_else(|| {
                Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
                    .ok()
                    .filter(|v| !v.trim().is_empty())
            });
        let mode = parse_title_memory_mode(raw.as_deref());
        if mode == TitleMemoryMode::Process {
            tracing::info!(
                "title memory: reporting raw process commit"
            );
        }
        mode
    })
}

pub(in crate::Runtime::Modules::XMem) fn clamped_title_used(raw_commit: usize, limit: usize, mode: TitleMemoryMode) -> usize {
    match mode {
        TitleMemoryMode::Process => raw_commit,
        TitleMemoryMode::Capped => raw_commit.min(limit / 100 * 85),
    }
}

pub extern "system" fn XMemGetWorkingSetStatistics(_which: u32, out: *mut WorkingSet) -> BOOL {
    if out.is_null() {
        return 0;
    }
    let mut counters = PROCESS_MEMORY_COUNTERS {
        cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ..Default::default()
    };
    // SAFETY: our own process and a sized structure.
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) };
    let (gpu_optimal, standard) = crate::Graphics::ConsoleModel::current().title_memory();
    let title_limit = (gpu_optimal + standard).saturating_sub(TRANSFERRED.load(Ordering::Relaxed));
    let raw_commit = counters.PagefileUsage;
    let title_used = clamped_title_used(raw_commit, title_limit, title_memory_mode());
    let stats = WorkingSet {
        title_limit,
        title_used,
        gpu_optimal_limit: gpu_optimal,
        ..Default::default()
    };

    static ASKED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let asked = ASKED.fetch_add(1, Ordering::Relaxed);
    if asked.is_multiple_of(1024) {
        tracing::debug!(
            asked = asked + 1,
            which = _which,
            limit_mb = stats.title_limit >> 20,
            used_mb = stats.title_used >> 20,
            raw_commit_mb = raw_commit >> 20,
            "title memory: the title asked how much it uses"
        );
    }
    // SAFETY: checked non-null; the title passes room for the structure.
    unsafe { out.write(stats) };
    1
}

pub extern "system" fn XMemTransferMemory(kind: u32, size: usize) -> BOOL {
    const TITLE_TO_SYSTEM: u32 = 0;
    tracing::debug!(kind, size, "XMemTransferMemory: called");
    if size == 0 {
        return 1;
    }
    let Some(size) = size.checked_next_multiple_of(2 * MIB) else {
        return 0;
    };
    let standard = crate::Graphics::ConsoleModel::current().title_memory().1;
    let moved = kind == TITLE_TO_SYSTEM
        && TRANSFERRED
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |t| {
                t.checked_add(size).filter(|&t| t <= standard)
            })
            .is_ok();
    moved.into()
}

pub(crate) fn module() -> HleModule {
    reserve_low_spare();
    crate::Graphics::Regions::mapped_pages_from(mapped_pages);
    HleModule {
        name: "xmem",
        dlls: &["xmem.dll"],
        exports: vec![
            hle_export!(XMemAlloc),
            hle_export!(XMemFree),
            hle_export!(XMemAllocDefault),
            hle_export!(XMemFreeDefault),
            hle_export!(XMemIsToolsMemAvailable),
            hle_export!(XMemAllocatePhysicalPages),
            hle_export!(XMemFreePhysicalPages),
            hle_export!(XMemMapPhysicalPages),
            hle_export!(XMemMapPhysicalPagesScatter),
            hle_export!(XMemVirtualAlloc),
            hle_export!(XMemVirtualQuery),
            hle_export!(XMemGetWorkingSetStatistics),
            hle_export!(XMemTransferMemory),
        ],
    }
}
