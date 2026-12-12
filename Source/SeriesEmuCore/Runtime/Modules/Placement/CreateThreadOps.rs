use super::*;

pub(in crate::Runtime::Modules::Placement) fn described(relation: u32) -> Option<Vec<Vec<u8>>> {
    let describe = host!("kernel32.dll", "GetLogicalProcessorInformationEx": extern "system" fn(u32, *mut u8, *mut u32) -> i32);
    let mut len = 0u32;
    describe(relation, std::ptr::null_mut(), &mut len);

    let mut words = vec![0u64; (len as usize).div_ceil(8)];
    if len == 0 || describe(relation, words.as_mut_ptr().cast(), &mut len) == 0 {
        return None;
    }
    let bytes: Vec<u8> = words
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .take(len as usize)
        .collect();
    let mut entries = Vec::new();
    let mut at = 0;
    while at + 8 <= bytes.len() {
        let size = word(&bytes, at + 4, 4) as usize;
        if size < 8 || at + size > bytes.len() {
            return None;
        }
        if word(&bytes, at, 4) as u32 == relation {
            entries.push(bytes[at..at + size].to_vec());
        }
        at += size;
    }
    Some(entries)
}

pub(in crate::Runtime::Modules::Placement) fn word(bytes: &[u8], at: usize, n: usize) -> u64 {
    bytes[at..at + n]
        .iter()
        .rev()
        .fold(0u64, |v, &b| v << 8 | u64::from(b))
}

pub(in crate::Runtime::Modules::Placement) fn classed_cores() -> Result<Vec<(u8, u64)>, NoCores> {
    const ENTRY: usize = 48;
    let mut found = Vec::new();
    for entry in described(CORE).ok_or(NoCores::NotTold)? {
        if entry.len() < ENTRY {
            return Err(NoCores::NotTold);
        }
        if word(&entry, 30, 2) != 1 || word(&entry, 40, 2) != 0 {
            return Err(NoCores::Groups);
        }
        found.push((entry[9], word(&entry, 32, 8)));
    }
    Ok(found)
}

pub(in crate::Runtime::Modules::Placement) fn l3_caches() -> Vec<(u64, u64)> {
    const ENTRY: usize = 56;
    described(CACHE)
        .unwrap_or_default()
        .iter()
        .filter(|entry| entry.len() >= ENTRY && entry[8] == 3 && word(entry, 48, 2) == 0)
        .map(|entry| (word(entry, 12, 4), word(entry, 40, 8)))
        .collect()
}

pub(in crate::Runtime::Modules::Placement) fn select_better_mask(cores: &[(u8, u64)], caches: &[(u64, u64)]) -> Option<u64> {
    let fastest = cores.iter().map(|core| core.0).max()?;
    let fast = cores
        .iter()
        .filter(|core| core.0 == fastest)
        .fold(0u64, |all, core| all | core.1);
    let over_fast: Vec<(u64, u64)> = caches
        .iter()
        .copied()
        .filter(|cache| cache.1 & fast != 0)
        .collect();
    let largest = over_fast.iter().map(|cache| cache.0).max();
    let under = over_fast
        .iter()
        .filter(|cache| Some(cache.0) == largest)
        .fold(0u64, |all, cache| all | cache.1);
    Some(if under & fast != 0 {
        under & fast
    } else {
        fast
    })
}

pub(in crate::Runtime::Modules::Placement) fn better() -> Option<u64> {
    let cores = classed_cores().ok()?;
    let caches = l3_caches();
    select_better_mask(&cores, &caches)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::Runtime::Modules::Placement) enum Mode {
    Fast,
    Hybrid,
    Title,
    Free,
}

pub(in crate::Runtime::Modules::Placement) fn resolve_mode(
    cores_env: Option<&str>,
    unpack_env: Option<&str>,
    hybrid_pcore: bool,
    cpu_is_hybrid: bool,
) -> Mode {
    if let Some(raw) = cores_env.map(str::trim).filter(|s| !s.is_empty()) {
        if raw.eq_ignore_ascii_case("title") {
            return Mode::Title;
        }
        if raw.eq_ignore_ascii_case("free") {
            return Mode::Free;
        }
        if raw.eq_ignore_ascii_case("hybrid") {
            return if cpu_is_hybrid {
                Mode::Hybrid
            } else {
                Mode::Fast
            };
        }
        if raw.eq_ignore_ascii_case("fast") {
            return Mode::Fast;
        }
        tracing::warn!(
            value = raw,
            "thread placement: cores/cores is none of fast, hybrid, title and free; fast is used"
        );
        return Mode::Fast;
    }

    if hybrid_pcore && cpu_is_hybrid {
        return Mode::Hybrid;
    }

    if let Some(raw) = unpack_env.map(str::trim).filter(|s| !s.is_empty()) {
        if raw.eq_ignore_ascii_case("title") {
            return Mode::Title;
        }
        if raw.eq_ignore_ascii_case("free")
            || raw == "0"
            || raw.eq_ignore_ascii_case("off")
            || raw.eq_ignore_ascii_case("false")
        {
            return Mode::Free;
        }
        if raw == "1"
            || raw.eq_ignore_ascii_case("on")
            || raw.eq_ignore_ascii_case("true")
            || raw.eq_ignore_ascii_case("fast")
        {
            return Mode::Fast;
        }
        tracing::warn!(
            value = raw,
            "thread placement: title unpack affinity unrecognized; fast is used"
        );
    }

    Mode::Fast
}

pub(in crate::Runtime::Modules::Placement) fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let cores_env = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            .or_else(|_| Err::<String, std::env::VarError>(std::env::VarError::NotPresent))
            .ok();
        let unpack_env = Err::<String, std::env::VarError>(std::env::VarError::NotPresent).ok();
        let cpu_is_hybrid = topology().is_hybrid;
        let m = resolve_mode(
            cores_env.as_deref(),
            unpack_env.as_deref(),
            hybrid_pcore_enabled(),
            cpu_is_hybrid,
        );
        if m == Mode::Free {
            tracing::info!("thread placement: free mode; nothing is bound");
        }
        m
    })
}

pub fn start() {
    let m = mode();
    let topo = topology();
    let ccd = ccd_topology();
    let offload_enabled = e_core_offload_enabled();
    let offload_sets = background_offload_sets();
    static LOGGED: Once = Once::new();
    LOGGED.call_once(|| {
        if topo.is_hybrid && topo.p_core_physical_count > 0 {
            crate::System::Threads::set_hybrid_fast_cores(topo.p_core_physical_count);
        }
        crate::System::Threads::set_background_hint(hint_background_worker);
        tracing::info!(
            mode = ?m,
            hybrid = topo.is_hybrid,
            p_cores = topo.p_core_physical_count,
            e_cores = topo.e_core_physical_count,
            lpe_cores = topo.lpe_core_physical_count,
            dual_ccd = ccd.is_dual_ccd,
            asymmetric_l3 = ccd.asymmetric_l3,
            hybrid_pcore = hybrid_pcore_enabled(),
            x3d_ccd_pin = x3d_ccd_pin_enabled(),
            e_core_offload = offload_enabled,
            offload_sets = offload_sets.map_or(0, |s| s.len()),
            "SeriesEmu thread placement initialized"
        );
        if let Some(sets) = offload_sets {
            spawn_runtime_compile_watcher(sets);
        }
    });
    if m == Mode::Hybrid && topo.is_hybrid {
        tracing::info!(
            p_lps = ?topo.p_core_lps,
            e_lps = ?topo.e_core_lps,
            lpe_lps = ?topo.lpe_core_lps,
            title_affinity = ?title_affinity_mode(),
            "thread placement: Intel hybrid P-core/E-core soft CpuSet placement active (LP-E excluded)"
        );
        crate::Graphics::on_frame_thread(frame_thread);
        return;
    }
    if bound_to().is_some() {
        crate::Graphics::on_frame_thread(frame_thread);
    }
}

pub(in crate::Runtime::Modules::Placement) fn process_affinity_mask() -> Option<usize> {
    let process = host!("kernel32.dll", "GetCurrentProcess": extern "system" fn() -> *mut c_void)();
    let get = host!("kernel32.dll", "GetProcessAffinityMask": extern "system" fn(*mut c_void, *mut usize, *mut usize) -> i32);
    let (mut allowed, mut system) = (0usize, 0usize);
    if get(process, &mut allowed, &mut system) == 0 {
        return None;
    }
    Some(allowed)
}

pub(in crate::Runtime::Modules::Placement) fn bound_to() -> Option<usize> {
    static BOUND: OnceLock<Option<usize>> = OnceLock::new();
    *BOUND.get_or_init(|| if mode() == Mode::Fast { chosen() } else { None })
}

pub(in crate::Runtime::Modules::Placement) fn chosen() -> Option<usize> {
    let Some(allowed) = process_affinity_mask() else {
        tracing::warn!(
            "thread placement: the host would not say the process's processors; nothing is bound"
        );
        return None;
    };
    let mut best = better();

    if x3d_ccd_pin_enabled() {
        let ccd = ccd_topology();
        if ccd.is_dual_ccd && ccd.ccd0_mask != 0 {
            let current_subset = best.is_some_and(|b| {
                let w = b & allowed as u64;
                w != 0 && w != allowed as u64
            });
            if !current_subset {
                best = Some(ccd.ccd0_mask);
            }
        }
    }
    let Some(better) = best else {
        tracing::info!(
            "thread placement: the host does not describe its cores in one group; nothing is bound"
        );
        return None;
    };

    let wanted = better & allowed as u64;
    if wanted == 0 || wanted == allowed as u64 {
        tracing::info!(
            processors = listed(allowed as u64),
            "thread placement: host cores are all alike to the process; nothing is bound"
        );
        return None;
    }
    tracing::info!(
        bound = listed(wanted),
        free = listed(allowed as u64),
        "thread placement: app threads and runtime frame threads are bound to host better cores \
         as each starts; every other thread (pipeline compiles, runtime writers, storage and XMA, the host \
         libraries' threads) runs on all of the process's processors"
    );
    Some(wanted as usize)
}

#[derive(Clone, Copy)]
pub(in crate::Runtime::Modules::Placement) enum Side {
    Title,
    Layer,
}

pub(in crate::Runtime::Modules::Placement) static BOUND_THREADS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// On a CPU of two core kinds in the fast mode the title's threads are not bound to the faster cores
/// alone. Profiled 10 Dec on a Ryzen AI 7 350 (4 Zen 5 + 4 Zen 5c): with the
/// title's ~75 threads held to the four Zen 5 cores those ran 85-95 % busy
/// while the Zen 5c cores had room, and the main thread waited on its job
/// graph's workers most of every frame. Spread, the workers take any core;
/// the title's main thread keeps a soft preference for the faster cores
/// ([`main_thread_found`]), and our own frame threads stay bound. (A smeared
/// sky seen in one spread run is seen bound too, now and then: not from this.)
pub(in crate::Runtime::Modules::Placement) fn spread() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        mode() == Mode::Fast && topology().is_hybrid
    })
}

/// The title's main thread, once known (`crate::rt::joinwake`): with
/// [`spread`], a soft preference for the faster cores.
pub fn main_thread_found() {
    if !spread() {
        return;
    }
    let topo = topology();
    let done = apply_selected_cpu_sets(current_thread(), &topo.p_core_sets);
    tracing::info!(
        done,
        "thread placement: the title's main thread prefers the faster cores"
    );
}

pub(in crate::Runtime::Modules::Placement) fn bind(thread: *mut c_void, side: Side) {
    if matches!(side, Side::Title) && spread() {
        return;
    }
    let Some(mask) = bound_to() else { return };
    let set = host!("kernel32.dll", "SetThreadAffinityMask": extern "system" fn(*mut c_void, usize) -> usize);
    if set(thread, mask) == 0 {
        if BOUND_THREADS[2].fetch_add(1, Relaxed) == 0 {
            tracing::warn!(
                error = %std::io::Error::last_os_error(),
                "thread placement: the host refused to bind a thread; it runs on all of the process's processors"
            );
        }
        return;
    }
    BOUND_THREADS[side as usize].fetch_add(1, Relaxed);
}

pub(in crate::Runtime::Modules::Placement) fn current_thread() -> *mut c_void {
    host!("kernel32.dll", "GetCurrentThread": extern "system" fn() -> *mut c_void)()
}

#[cfg(target_arch = "x86_64")]
pub(in crate::Runtime::Modules::Placement) const FTZ_DAZ: u32 = 0x8000 | 0x0040;

pub(in crate::Runtime::Modules::Placement) fn flush_denormals() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let keep = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            
            .is_ok_and(|v| v.trim().eq_ignore_ascii_case("keep"));
        tracing::info!(
            flush = !keep,
            "title threads: denormal floats flushed to zero as on the console"
        );
        !keep
    })
}

pub fn enable_ftz_daz() {
    if !flush_denormals() {
        return;
    }
    #[cfg(target_arch = "x86_64")]
    {
        let mut csr = 0u32;
        // SAFETY: reads and writes this thread's SSE control word; only the

        unsafe {
            std::arch::asm!("stmxcsr [{}]", in(reg) &raw mut csr, options(nostack));
            csr |= FTZ_DAZ;
            std::arch::asm!("ldmxcsr [{}]", in(reg) &raw const csr, options(nostack));
        }
    }
}

pub(in crate::Runtime::Modules::Placement) struct Start {
    pub(in crate::Runtime::Modules::Placement) start: extern "system" fn(*mut c_void) -> u32,
    pub(in crate::Runtime::Modules::Placement) parameter: *mut c_void,
}

pub(in crate::Runtime::Modules::Placement) extern "system" fn title_start(start: *mut c_void) -> u32 {
    // SAFETY: created by `CreateThread` with `Box::into_raw` for this thread alone.
    let Start { start, parameter } = *unsafe { Box::from_raw(start.cast::<Start>()) };
    register_protected_tid(current_thread_id());
    enable_ftz_daz();
    start(parameter)
}

pub fn title_thread() {
    register_protected_tid(current_thread_id());
    enable_ftz_daz();
    if mode() == Mode::Hybrid {
        let topo = topology();
        if topo.is_hybrid && apply_selected_cpu_sets(current_thread(), &topo.p_core_sets) {
            BOUND_THREADS[Side::Title as usize].fetch_add(1, Relaxed);
        }
        return;
    }
    bind(current_thread(), Side::Title);
}

pub(in crate::Runtime::Modules::Placement) fn frame_thread() {
    register_protected_tid(current_thread_id());
    if mode() == Mode::Hybrid {
        let topo = topology();
        if topo.is_hybrid {
            let target = if topo.p_core_physical_count >= 4 && !topo.p_core_primary_sets.is_empty()
            {
                topo.p_core_primary_sets.as_slice()
            } else {
                topo.p_core_sets.as_slice()
            };
            if apply_selected_cpu_sets(current_thread(), target) {
                BOUND_THREADS[Side::Layer as usize].fetch_add(1, Relaxed);
            }
        }
        return;
    }
    bind(current_thread(), Side::Layer);
}

pub(in crate::Runtime::Modules::Placement) const CREATE_SUSPENDED: u32 = 4;

pub extern "system" fn CreateThread(
    attributes: *const c_void,
    stack: usize,
    start: *const c_void,
    parameter: *mut c_void,
    flags: u32,
    id: *mut u32,
) -> *mut c_void {
    let create = host!("kernel32.dll", "CreateThread": extern "system" fn(*const c_void, usize, *const c_void, *mut c_void, u32, *mut u32) -> *mut c_void);

    let (start, parameter, wrapped) = if !start.is_null() && flush_denormals() {
        // SAFETY: the title passes a thread start routine.
        let routine = unsafe {
            std::mem::transmute::<*const c_void, extern "system" fn(*mut c_void) -> u32>(start)
        };
        let wrapped = Box::into_raw(Box::new(Start {
            start: routine,
            parameter,
        }));
        (
            title_start as *const c_void,
            wrapped.cast::<c_void>(),
            Some(wrapped),
        )
    } else {
        (start, parameter, None)
    };
    let free_if_not_made = |thread: *mut c_void| {
        if thread.is_null()
            && let Some(wrapped) = wrapped
        {
            // SAFETY: no thread was created to take ownership of `wrapped`.
            drop(unsafe { Box::from_raw(wrapped) });
        }
        thread
    };
    if mode() == Mode::Hybrid {
        let topo = topology();
        if !topo.is_hybrid || topo.compute_tile_sets.is_empty() {
            let thread = free_if_not_made(create(attributes, stack, start, parameter, flags, id));
            register_protected_tid(thread_id_of(thread));
            return thread;
        }
        let thread = free_if_not_made(create(
            attributes,
            stack,
            start,
            parameter,
            flags | CREATE_SUSPENDED,
            id,
        ));
        if thread.is_null() {
            return thread;
        }
        register_protected_tid(thread_id_of(thread));

        if apply_selected_cpu_sets(thread, &topo.compute_tile_sets) {
            BOUND_THREADS[Side::Title as usize].fetch_add(1, Relaxed);
        }
        if flags & CREATE_SUSPENDED == 0 {
            host!("kernel32.dll", "ResumeThread": extern "system" fn(*mut c_void) -> u32)(thread);
        }
        return thread;
    }
    if bound_to().is_none() {
        let thread = free_if_not_made(create(attributes, stack, start, parameter, flags, id));
        register_protected_tid(thread_id_of(thread));
        return thread;
    }
    let thread = free_if_not_made(create(
        attributes,
        stack,
        start,
        parameter,
        flags | CREATE_SUSPENDED,
        id,
    ));
    if thread.is_null() {
        return thread;
    }
    register_protected_tid(thread_id_of(thread));
    bind(thread, Side::Title);
    if flags & CREATE_SUSPENDED == 0 {
        host!("kernel32.dll", "ResumeThread": extern "system" fn(*mut c_void) -> u32)(thread);
    }
    thread
}

pub(in crate::Runtime::Modules::Placement) fn clamp_to_process(mask: usize) -> usize {
    match process_affinity_mask() {
        Some(allowed) if (mask & allowed) != 0 => mask & allowed,
        _ => mask,
    }
}
