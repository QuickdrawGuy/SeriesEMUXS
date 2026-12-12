use super::*;

fn slot<F: Copy>(object: &Object, offset: usize) -> F {
    // SAFETY: test helper reading a COM vtable slot at byte `offset` on static `Object`.
    unsafe {
        std::mem::transmute_copy(&*object.table().add(offset / std::mem::size_of::<usize>()))
    }
}

type Indexed = extern "system" fn(This, u32, *mut This) -> HRESULT;

fn cand(
    name: &str,
    dedicated_mb: u64,
    has_monitor: bool,
    rank: usize,
) -> AdapterCandidate<usize> {
    AdapterCandidate {
        adapter: rank,
        name: name.to_owned(),
        dedicated_bytes: dedicated_mb << 20,
        has_monitor,
        luid: LUID {
            LowPart: rank as u32,
            HighPart: 0,
        },
        high_perf_rank: rank,
    }
}

#[test]
fn hybrid_ryzen_with_rtx_5090_laptop_always_picks_dgpu() {
    let cards = vec![
        cand("AMD Radeon(TM) 610M", 2048, true, 1),
        cand("NVIDIA GeForce RTX 5090 Laptop GPU", 24463, false, 0),
    ];
    let sel = select_adapter(cards, None).expect("adapter selected");
    assert_eq!(sel.name, "NVIDIA GeForce RTX 5090 Laptop GPU");
    assert_eq!(sel.dedicated_bytes >> 20, 24463);

    let igpu_first = vec![
        cand("AMD Radeon(TM) 610M", 4096, true, 0),
        cand("NVIDIA GeForce RTX 5090 Laptop GPU", 24463, false, 1),
    ];
    let sel2 = select_adapter(igpu_first, None).expect("adapter selected");
    assert_eq!(sel2.name, "NVIDIA GeForce RTX 5090 Laptop GPU");
}

#[test]
fn semu_adapter_override_and_desktop_dual_dgpu_and_intel_hybrid() {
    let cards = vec![
        cand("AMD Radeon(TM) 610M", 512, true, 1),
        cand("NVIDIA GeForce RTX 5090 Laptop GPU", 24463, false, 0),
    ];
    let sel = select_adapter(cards, Some("610m")).expect("override matched");
    assert_eq!(sel.name, "AMD Radeon(TM) 610M");

    let desktop = vec![
        cand("AMD Radeon(TM) Graphics", 2048, true, 2),
        cand("NVIDIA GeForce RTX 5070", 12288, true, 1),
        cand("NVIDIA GeForce RTX 5060 Ti", 16384, false, 0),
    ];
    assert_eq!(
        select_adapter(desktop, None).unwrap().name,
        "NVIDIA GeForce RTX 5070"
    );

    let intel_hybrid = vec![
        cand("Intel(R) Arc(TM) Graphics", 2048, true, 1),
        cand("NVIDIA GeForce RTX 4070 Laptop GPU", 8188, false, 0),
    ];
    assert_eq!(
        select_adapter(intel_hybrid, None).unwrap().name,
        "NVIDIA GeForce RTX 4070 Laptop GPU"
    );
}

#[test]
fn intel_arc_discrete_mobile_pro_and_integrated_classification() {
    for discrete in [
        "Intel(R) Arc(TM) A770 Graphics",
        "Intel(R) Arc(TM) A770M Graphics",
        "Intel(R) Arc(TM) A370M Graphics",
        "Intel(R) Arc(TM) B580 Graphics",
        "Intel(R) Arc(TM) B50 Graphics",
        "Intel(R) Arc(TM) Pro A40 Graphics",
        "Intel(R) Arc(TM) Pro A60M Graphics",
        "Intel(R) Arc(TM) Pro B60 Graphics",
        "Intel(R) Arc(TM) Mobile Graphics",
    ] {
        assert!(!is_integrated_gpu(discrete), "{discrete} must be discrete");
        assert!(
            is_known_discrete_name(&discrete.to_ascii_uppercase()),
            "{discrete} must match known discrete"
        );
    }
    for integrated in [
        "Intel(R) Arc(TM) Graphics",
        "Intel Arc Graphics",
        "Intel(R) Arc(TM) 130V GPU",
        "Intel(R) Arc(TM) 140V GPU",
        "Intel(R) Arc(TM) 130T GPU",
        "Intel(R) Arc(TM) 140T GPU",
        "Intel(R) UHD Graphics 770",
        "Intel(R) Iris(R) Xe Graphics",
    ] {
        assert!(
            is_integrated_gpu(integrated),
            "{integrated} must be integrated"
        );
    }

    let arc_pro_laptop = vec![
        cand("Intel(R) Iris(R) Xe Graphics", 2048, true, 0),
        cand("Intel(R) Arc(TM) Pro A60M Graphics", 8192, false, 1),
    ];
    let ranked = rank_adapters(arc_pro_laptop, None);
    assert_eq!(ranked.len(), 2);
    assert_eq!(ranked[0].name, "Intel(R) Arc(TM) Pro A60M Graphics");
    assert_eq!(ranked[1].name, "Intel(R) Iris(R) Xe Graphics");

    let arc_mobile_laptop = vec![
        cand("Intel(R) UHD Graphics", 128, true, 0),
        cand("Intel(R) Arc(TM) Mobile Graphics", 4096, false, 1),
    ];
    assert_eq!(
        select_adapter(arc_mobile_laptop, None).unwrap().name,
        "Intel(R) Arc(TM) Mobile Graphics"
    );

    let core_ultra_only = vec![cand("Intel(R) Arc(TM) Graphics", 128, true, 0)];
    assert_eq!(
        select_adapter(core_ultra_only, None).unwrap().name,
        "Intel(R) Arc(TM) Graphics"
    );
}

#[test]
fn vram_tier_classifies_8gb_10gb_12gb_16gb_24gb() {
    assert_eq!(VramTier::from_dedicated_mb(7_968), VramTier::Tight8Gb);
    assert_eq!(VramTier::from_dedicated_mb(8_192), VramTier::Tight8Gb);
    assert!(VramTier::Tight8Gb.is_8gb_class());
    assert!(VramTier::Tight8Gb.is_under_10gb());
    assert_eq!(VramTier::Tight8Gb.recommended_fg_cap(), 2);

    assert_eq!(VramTier::from_dedicated_mb(10_067), VramTier::Mid10Gb);
    assert_eq!(VramTier::from_dedicated_mb(10_240), VramTier::Mid10Gb);
    assert!(!VramTier::Mid10Gb.is_8gb_class());
    assert!(VramTier::Mid10Gb.is_10gb_or_under());

    assert_eq!(VramTier::from_dedicated_mb(12_288), VramTier::Standard12Gb);
    assert_eq!(VramTier::Standard12Gb.recommended_fg_cap(), 4);
    assert_eq!(VramTier::from_dedicated_mb(16_384), VramTier::High16Gb);
    assert_eq!(VramTier::from_dedicated_mb(24_463), VramTier::Ultra24GbPlus);
}

#[test]
fn present_result_classifies_device_loss_occluded_and_tearing_refusal() {
    assert_eq!(
        classify_present_result(windows::core::HRESULT(0), true),
        PresentOutcome::Ok
    );
    assert_eq!(
        classify_present_result(
            windows::core::HRESULT(DXGI_STATUS_OCCLUDED_CODE as i32),
            true
        ),
        PresentOutcome::Occluded
    );
    for code in [
        DXGI_ERROR_DEVICE_REMOVED_CODE,
        DXGI_ERROR_DEVICE_HUNG_CODE,
        DXGI_ERROR_DEVICE_RESET_CODE,
        DXGI_ERROR_DRIVER_INTERNAL_ERROR_CODE,
    ] {
        assert_eq!(
            classify_present_result(windows::core::HRESULT(code as i32), true),
            PresentOutcome::DeviceLost(code)
        );
    }
    let invalid_call = windows::core::HRESULT(0x887A_0001_u32 as i32);
    assert_eq!(
        classify_present_result(invalid_call, true),
        PresentOutcome::TearingRefused(0x887A_0001)
    );
    assert_eq!(
        classify_present_result(invalid_call, false),
        PresentOutcome::OtherError(0x887A_0001)
    );
}

#[test]
fn window_caption_brands_semu() {
    assert!(
        format_window_caption("", 60.0, 16.7, 1200.0, None, None).starts_with("SeriesEmu | SeriesEmu ")
    );
    assert_eq!(
        format_window_caption("SeriesEmu", 60.0, 16.7, 1200.0, None, None),
        "SeriesEmu | SeriesEmu 60 fps"
    );
    let with_fg = format_window_caption(
        "SeriesEmu",
        45.0,
        22.2,
        1500.0,
        Some(90.0),
        Some(" (focus paused)"),
    );
    assert_eq!(with_fg, "SeriesEmu | SeriesEmu 90 fps");
}

#[test]
fn out_of_range_enumeration_clears_output() {
    for (object, offset, method) in [
        (&FACTORY_OBJECT, 0x38, "EnumAdapters"),
        (&FACTORY_OBJECT, 0x60, "EnumAdapters1"),
        (&ADAPTER_OBJECT, 0x38, "EnumOutputs"),
    ] {
        let enumerate = slot::<Indexed>(object, offset);
        let mut out = object as This;
        assert_eq!(enumerate(object, 1, &mut out), NOT_FOUND, "{method}");
        assert!(out.is_null(), "{method} left a stale output pointer");
    }
}

#[test]
fn focus_helpers_identify_owned_windows_and_pause() {
    assert!(Focus::counts_as_ours(0x10, 0x10, 0x10));
    assert!(Focus::counts_as_ours(0x30, 0x10, 0x10));
    assert!(!Focus::counts_as_ours(0x20, 0x20, 0x10));
    assert!(Focus::paused_out_of_focus(false, 40, 40));
    assert!(!Focus::paused_out_of_focus(true, 40, 40));
    assert!(!Focus::paused_out_of_focus(false, 40, 80));
    assert_eq!(Focus::file_name(r"C:\Dir\other.exe"), "other.exe");
}
