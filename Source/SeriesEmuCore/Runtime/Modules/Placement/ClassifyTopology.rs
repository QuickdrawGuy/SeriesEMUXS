use super::*;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct GroupAffinity {
    pub(in crate::Runtime::Modules::Placement) mask: usize,
    pub(in crate::Runtime::Modules::Placement) group: u16,
    pub(in crate::Runtime::Modules::Placement) reserved: [u16; 3],
}

pub(in crate::Runtime::Modules::Placement) const CONSOLE_PROCESSORS: usize = 14;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CpuSetEntry {
    pub id: u32,
    pub group: u16,
    pub logical_processor: u8,
    pub core_index: u8,
    pub last_level_cache: u8,
    pub efficiency_class: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CpuTopology {
    pub is_hybrid: bool,

    pub is_non_hybrid: bool,

    pub p_core_sets: Vec<u32>,

    pub p_core_primary_sets: Vec<u32>,

    pub e_core_sets: Vec<u32>,

    pub lpe_core_sets: Vec<u32>,

    pub compute_tile_sets: Vec<u32>,

    pub p_core_lps: Vec<u8>,
    pub p_core_primary_lps: Vec<u8>,
    pub e_core_lps: Vec<u8>,
    pub lpe_core_lps: Vec<u8>,

    pub p_core_physical_count: usize,

    pub e_core_physical_count: usize,

    pub lpe_core_physical_count: usize,

    pub logical_count: usize,

    pub efficiency_classes: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CcdTopology {
    pub is_dual_ccd: bool,

    pub asymmetric_l3: bool,

    pub ccd0_mask: u64,

    pub ccd1_mask: u64,

    pub ccd0_sets: Vec<u32>,

    pub ccd0_primary_sets: Vec<u32>,

    pub ccd1_sets: Vec<u32>,

    pub logical_count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TitleAffinityMode {
    Remap,

    Free,

    Keep,
}

#[repr(C)]
pub(in crate::Runtime::Modules::Placement) struct RawSystemCpuSetInformation {
    pub(in crate::Runtime::Modules::Placement) size: u32,
    pub(in crate::Runtime::Modules::Placement) info_type: i32,
    pub(in crate::Runtime::Modules::Placement) id: u32,
    pub(in crate::Runtime::Modules::Placement) group: u16,
    pub(in crate::Runtime::Modules::Placement) logical_processor_index: u8,
    pub(in crate::Runtime::Modules::Placement) core_index: u8,
    pub(in crate::Runtime::Modules::Placement) last_level_cache_index: u8,
    pub(in crate::Runtime::Modules::Placement) numa_node_index: u8,
    pub(in crate::Runtime::Modules::Placement) efficiency_class: u8,
    pub(in crate::Runtime::Modules::Placement) all_flags: u8,
    pub(in crate::Runtime::Modules::Placement) scheduling_class: u32,
    pub(in crate::Runtime::Modules::Placement) allocation_tag: u64,
}

const _: () = assert!(size_of::<RawSystemCpuSetInformation>() == 32);

pub(in crate::Runtime::Modules::Placement) const CPU_SET_INFORMATION: i32 = 0;

pub(in crate::Runtime::Modules::Placement) type GetSystemCpuSetInformationFn =
    extern "system" fn(*mut u8, u32, *mut u32, *mut c_void, u32) -> i32;

pub(in crate::Runtime::Modules::Placement) type SetThreadSelectedCpuSetsFn = extern "system" fn(*mut c_void, *const u32, u32) -> i32;

pub(in crate::Runtime::Modules::Placement) fn get_system_cpu_set_information_fn() -> Option<GetSystemCpuSetInformationFn> {
    static FN: OnceLock<Option<usize>> = OnceLock::new();
    let addr = (*FN
        .get_or_init(|| crate::Runtime::Host::function("kernel32.dll", "GetSystemCpuSetInformation")))?;
    // SAFETY: `kernel32.dll!GetSystemCpuSetInformation` has this exact ABI.
    Some(unsafe { std::mem::transmute::<usize, GetSystemCpuSetInformationFn>(addr) })
}

pub(in crate::Runtime::Modules::Placement) fn set_thread_selected_cpu_sets_fn() -> Option<SetThreadSelectedCpuSetsFn> {
    static FN: OnceLock<Option<usize>> = OnceLock::new();
    let addr = (*FN
        .get_or_init(|| crate::Runtime::Host::function("kernel32.dll", "SetThreadSelectedCpuSets")))?;
    // SAFETY: `kernel32.dll!SetThreadSelectedCpuSets` has this exact ABI.
    Some(unsafe { std::mem::transmute::<usize, SetThreadSelectedCpuSetsFn>(addr) })
}

pub fn query_system_cpu_sets() -> Vec<CpuSetEntry> {
    let Some(query) = get_system_cpu_set_information_fn() else {
        return Vec::new();
    };
    let process = host!("kernel32.dll", "GetCurrentProcess": extern "system" fn() -> *mut c_void)();
    let mut bytes = 0u32;
    query(std::ptr::null_mut(), 0, &mut bytes, process, 0);
    if bytes == 0 {
        return Vec::new();
    }
    let mut buffer = vec![0u64; (bytes as usize).div_ceil(8).max(1)];
    if query(buffer.as_mut_ptr().cast(), bytes, &mut bytes, process, 0) == 0 {
        return Vec::new();
    }
    let total = bytes as usize;
    let base = buffer.as_ptr().cast::<u8>();
    let mut out = Vec::new();
    let mut at = 0usize;
    while at + size_of::<RawSystemCpuSetInformation>() <= total {
        // SAFETY: `at + size_of::<RawSystemCpuSetInformation>() <= total` inside `buffer`,

        let info = unsafe {
            base.add(at)
                .cast::<RawSystemCpuSetInformation>()
                .read_unaligned()
        };
        if info.size == 0 || at + info.size as usize > total {
            break;
        }
        if info.info_type == CPU_SET_INFORMATION {
            out.push(CpuSetEntry {
                id: info.id,
                group: info.group,
                logical_processor: info.logical_processor_index,
                core_index: info.core_index,
                last_level_cache: info.last_level_cache_index,
                efficiency_class: info.efficiency_class,
            });
        }
        at += info.size as usize;
    }
    out
}

pub(in crate::Runtime::Modules::Placement) fn physical_core_count(entries: &[&CpuSetEntry]) -> usize {
    let cores: BTreeSet<(u16, u8)> = entries.iter().map(|e| (e.group, e.core_index)).collect();
    cores.len()
}

pub(in crate::Runtime::Modules::Placement) fn primary_per_core(entries: &[&CpuSetEntry]) -> (Vec<u32>, Vec<u8>) {
    let mut by_core: BTreeMap<(u16, u8), &CpuSetEntry> = BTreeMap::new();
    for &entry in entries {
        by_core
            .entry((entry.group, entry.core_index))
            .and_modify(|cur| {
                if entry.logical_processor < cur.logical_processor {
                    *cur = entry;
                }
            })
            .or_insert(entry);
    }
    let mut primaries: Vec<&CpuSetEntry> = by_core.into_values().collect();
    primaries.sort_by_key(|e| (e.group, e.logical_processor, e.id));
    let ids = primaries.iter().map(|e| e.id).collect();
    let lps = primaries
        .iter()
        .filter(|e| e.group == 0)
        .map(|e| e.logical_processor)
        .collect();
    (ids, lps)
}

pub fn classify_topology(entries: &[CpuSetEntry]) -> CpuTopology {
    if entries.is_empty() {
        return CpuTopology {
            is_hybrid: false,
            is_non_hybrid: true,
            p_core_sets: Vec::new(),
            p_core_primary_sets: Vec::new(),
            e_core_sets: Vec::new(),
            lpe_core_sets: Vec::new(),
            compute_tile_sets: Vec::new(),
            p_core_lps: Vec::new(),
            p_core_primary_lps: Vec::new(),
            e_core_lps: Vec::new(),
            lpe_core_lps: Vec::new(),
            p_core_physical_count: 0,
            e_core_physical_count: 0,
            lpe_core_physical_count: 0,
            logical_count: 0,
            efficiency_classes: Vec::new(),
        };
    }

    let classes: Vec<u8> = entries
        .iter()
        .map(|e| e.efficiency_class)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .rev()
        .collect();

    let all_refs: Vec<&CpuSetEntry> = entries.iter().collect();
    if classes.len() <= 1 {
        let phys = physical_core_count(&all_refs);
        return CpuTopology {
            is_hybrid: false,
            is_non_hybrid: true,
            p_core_sets: Vec::new(),
            p_core_primary_sets: Vec::new(),
            e_core_sets: Vec::new(),
            lpe_core_sets: Vec::new(),
            compute_tile_sets: Vec::new(),
            p_core_lps: Vec::new(),
            p_core_primary_lps: Vec::new(),
            e_core_lps: Vec::new(),
            lpe_core_lps: Vec::new(),
            p_core_physical_count: phys,
            e_core_physical_count: 0,
            lpe_core_physical_count: 0,
            logical_count: entries.len(),
            efficiency_classes: classes,
        };
    }

    let p_class = classes[0];
    let mut p_entries: Vec<&CpuSetEntry> = entries
        .iter()
        .filter(|e| e.efficiency_class == p_class)
        .collect();
    p_entries.sort_by_key(|e| (e.group, e.logical_processor, e.id));

    let (mut e_entries, mut lpe_entries): (Vec<&CpuSetEntry>, Vec<&CpuSetEntry>) =
        if classes.len() >= 3 {
            let lpe_class = *classes.last().expect("len >= 3");
            let e_list = entries
                .iter()
                .filter(|e| e.efficiency_class < p_class && e.efficiency_class > lpe_class)
                .collect();
            let lpe_list = entries
                .iter()
                .filter(|e| e.efficiency_class == lpe_class)
                .collect();
            (e_list, lpe_list)
        } else {
            let p_llcs: BTreeSet<(u16, u8)> = p_entries
                .iter()
                .map(|e| (e.group, e.last_level_cache))
                .collect();
            let lower: Vec<&CpuSetEntry> = entries
                .iter()
                .filter(|e| e.efficiency_class < p_class)
                .collect();
            let (same_llc, other_llc): (Vec<&CpuSetEntry>, Vec<&CpuSetEntry>) = lower
                .iter()
                .copied()
                .partition(|e| p_llcs.contains(&(e.group, e.last_level_cache)));
            if !same_llc.is_empty() && !other_llc.is_empty() {
                (same_llc, other_llc)
            } else {
                (lower, Vec::new())
            }
        };

    e_entries.sort_by_key(|e| (e.group, e.logical_processor, e.id));
    lpe_entries.sort_by_key(|e| (e.group, e.logical_processor, e.id));

    let p_core_sets: Vec<u32> = p_entries.iter().map(|e| e.id).collect();
    let e_core_sets: Vec<u32> = e_entries.iter().map(|e| e.id).collect();
    let lpe_core_sets: Vec<u32> = lpe_entries.iter().map(|e| e.id).collect();
    let (p_core_primary_sets, p_core_primary_lps) = primary_per_core(&p_entries);

    let mut compute_tile_sets = Vec::with_capacity(p_core_sets.len() + e_core_sets.len());
    compute_tile_sets.extend_from_slice(&p_core_sets);
    compute_tile_sets.extend_from_slice(&e_core_sets);

    let p_core_lps = p_entries
        .iter()
        .filter(|e| e.group == 0)
        .map(|e| e.logical_processor)
        .collect();
    let e_core_lps = e_entries
        .iter()
        .filter(|e| e.group == 0)
        .map(|e| e.logical_processor)
        .collect();
    let lpe_core_lps = lpe_entries
        .iter()
        .filter(|e| e.group == 0)
        .map(|e| e.logical_processor)
        .collect();

    CpuTopology {
        is_hybrid: true,
        is_non_hybrid: false,
        p_core_sets,
        p_core_primary_sets,
        e_core_sets,
        lpe_core_sets,
        compute_tile_sets,
        p_core_lps,
        p_core_primary_lps,
        e_core_lps,
        lpe_core_lps,
        p_core_physical_count: physical_core_count(&p_entries),
        e_core_physical_count: physical_core_count(&e_entries),
        lpe_core_physical_count: physical_core_count(&lpe_entries),
        logical_count: entries.len(),
        efficiency_classes: classes,
    }
}

pub fn classify_ccd_topology(entries: &[CpuSetEntry], l3_caches: &[(u64, u64)]) -> CcdTopology {
    let g0: Vec<&CpuSetEntry> = entries.iter().filter(|e| e.group == 0).collect();
    let logical_count = g0.len();
    let empty = CcdTopology {
        is_dual_ccd: false,
        asymmetric_l3: false,
        ccd0_mask: 0,
        ccd1_mask: 0,
        ccd0_sets: Vec::new(),
        ccd0_primary_sets: Vec::new(),
        ccd1_sets: Vec::new(),
        logical_count,
    };
    if g0.is_empty() {
        return empty;
    }
    let classes: BTreeSet<u8> = g0.iter().map(|e| e.efficiency_class).collect();
    if classes.len() != 1 {
        return empty;
    }

    let mut by_llc: BTreeMap<u8, Vec<&CpuSetEntry>> = BTreeMap::new();
    for entry in g0 {
        by_llc
            .entry(entry.last_level_cache)
            .or_default()
            .push(entry);
    }
    if by_llc.len() < 2 {
        return empty;
    }

    let mut llc_sizes: Vec<(u8, u64, u64)> = Vec::with_capacity(by_llc.len());
    for (&llc, members) in &by_llc {
        let mask = members
            .iter()
            .filter(|e| e.logical_processor < 64)
            .fold(0u64, |m, e| m | (1u64 << e.logical_processor));
        let size = l3_caches
            .iter()
            .filter(|&&(_, cmask)| cmask & mask != 0)
            .map(|&(sz, _)| sz)
            .max()
            .unwrap_or(0);
        llc_sizes.push((llc, size, mask));
    }
    let min_sz = llc_sizes.iter().map(|x| x.1).min().unwrap_or(0);
    let max_sz = llc_sizes.iter().map(|x| x.1).max().unwrap_or(0);
    let asymmetric_l3 = max_sz > 0 && max_sz != min_sz;

    let ccd0_llc = if asymmetric_l3 {
        llc_sizes
            .iter()
            .find(|x| x.1 == max_sz)
            .map(|x| x.0)
            .unwrap_or(llc_sizes[0].0)
    } else {
        llc_sizes[0].0
    };

    let mut ccd0_entries: Vec<&CpuSetEntry> = by_llc.remove(&ccd0_llc).unwrap_or_default();
    let mut ccd1_entries: Vec<&CpuSetEntry> = by_llc.into_values().flatten().collect();
    ccd0_entries.sort_by_key(|e| (e.logical_processor, e.id));
    ccd1_entries.sort_by_key(|e| (e.logical_processor, e.id));

    let ccd0_mask = ccd0_entries
        .iter()
        .filter(|e| e.logical_processor < 64)
        .fold(0u64, |m, e| m | (1u64 << e.logical_processor));
    let ccd1_mask = ccd1_entries
        .iter()
        .filter(|e| e.logical_processor < 64)
        .fold(0u64, |m, e| m | (1u64 << e.logical_processor));
    let ccd0_sets = ccd0_entries.iter().map(|e| e.id).collect();
    let (ccd0_primary_sets, _) = primary_per_core(&ccd0_entries);
    let ccd1_sets = ccd1_entries.iter().map(|e| e.id).collect();

    CcdTopology {
        is_dual_ccd: true,
        asymmetric_l3,
        ccd0_mask,
        ccd1_mask,
        ccd0_sets,
        ccd0_primary_sets,
        ccd1_sets,
        logical_count,
    }
}

pub fn topology() -> &'static CpuTopology {
    static TOPO: OnceLock<CpuTopology> = OnceLock::new();
    TOPO.get_or_init(|| classify_topology(&query_system_cpu_sets()))
}

pub fn ccd_topology() -> &'static CcdTopology {
    static CCD: OnceLock<CcdTopology> = OnceLock::new();
    CCD.get_or_init(|| classify_ccd_topology(&query_system_cpu_sets(), &l3_caches()))
}

pub fn hybrid_pcore_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        None::<std::ffi::OsString>.is_some_and(|v| v == "1")
            || None::<std::ffi::OsString>.is_some_and(|v| v == "1")
    })
}

pub fn x3d_ccd_pin_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        None::<std::ffi::OsString>.is_some_and(|v| v == "1")
            || None::<std::ffi::OsString>.is_some_and(|v| v == "1")
    })
}

pub(in crate::Runtime::Modules::Placement) const MIN_OFFLOAD_E_CORES: usize = 4;

pub(in crate::Runtime::Modules::Placement) fn parse_e_core_offload_enabled(raw: Option<&str>) -> bool {
    match raw.map(str::trim) {
        Some(v)
            if v == "0"
                || v.eq_ignore_ascii_case("false")
                || v.eq_ignore_ascii_case("off")
                || v.eq_ignore_ascii_case("no") =>
        {
            false
        }
        _ => true,
    }
}

pub fn e_core_offload_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let raw = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            .ok()
            .filter(|v| !v.trim().is_empty())
            .or_else(|| {
                Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
                    .ok()
                    .filter(|v| !v.trim().is_empty())
            });
        parse_e_core_offload_enabled(raw.as_deref())
    })
}

pub(in crate::Runtime::Modules::Placement) fn select_background_offload_sets<'a>(
    topo: &'a CpuTopology,
    ccd: &'a CcdTopology,
    mode: Mode,
    x3d_ccd_pin: bool,
    offload_enabled: bool,
) -> Option<&'a [u32]> {
    if !offload_enabled || mode == Mode::Free {
        return None;
    }
    if topo.is_hybrid && topo.e_core_sets.len() >= MIN_OFFLOAD_E_CORES {
        return Some(topo.e_core_sets.as_slice());
    }
    if ccd.is_dual_ccd && !ccd.ccd1_sets.is_empty() && (x3d_ccd_pin || ccd.asymmetric_l3) {
        return Some(ccd.ccd1_sets.as_slice());
    }
    None
}

pub(in crate::Runtime::Modules::Placement) fn background_offload_sets() -> Option<&'static [u32]> {
    select_background_offload_sets(
        topology(),
        ccd_topology(),
        mode(),
        x3d_ccd_pin_enabled(),
        e_core_offload_enabled(),
    )
}

pub(in crate::Runtime::Modules::Placement) fn parse_title_affinity_mode(raw: Option<&str>) -> TitleAffinityMode {
    match raw.map(str::trim) {
        Some(v) if v.eq_ignore_ascii_case("free") => TitleAffinityMode::Free,
        Some(v) if v.eq_ignore_ascii_case("keep") => TitleAffinityMode::Keep,
        _ => TitleAffinityMode::Remap,
    }
}

pub(in crate::Runtime::Modules::Placement) fn title_affinity_mode() -> TitleAffinityMode {
    static MODE: OnceLock<TitleAffinityMode> = OnceLock::new();
    *MODE.get_or_init(|| {
        parse_title_affinity_mode(
            Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
                
                .ok()
                .as_deref(),
        )
    })
}

pub(in crate::Runtime::Modules::Placement) fn apply_selected_cpu_sets(thread: *mut c_void, sets: &[u32]) -> bool {
    if sets.is_empty() {
        return false;
    }
    let Some(set_fn) = set_thread_selected_cpu_sets_fn() else {
        return false;
    };
    set_fn(thread, sets.as_ptr(), sets.len() as u32) != 0
}

pub fn prefer_p_cores() -> bool {
    if mode() != Mode::Hybrid {
        return false;
    }
    let topo = topology();
    topo.is_hybrid && apply_selected_cpu_sets(current_thread(), &topo.p_core_sets)
}
