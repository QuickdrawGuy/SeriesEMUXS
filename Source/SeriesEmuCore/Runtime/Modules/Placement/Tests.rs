use super::*;

fn synthetic_ultra_9_185h_3tier() -> Vec<CpuSetEntry> {
    let mut out = Vec::with_capacity(22);
    for lp in 0..12u8 {
        out.push(CpuSetEntry {
            id: 256 + u32::from(lp),
            group: 0,
            logical_processor: lp,
            core_index: lp / 2,
            last_level_cache: 0,
            efficiency_class: 2,
        });
    }
    for e in 0..8u8 {
        let lp = 12 + e;
        out.push(CpuSetEntry {
            id: 256 + u32::from(lp),
            group: 0,
            logical_processor: lp,
            core_index: 6 + e,
            last_level_cache: 0,
            efficiency_class: 1,
        });
    }
    for lpe in 0..2u8 {
        let lp = 20 + lpe;
        out.push(CpuSetEntry {
            id: 256 + u32::from(lp),
            group: 0,
            logical_processor: lp,
            core_index: 14 + lpe,
            last_level_cache: 1,
            efficiency_class: 0,
        });
    }
    out
}

fn synthetic_i9_14900k() -> Vec<CpuSetEntry> {
    let mut out = Vec::with_capacity(32);
    for lp in 0..16u8 {
        out.push(CpuSetEntry {
            id: 256 + u32::from(lp),
            group: 0,
            logical_processor: lp,
            core_index: lp / 2,
            last_level_cache: 0,
            efficiency_class: 1,
        });
    }
    for e in 0..16u8 {
        let lp = 16 + e;
        out.push(CpuSetEntry {
            id: 256 + u32::from(lp),
            group: 0,
            logical_processor: lp,
            core_index: 8 + e,
            last_level_cache: 0,
            efficiency_class: 0,
        });
    }
    out
}

fn synthetic_ultra_7_265k() -> Vec<CpuSetEntry> {
    const FAST: [u8; 8] = [0, 1, 6, 7, 8, 9, 18, 19];
    (0..20u8)
        .map(|lp| CpuSetEntry {
            id: 256 + u32::from(lp),
            group: 0,
            logical_processor: lp,
            core_index: lp,
            last_level_cache: 0,
            efficiency_class: u8::from(FAST.contains(&lp)),
        })
        .collect()
}

fn synthetic_ryzen_9955hx3d() -> Vec<CpuSetEntry> {
    (0..32u8)
        .map(|lp| CpuSetEntry {
            id: 256 + u32::from(lp),
            group: 0,
            logical_processor: lp,
            core_index: lp / 2,
            last_level_cache: if lp < 16 { 0 } else { 16 },
            efficiency_class: 0,
        })
        .collect()
}

fn synthetic_ryzen_9800x3d() -> Vec<CpuSetEntry> {
    (0..16u8)
        .map(|lp| CpuSetEntry {
            id: 256 + u32::from(lp),
            group: 0,
            logical_processor: lp,
            core_index: lp / 2,
            last_level_cache: 0,
            efficiency_class: 0,
        })
        .collect()
}

#[test]
fn mode_resolution_composes_semu_and_semu_aliases() {
    assert_eq!(resolve_mode(None, None, false, false), Mode::Fast);
    assert_eq!(resolve_mode(None, None, false, true), Mode::Fast);

    assert_eq!(resolve_mode(None, None, true, true), Mode::Hybrid);
    assert_eq!(resolve_mode(None, None, true, false), Mode::Fast);

    assert_eq!(resolve_mode(None, Some("0"), true, true), Mode::Hybrid);

    assert_eq!(resolve_mode(None, Some("1"), false, false), Mode::Fast);
    assert_eq!(resolve_mode(None, Some("title"), false, false), Mode::Title);
    assert_eq!(resolve_mode(None, Some("free"), false, false), Mode::Free);
    assert_eq!(resolve_mode(None, Some("0"), false, false), Mode::Free);

    assert_eq!(
        resolve_mode(Some("free"), Some("1"), true, true),
        Mode::Free
    );
    assert_eq!(resolve_mode(Some("title"), None, true, true), Mode::Title);
    assert_eq!(
        resolve_mode(Some("hybrid"), None, false, true),
        Mode::Hybrid
    );
    assert_eq!(resolve_mode(Some("hybrid"), None, false, false), Mode::Fast);
    assert_eq!(parse_title_affinity_mode(None), TitleAffinityMode::Remap);
    assert_eq!(
        parse_title_affinity_mode(Some("free")),
        TitleAffinityMode::Free
    );
    assert_eq!(
        parse_title_affinity_mode(Some("KEEP")),
        TitleAffinityMode::Keep
    );
}

#[test]
fn ultra_9_185h_3tier_and_2class_llc_split_exclude_lpe() {
    let topo = classify_topology(&synthetic_ultra_9_185h_3tier());
    assert!(topo.is_hybrid);
    assert_eq!(topo.p_core_physical_count, 6);
    assert_eq!(topo.e_core_physical_count, 8);
    assert_eq!(topo.lpe_core_physical_count, 2);
    assert_eq!(topo.p_core_primary_lps, vec![0, 2, 4, 6, 8, 10]);
    assert_eq!(topo.e_core_sets, (268..276).collect::<Vec<_>>());
    assert_eq!(topo.lpe_core_sets, vec![276, 277]);
    assert_eq!(topo.compute_tile_sets.len(), 20);

    let all_e: usize = (12..20).fold(0, |m, lp| m | (1 << lp));
    let all_p_primary: usize = [0, 2, 4, 6, 8, 10].iter().fold(0, |m, &lp| m | (1 << lp));
    let lpe_mask: usize = (1 << 20) | (1 << 21);
    assert_eq!(remap_title_affinity_mask_for(&topo, 0x1F00), all_e);
    assert_eq!(remap_title_affinity_mask_for(&topo, 0x3F00), all_e);
    assert_eq!(
        remap_title_affinity_mask_for(&topo, 0x00FF),
        all_p_primary | all_e
    );
    assert_eq!(remap_title_affinity_mask_for(&topo, 0x00FF) & lpe_mask, 0);
    assert_eq!(remap_title_affinity_mask_for(&topo, 1 << 0), 1 << 0);
    assert_eq!(remap_title_affinity_mask_for(&topo, 1 << 1), 1 << 2);
    assert_eq!(
        remap_title_affinity_mask_for(&topo, 1 << 13).count_ones(),
        1
    );
    assert_eq!(remap_title_affinity_mask_for(&topo, 1 << 13) & lpe_mask, 0);

    let mut two_class = synthetic_ultra_9_185h_3tier();
    for e in &mut two_class {
        e.efficiency_class = if e.efficiency_class == 2 { 1 } else { 0 };
    }
    let topo2 = classify_topology(&two_class);
    assert!(topo2.is_hybrid);
    assert_eq!(topo2.e_core_physical_count, 8);
    assert_eq!(topo2.lpe_core_physical_count, 2);
    assert_eq!(topo2.lpe_core_sets, vec![276, 277]);
}

#[test]
fn i9_14900k_and_ultra_7_265k_remap_cleanly() {
    let t14 = classify_topology(&synthetic_i9_14900k());
    assert!(t14.is_hybrid);
    assert_eq!(t14.p_core_physical_count, 8);
    assert_eq!(t14.e_core_physical_count, 16);
    let p_primary: usize = (0..8).fold(0, |m, c| m | (1 << (c * 2)));
    let all_e: usize = (16..32).fold(0, |m, lp| m | (1 << lp));
    assert_eq!(remap_title_affinity_mask_for(&t14, 0x00FF), p_primary);
    assert_eq!(remap_title_affinity_mask_for(&t14, 0x1F00), all_e);

    let t265 = classify_topology(&synthetic_ultra_7_265k());
    assert!(t265.is_hybrid);
    assert_eq!(t265.p_core_primary_lps, vec![0, 1, 6, 7, 8, 9, 18, 19]);
    let expected_p: usize = [0, 1, 6, 7, 8, 9, 18, 19]
        .iter()
        .fold(0, |m, &p| m | (1 << p));
    let expected_e: usize = [2, 3, 4, 5, 10, 11, 12, 13, 14, 15, 16, 17]
        .iter()
        .fold(0, |m, &p| m | (1 << p));
    assert_eq!(remap_title_affinity_mask_for(&t265, 0x00FF), expected_p);
    assert_eq!(remap_title_affinity_mask_for(&t265, 0x3F00), expected_e);
}

#[test]
fn dual_ccd_x3d_and_single_ccd_classification() {
    let sets = synthetic_ryzen_9955hx3d();
    let asym = [(96 << 20, 0x0000_FFFFu64), (32 << 20, 0xFFFF_0000u64)];
    let ccd = classify_ccd_topology(&sets, &asym);
    assert!(ccd.is_dual_ccd);
    assert!(ccd.asymmetric_l3);
    assert_eq!(ccd.ccd0_mask, 0x0000_FFFF);
    assert_eq!(ccd.ccd1_mask, 0xFFFF_0000);
    assert_eq!(ccd.ccd0_primary_sets.len(), 8);

    let swapped = [(32 << 20, 0x0000_FFFFu64), (96 << 20, 0xFFFF_0000u64)];
    let ccd_swapped = classify_ccd_topology(&sets, &swapped);
    assert!(ccd_swapped.is_dual_ccd);
    assert!(ccd_swapped.asymmetric_l3);
    assert_eq!(ccd_swapped.ccd0_mask, 0xFFFF_0000);
    assert_eq!(ccd_swapped.ccd1_mask, 0x0000_FFFF);

    let uniform = [(32 << 20, 0x0000_FFFFu64), (32 << 20, 0xFFFF_0000u64)];
    let ccd_uni = classify_ccd_topology(&sets, &uniform);
    assert!(ccd_uni.is_dual_ccd);
    assert!(!ccd_uni.asymmetric_l3);
    assert_eq!(ccd_uni.ccd0_mask, 0x0000_FFFF);

    let s9800 = synthetic_ryzen_9800x3d();
    assert!(!classify_topology(&s9800).is_hybrid);
    assert!(!classify_ccd_topology(&s9800, &[(96 << 20, 0xFFFF)]).is_dual_ccd);

    let cores_16c: Vec<(u8, u64)> = (0..16).map(|c| (0u8, 0b11u64 << (2 * c))).collect();
    assert_eq!(select_better_mask(&cores_16c, &asym), Some(0x0000_FFFF));

    let mapped_16 = select_physical_cores(&cores_16c);
    assert_eq!(
        unpack_console_mask(&mapped_16, 0x1F00),
        Placed::Host(0x03FF_0000)
    );
    let cores_8c: Vec<(u8, u64)> = (0..8).map(|c| (0u8, 0b11u64 << (2 * c))).collect();
    let mapped_8 = select_physical_cores(&cores_8c);
    assert_eq!(mapped_8, Err(NoCores::Few(8)));
    assert_eq!(unpack_console_mask(&mapped_8, 0x1F00), Placed::Dropped);
    assert_eq!(listed(0x1F00), "8-12");
}

#[test]
fn live_host_cpu_sets_never_mutate_process_affinity() {
    let before = process_affinity_mask().expect("process affinity mask");
    let entries = query_system_cpu_sets();
    assert!(!entries.is_empty(), "host OS must report CPU sets");
    let topo = classify_topology(&entries);
    assert_eq!(topo.is_hybrid, !topo.is_non_hybrid);
    assert_eq!(topo.logical_count, entries.len());
    let after = process_affinity_mask().expect("process affinity mask");
    assert_eq!(before, after);
}

#[cfg(target_arch = "x86_64")]
fn read_mxcsr() -> u32 {
    let mut csr = 0u32;
    // SAFETY: reads this thread's SSE control word.
    unsafe { std::arch::asm!("stmxcsr [{}]", in(reg) &raw mut csr, options(nostack)) };
    csr
}

#[cfg(target_arch = "x86_64")]
extern "system" fn report_mxcsr(out: *mut c_void) -> u32 {
    let tiny = std::hint::black_box(f32::from_bits(1));
    let csr = read_mxcsr();
    let prod = (tiny * std::hint::black_box(1.0f32)).to_bits();
    // SAFETY: the test passes a `[u32; 2]` that outlives the thread.
    unsafe { out.cast::<[u32; 2]>().write([csr, prod]) };
    7
}

#[cfg(target_arch = "x86_64")]
#[test]
fn title_threads_flush_denormals() {
    let mut seen = [0u32; 2];
    let thread = CreateThread(
        std::ptr::null(),
        0,
        report_mxcsr as *const c_void,
        (&raw mut seen).cast(),
        0,
        std::ptr::null_mut(),
    );
    assert!(!thread.is_null());
    let wait = host!("kernel32.dll", "WaitForSingleObject": extern "system" fn(*mut c_void, u32) -> u32);
    let code = host!("kernel32.dll", "GetExitCodeThread": extern "system" fn(*mut c_void, *mut u32) -> i32);
    assert_eq!(wait(thread, 10_000), 0);
    let mut exit = 0;
    assert!(code(thread, &mut exit) != 0);
    assert_eq!(exit, 7);
    assert_eq!(seen[0] & FTZ_DAZ, FTZ_DAZ, "mxcsr {:#x}", seen[0]);
    assert_eq!(
        seen[0] & 0x1F80,
        0x1F80,
        "exception masks preserved {:#x}",
        seen[0]
    );
    assert_eq!(seen[1], 0, "the denormal was kept");
    host!("kernel32.dll", "CloseHandle": extern "system" fn(*mut c_void) -> i32)(thread);
}

#[test]
fn e_core_offload_gating_and_runtime_thread_classifier() {
    assert!(parse_e_core_offload_enabled(None));
    assert!(parse_e_core_offload_enabled(Some("")));
    assert!(parse_e_core_offload_enabled(Some("1")));
    assert!(!parse_e_core_offload_enabled(Some("0")));
    assert!(!parse_e_core_offload_enabled(Some("off")));
    assert!(!parse_e_core_offload_enabled(Some("FALSE")));
    assert!(!parse_e_core_offload_enabled(Some("no")));

    let no_ccd = classify_ccd_topology(&[], &[]);

    let u185h = classify_topology(&synthetic_ultra_9_185h_3tier());
    let selected = select_background_offload_sets(&u185h, &no_ccd, Mode::Fast, false, true);
    assert_eq!(selected, Some(u185h.e_core_sets.as_slice()));
    assert_eq!(selected.unwrap().len(), 8);
    for lpe in &u185h.lpe_core_sets {
        assert!(
            !selected.unwrap().contains(lpe),
            "LP-E set {lpe} must be excluded"
        );
    }

    assert_eq!(
        select_background_offload_sets(&u185h, &no_ccd, Mode::Fast, false, false),
        None
    );
    assert_eq!(
        select_background_offload_sets(&u185h, &no_ccd, Mode::Free, false, true),
        None
    );

    let mut tiny_hybrid = Vec::new();
    for lp in 0..8u8 {
        tiny_hybrid.push(CpuSetEntry {
            id: 256 + u32::from(lp),
            group: 0,
            logical_processor: lp,
            core_index: lp / 2,
            last_level_cache: 0,
            efficiency_class: 2,
        });
    }
    for e in 0..3u8 {
        tiny_hybrid.push(CpuSetEntry {
            id: 264 + u32::from(e),
            group: 0,
            logical_processor: 8 + e,
            core_index: 4 + e,
            last_level_cache: 0,
            efficiency_class: 1,
        });
    }
    for lpe in 0..2u8 {
        tiny_hybrid.push(CpuSetEntry {
            id: 267 + u32::from(lpe),
            group: 0,
            logical_processor: 11 + lpe,
            core_index: 7 + lpe,
            last_level_cache: 1,
            efficiency_class: 0,
        });
    }
    let tiny_topo = classify_topology(&tiny_hybrid);
    assert!(tiny_topo.is_hybrid);
    assert_eq!(tiny_topo.e_core_sets.len(), 3);
    assert_eq!(tiny_topo.lpe_core_sets.len(), 2);
    assert_eq!(
        select_background_offload_sets(&tiny_topo, &no_ccd, Mode::Fast, false, true),
        None,
        "fewer than 4 compute-tile E-cores must not enable E-core offload"
    );

    tiny_hybrid.push(CpuSetEntry {
        id: 269,
        group: 0,
        logical_processor: 13,
        core_index: 9,
        last_level_cache: 0,
        efficiency_class: 1,
    });
    let four_e_topo = classify_topology(&tiny_hybrid);
    assert_eq!(four_e_topo.e_core_sets.len(), 4);
    assert_eq!(
        select_background_offload_sets(&four_e_topo, &no_ccd, Mode::Hybrid, false, true),
        Some(four_e_topo.e_core_sets.as_slice())
    );

    let r9_entries = synthetic_ryzen_9955hx3d();
    let r9_topo = classify_topology(&r9_entries);
    let r9_asym =
        classify_ccd_topology(&r9_entries, &[(96 << 20, 0xFFFF), (32 << 20, 0xFFFF_0000)]);
    assert_eq!(
        select_background_offload_sets(&r9_topo, &r9_asym, Mode::Fast, false, true),
        Some(r9_asym.ccd1_sets.as_slice())
    );
    assert_eq!(
        select_background_offload_sets(&r9_topo, &r9_asym, Mode::Fast, false, false),
        None
    );
    let r9_uniform =
        classify_ccd_topology(&r9_entries, &[(32 << 20, 0xFFFF), (32 << 20, 0xFFFF_0000)]);
    assert_eq!(
        select_background_offload_sets(&r9_topo, &r9_uniform, Mode::Fast, false, true),
        None
    );
    assert_eq!(
        select_background_offload_sets(&r9_topo, &r9_uniform, Mode::Fast, true, true),
        Some(r9_uniform.ccd1_sets.as_slice())
    );

    let s9800 = synthetic_ryzen_9800x3d();
    let t9800 = classify_topology(&s9800);
    let c9800 = classify_ccd_topology(&s9800, &[(96 << 20, 0xFFFF)]);
    assert_eq!(
        select_background_offload_sets(&t9800, &c9800, Mode::Fast, true, true),
        None
    );

    assert!(should_offload_runtime_thread(
        Some("D3D Background Thread"),
        None,
        0
    ));
    assert!(should_offload_runtime_thread(
        Some("D3D12 Background Compile"),
        Some("ntdll.dll"),
        -1
    ));
    assert!(should_offload_runtime_thread(
        None,
        Some("d3d12core.dll"),
        0
    ));
    assert!(should_offload_runtime_thread(
        None,
        Some("NVWGF2UMX.DLL"),
        0
    ));
    assert!(should_offload_runtime_thread(
        None,
        Some("atidxx64.dll"),
        -2
    ));
    assert!(should_offload_runtime_thread(
        None,
        Some("igd12umd64.dll"),
        0
    ));

    assert!(!should_offload_runtime_thread(
        Some("SeriesEmu-submit"),
        Some("d3d12core.dll"),
        0
    ));
    assert!(!should_offload_runtime_thread(
        Some("Audio Render"),
        Some("nvwgf2umx.dll"),
        0
    ));
    assert!(!should_offload_runtime_thread(
        Some("DXGI Present"),
        Some("d3d12core.dll"),
        0
    ));
    assert!(!should_offload_runtime_thread(
        Some("D3D Background Thread"),
        Some("d3d12core.dll"),
        2
    ));
    assert!(!should_offload_runtime_thread(
        None,
        Some("nvwgf2umx.dll"),
        1
    ));
    assert!(!should_offload_runtime_thread(
        None,
        Some("nvwgf2umx.dll"),
        15
    ));
    assert!(!should_offload_runtime_thread(
        None,
        Some("nvwgf2umx.dll"),
        i32::MAX
    ));
    assert!(!should_offload_runtime_thread(
        None,
        Some("kernel32.dll"),
        0
    ));
}
