use super::*;

pub fn prefer_submit_p_cores() -> bool {
    if mode() != Mode::Hybrid {
        return false;
    }
    let topo = topology();
    if !topo.is_hybrid {
        return false;
    }
    let target = if topo.p_core_physical_count >= 4 && !topo.p_core_primary_sets.is_empty() {
        topo.p_core_primary_sets.as_slice()
    } else {
        topo.p_core_sets.as_slice()
    };
    apply_selected_cpu_sets(current_thread(), target)
}

pub fn hint_e_cores() -> bool {
    let Some(sets) = background_offload_sets() else {
        return false;
    };
    apply_selected_cpu_sets(current_thread(), sets)
}

pub(in crate::Runtime::Modules::Placement) fn hint_background_worker() {
    let _ = hint_e_cores();
}

pub(in crate::Runtime::Modules::Placement) static PROTECTED_TIDS: Mutex<BTreeSet<u32>> = Mutex::new(BTreeSet::new());

pub(in crate::Runtime::Modules::Placement) fn register_protected_tid(tid: u32) {
    if tid != 0 {
        PROTECTED_TIDS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(tid);
    }
}

pub(in crate::Runtime::Modules::Placement) fn is_protected_tid(tid: u32) -> bool {
    PROTECTED_TIDS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains(&tid)
}

/// The thread ids the title made or runs on (for profile).
pub(crate) fn title_tids() -> Vec<u32> {
    PROTECTED_TIDS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .copied()
        .collect()
}

pub(in crate::Runtime::Modules::Placement) fn current_thread_id() -> u32 {
    host!("kernel32.dll", "GetCurrentThreadId": extern "system" fn() -> u32)()
}

pub(in crate::Runtime::Modules::Placement) fn thread_id_of(thread: *mut c_void) -> u32 {
    if thread.is_null() {
        return 0;
    }
    host!("kernel32.dll", "GetThreadId": extern "system" fn(*mut c_void) -> u32)(thread)
}

#[repr(C)]
#[derive(Default)]
pub(in crate::Runtime::Modules::Placement) struct RawThreadEntry32 {
    pub(in crate::Runtime::Modules::Placement) dw_size: u32,
    pub(in crate::Runtime::Modules::Placement) cnt_usage: u32,
    pub(in crate::Runtime::Modules::Placement) th32_thread_id: u32,
    pub(in crate::Runtime::Modules::Placement) th32_owner_process_id: u32,
    pub(in crate::Runtime::Modules::Placement) tp_base_pri: i32,
    pub(in crate::Runtime::Modules::Placement) tp_delta_pri: i32,
    pub(in crate::Runtime::Modules::Placement) dw_flags: u32,
}

const _: () = assert!(size_of::<RawThreadEntry32>() == 28);

pub(in crate::Runtime::Modules::Placement) type CreateToolhelp32SnapshotFn = extern "system" fn(u32, u32) -> *mut c_void;

pub(in crate::Runtime::Modules::Placement) type Thread32WalkFn = extern "system" fn(*mut c_void, *mut RawThreadEntry32) -> i32;

pub(in crate::Runtime::Modules::Placement) type OpenThreadFn = extern "system" fn(u32, i32, u32) -> *mut c_void;

pub(in crate::Runtime::Modules::Placement) type CloseHandleFn = extern "system" fn(*mut c_void) -> i32;

pub(in crate::Runtime::Modules::Placement) type GetThreadPriorityFn = extern "system" fn(*mut c_void) -> i32;

pub(in crate::Runtime::Modules::Placement) type GetThreadDescriptionFn = extern "system" fn(*mut c_void, *mut *mut u16) -> i32;

pub(in crate::Runtime::Modules::Placement) type LocalFreeFn = extern "system" fn(*mut c_void) -> *mut c_void;

pub(in crate::Runtime::Modules::Placement) type NtQueryInformationThreadFn =
    extern "system" fn(*mut c_void, u32, *mut c_void, u32, *mut u32) -> i32;

pub(in crate::Runtime::Modules::Placement) type GetModuleHandleExWFn = extern "system" fn(u32, *const c_void, *mut *mut c_void) -> i32;

pub(in crate::Runtime::Modules::Placement) type GetModuleFileNameWFn = extern "system" fn(*mut c_void, *mut u16, u32) -> u32;

pub(in crate::Runtime::Modules::Placement) fn resolve_opt_fn<T: Copy>(
    cache: &'static OnceLock<Option<usize>>,
    dll: &str,
    name: &str,
) -> Option<T> {
    const { assert!(size_of::<T>() == size_of::<usize>()) };
    let addr = (*cache.get_or_init(|| crate::Runtime::Host::function(dll, name)))?;
    // SAFETY: size matches pointer width and caller matches the exact Windows ABI signature of `dll!name`.
    Some(unsafe { std::mem::transmute_copy::<usize, T>(&addr) })
}

pub(in crate::Runtime::Modules::Placement) fn create_toolhelp32_snapshot_fn() -> Option<CreateToolhelp32SnapshotFn> {
    static FN: OnceLock<Option<usize>> = OnceLock::new();
    resolve_opt_fn(&FN, "kernel32.dll", "CreateToolhelp32Snapshot")
}

pub(in crate::Runtime::Modules::Placement) fn thread32_first_fn() -> Option<Thread32WalkFn> {
    static FN: OnceLock<Option<usize>> = OnceLock::new();
    resolve_opt_fn(&FN, "kernel32.dll", "Thread32First")
}

pub(in crate::Runtime::Modules::Placement) fn thread32_next_fn() -> Option<Thread32WalkFn> {
    static FN: OnceLock<Option<usize>> = OnceLock::new();
    resolve_opt_fn(&FN, "kernel32.dll", "Thread32Next")
}

pub(in crate::Runtime::Modules::Placement) fn open_thread_fn() -> Option<OpenThreadFn> {
    static FN: OnceLock<Option<usize>> = OnceLock::new();
    resolve_opt_fn(&FN, "kernel32.dll", "OpenThread")
}

pub(in crate::Runtime::Modules::Placement) fn close_handle_fn() -> Option<CloseHandleFn> {
    static FN: OnceLock<Option<usize>> = OnceLock::new();
    resolve_opt_fn(&FN, "kernel32.dll", "CloseHandle")
}

pub(in crate::Runtime::Modules::Placement) fn get_thread_priority_fn() -> Option<GetThreadPriorityFn> {
    static FN: OnceLock<Option<usize>> = OnceLock::new();
    resolve_opt_fn(&FN, "kernel32.dll", "GetThreadPriority")
}

pub(in crate::Runtime::Modules::Placement) fn get_thread_description_fn() -> Option<GetThreadDescriptionFn> {
    static FN: OnceLock<Option<usize>> = OnceLock::new();
    resolve_opt_fn(&FN, "kernel32.dll", "GetThreadDescription")
}

pub(in crate::Runtime::Modules::Placement) fn local_free_fn() -> Option<LocalFreeFn> {
    static FN: OnceLock<Option<usize>> = OnceLock::new();
    resolve_opt_fn(&FN, "kernel32.dll", "LocalFree")
}

pub(in crate::Runtime::Modules::Placement) fn nt_query_information_thread_fn() -> Option<NtQueryInformationThreadFn> {
    static FN: OnceLock<Option<usize>> = OnceLock::new();
    resolve_opt_fn(&FN, "ntdll.dll", "NtQueryInformationThread")
}

pub(in crate::Runtime::Modules::Placement) fn get_module_handle_ex_w_fn() -> Option<GetModuleHandleExWFn> {
    static FN: OnceLock<Option<usize>> = OnceLock::new();
    resolve_opt_fn(&FN, "kernel32.dll", "GetModuleHandleExW")
}

pub(in crate::Runtime::Modules::Placement) fn get_module_file_name_w_fn() -> Option<GetModuleFileNameWFn> {
    static FN: OnceLock<Option<usize>> = OnceLock::new();
    resolve_opt_fn(&FN, "kernel32.dll", "GetModuleFileNameW")
}

pub(in crate::Runtime::Modules::Placement) const RUNTIME_COMPILE_MODULES: [&str; 4] = [
    "d3d12core.dll",
    "nvwgf2umx.dll",
    "atidxx64.dll",
    "igd12umd64.dll",
];

pub(in crate::Runtime::Modules::Placement) fn is_protected_thread_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with("SeriesEmu-")
        || lower.contains("audio")
        || lower.contains("wasapi")
        || lower.contains("present")
        || lower.contains("render")
        || lower.contains("submit")
        || lower.contains("flip")
}

pub(in crate::Runtime::Modules::Placement) fn is_d3d_background_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with("d3d") && lower.contains("background")
}

pub(in crate::Runtime::Modules::Placement) fn is_runtime_compile_module(module_basename: &str) -> bool {
    RUNTIME_COMPILE_MODULES
        .iter()
        .any(|m| module_basename.eq_ignore_ascii_case(m))
}

pub(in crate::Runtime::Modules::Placement) fn should_offload_runtime_thread(
    description: Option<&str>,
    start_module: Option<&str>,
    priority: i32,
) -> bool {
    const THREAD_PRIORITY_ERROR_RETURN: i32 = i32::MAX;
    if priority == THREAD_PRIORITY_ERROR_RETURN || priority > 0 {
        return false;
    }
    if let Some(desc) = description.map(str::trim).filter(|s| !s.is_empty()) {
        if is_d3d_background_name(desc) {
            return true;
        }
        if is_protected_thread_name(desc) {
            return false;
        }
    }
    start_module.is_some_and(is_runtime_compile_module)
}

pub(in crate::Runtime::Modules::Placement) fn thread_description(thread: *mut c_void) -> Option<String> {
    let get = get_thread_description_fn()?;
    let free = local_free_fn()?;
    let mut wide: *mut u16 = std::ptr::null_mut();
    let hr = get(thread, &mut wide);
    if hr < 0 || wide.is_null() {
        return None;
    }
    // SAFETY: `GetThreadDescription` returns a NUL-terminated UTF-16 string

    let text = unsafe {
        let mut len = 0usize;
        while *wide.add(len) != 0 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(wide, len))
    };
    free(wide.cast());
    Some(text)
}

pub(in crate::Runtime::Modules::Placement) fn thread_start_module_basename(thread: *mut c_void) -> Option<String> {
    const THREAD_QUERY_SET_WIN32_START_ADDRESS: u32 = 9;
    const GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT: u32 = 0x0000_0002;
    const GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS: u32 = 0x0000_0004;

    let query = nt_query_information_thread_fn()?;
    let get_mod = get_module_handle_ex_w_fn()?;
    let get_name = get_module_file_name_w_fn()?;

    let mut start_addr: usize = 0;
    let status = query(
        thread,
        THREAD_QUERY_SET_WIN32_START_ADDRESS,
        (&raw mut start_addr).cast(),
        size_of::<usize>() as u32,
        std::ptr::null_mut(),
    );
    if status < 0 || start_addr == 0 {
        return None;
    }
    let mut module: *mut c_void = std::ptr::null_mut();
    if get_mod(
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
        start_addr as *const c_void,
        &mut module,
    ) == 0
        || module.is_null()
    {
        return None;
    }
    let mut buf = [0u16; 512];
    let len = get_name(module, buf.as_mut_ptr(), buf.len() as u32) as usize;
    if len == 0 || len >= buf.len() {
        return None;
    }
    let full = String::from_utf16_lossy(&buf[..len]);
    full.rsplit(['\\', '/']).next().map(str::to_owned)
}

pub(in crate::Runtime::Modules::Placement) fn sweep_runtime_compile_threads(
    steered: &mut BTreeSet<u32>,
    ignored: &mut BTreeSet<u32>,
    pending: &mut BTreeSet<u32>,
    self_tid: u32,
    sets: &[u32],
) -> usize {
    const TH32CS_SNAPTHREAD: u32 = 0x0000_0004;
    const THREAD_QUERY_INFORMATION: u32 = 0x0040;
    const THREAD_QUERY_LIMITED_INFORMATION: u32 = 0x0800;
    const THREAD_SET_LIMITED_INFORMATION: u32 = 0x0400;

    let (
        Some(snap_fn),
        Some(first_fn),
        Some(next_fn),
        Some(open_fn),
        Some(close_fn),
        Some(prio_fn),
    ) = (
        create_toolhelp32_snapshot_fn(),
        thread32_first_fn(),
        thread32_next_fn(),
        open_thread_fn(),
        close_handle_fn(),
        get_thread_priority_fn(),
    )
    else {
        return 0;
    };

    let own_pid = host!("kernel32.dll", "GetCurrentProcessId": extern "system" fn() -> u32)();
    let snapshot = snap_fn(TH32CS_SNAPTHREAD, 0);
    let invalid = (-1isize) as *mut c_void;
    if snapshot.is_null() || snapshot == invalid {
        return 0;
    }

    let mut entry = RawThreadEntry32 {
        dw_size: size_of::<RawThreadEntry32>() as u32,
        ..Default::default()
    };
    let mut live_tids = BTreeSet::new();
    let mut newly_steered = 0usize;

    let mut more = first_fn(snapshot, &mut entry) != 0;
    while more {
        if entry.th32_owner_process_id == own_pid {
            let tid = entry.th32_thread_id;
            live_tids.insert(tid);
            if tid != self_tid
                && !steered.contains(&tid)
                && !ignored.contains(&tid)
                && !is_protected_tid(tid)
            {
                let mut thread = open_fn(
                    THREAD_QUERY_INFORMATION | THREAD_SET_LIMITED_INFORMATION,
                    0,
                    tid,
                );
                if thread.is_null() {
                    thread = open_fn(
                        THREAD_QUERY_LIMITED_INFORMATION | THREAD_SET_LIMITED_INFORMATION,
                        0,
                        tid,
                    );
                }
                if !thread.is_null() {
                    let prio = prio_fn(thread);
                    let desc = thread_description(thread);
                    let module = thread_start_module_basename(thread);
                    if should_offload_runtime_thread(desc.as_deref(), module.as_deref(), prio) {
                        let bg = desc.as_deref().is_some_and(is_d3d_background_name);
                        let target = if bg { driver_bg_sets(sets) } else { sets };
                        if bg {
                            // Below the title's threads: a title worker that
                            // becomes ready takes the processor at once
                            // instead of waiting out a driver compile quantum.
                            host!("kernel32.dll", "SetThreadPriority": extern "system" fn(*mut c_void, i32) -> i32)(
                                thread,
                                THREAD_PRIORITY_LOWEST,
                            );
                        }
                        if apply_selected_cpu_sets(thread, target) {
                            steered.insert(tid);
                            pending.remove(&tid);
                            newly_steered += 1;
                        }
                    } else {
                        let unnamed = desc.as_deref().is_none_or(|s| s.trim().is_empty());
                        let system_pool = module.as_deref().is_some_and(|m| {
                            m.eq_ignore_ascii_case("ntdll.dll")
                                || m.eq_ignore_ascii_case("kernel32.dll")
                        });

                        if unnamed && system_pool && prio <= 0 && pending.insert(tid) {
                        } else {
                            pending.remove(&tid);
                            ignored.insert(tid);
                        }
                    }
                    close_fn(thread);
                }
            }
        }
        entry.dw_size = size_of::<RawThreadEntry32>() as u32;
        more = next_fn(snapshot, &mut entry) != 0;
    }
    close_fn(snapshot);

    steered.retain(|tid| live_tids.contains(tid));
    ignored.retain(|tid| live_tids.contains(tid));
    pending.retain(|tid| live_tids.contains(tid));

    newly_steered
}

pub(in crate::Runtime::Modules::Placement) const THREAD_PRIORITY_LOWEST: i32 = -2;

/// The driver's "D3D Background Thread" pool (its own pipeline optimisation,
/// which ran at about 90 % on 4-5 threads for minutes after start, profiled
/// 10 Dec) runs below the title's threads and on the last
/// [`DRIVER_BG_PROCESSORS`] logical processors of the offload cores.
pub(in crate::Runtime::Modules::Placement) const DRIVER_BG_PROCESSORS: usize = 2;

pub(in crate::Runtime::Modules::Placement) fn driver_bg_sets(sets: &[u32]) -> &[u32] {
    let n = DRIVER_BG_PROCESSORS;
    if n >= sets.len() {
        sets
    } else {
        &sets[sets.len() - n..]
    }
}

pub(in crate::Runtime::Modules::Placement) fn spawn_runtime_compile_watcher(sets: &'static [u32]) {
    let spawned = std::thread::Builder::new()
        .name("SeriesEmu-cores".to_owned())
        .spawn(move || {
            hint_background_worker();
            let self_tid = current_thread_id();
            let mut steered = BTreeSet::new();
            let mut ignored = BTreeSet::new();
            let mut pending = BTreeSet::new();
            loop {
                let newly = sweep_runtime_compile_threads(
                    &mut steered,
                    &mut ignored,
                    &mut pending,
                    self_tid,
                    sets,
                );
                if newly > 0 {
                    tracing::info!(
                        newly_steered = newly,
                        active_steered = steered.len(),
                        offload_cores = sets.len(),
                        "thread placement: softly steered D3D/driver background compile threads onto offload cores"
                    );
                }
                std::thread::sleep(std::time::Duration::from_secs(2));
            }
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "thread placement: failed to spawn SeriesEmu-cores watcher");
    }
}

pub fn remap_title_affinity_mask_for(topo: &CpuTopology, mask: usize) -> usize {
    if !topo.is_hybrid || mask == 0 {
        return mask;
    }
    let mut single_order =
        Vec::with_capacity(topo.p_core_lps.len() + topo.e_core_lps.len() + topo.lpe_core_lps.len());
    single_order.extend_from_slice(&topo.p_core_primary_lps);
    for &lp in &topo.p_core_lps {
        if !topo.p_core_primary_lps.contains(&lp) {
            single_order.push(lp);
        }
    }
    single_order.extend_from_slice(&topo.e_core_lps);
    single_order.extend_from_slice(&topo.lpe_core_lps);

    if single_order.is_empty() {
        return mask;
    }

    if mask.count_ones() == 1 {
        let i = mask.trailing_zeros() as usize;
        let to = single_order.get(i).copied().map_or(i, usize::from);
        return if to < usize::BITS as usize {
            1usize << to
        } else {
            mask
        };
    }

    let all_e_mask = topo
        .e_core_lps
        .iter()
        .filter(|&&lp| u32::from(lp) < usize::BITS)
        .fold(0usize, |m, &lp| m | (1usize << lp));
    let p_slots = topo.p_core_primary_lps.len();

    let mut out = 0usize;
    for i in 0..usize::BITS as usize {
        if mask & (1usize << i) == 0 {
            continue;
        }
        if i < p_slots {
            let lp = topo.p_core_primary_lps[i] as usize;
            if lp < usize::BITS as usize {
                out |= 1usize << lp;
            }
        } else if all_e_mask != 0 && i < single_order.len() {
            out |= all_e_mask;
        } else {
            let to = single_order.get(i).copied().map_or(i, usize::from);
            if to < usize::BITS as usize {
                out |= 1usize << to;
            }
        }
    }
    if out != 0 { out } else { mask }
}

pub fn remap_title_affinity_mask(mask: usize) -> usize {
    if mode() != Mode::Hybrid {
        return mask;
    }
    remap_title_affinity_mask_for(topology(), mask)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::Runtime::Modules::Placement) enum NoCores {
    NotTold,

    Groups,

    Few(usize),
}

pub(in crate::Runtime::Modules::Placement) fn cores() -> &'static Result<[u64; CONSOLE_PROCESSORS], NoCores> {
    static CORES: OnceLock<Result<[u64; CONSOLE_PROCESSORS], NoCores>> = OnceLock::new();
    CORES.get_or_init(|| {
        let cores = host_cores();
        match &cores {
            Ok(cores) => tracing::info!(
                "thread placement: a console processor is a host core; console processors 0 to {} are host \
                 processors {}",
                CONSOLE_PROCESSORS - 1,
                cores.iter().map(|&core| listed(core)).collect::<Vec<_>>().join(", ")
            ),
            Err(why) => tracing::info!(
                "thread placement: the host has no core for each of guest {CONSOLE_PROCESSORS} processors \
                 ({}); app placement of its threads is not passed on",
                match why {
                    NoCores::NotTold => "it would not describe its cores".to_owned(),
                    NoCores::Groups => "its processors are in more than one group".to_owned(),
                    NoCores::Few(cores) => format!("it has {cores} cores of its fastest kind"),
                }
            ),
        }
        cores
    })
}

pub(in crate::Runtime::Modules::Placement) const CORE: u32 = 0;

pub(in crate::Runtime::Modules::Placement) const CACHE: u32 = 2;
