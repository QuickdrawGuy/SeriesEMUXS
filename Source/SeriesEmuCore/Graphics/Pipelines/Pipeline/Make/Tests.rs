use super::*;

#[test]
fn parse_wait_budget_handles_opt_in_values() {
    assert_eq!(
        parse_wait_budget(None),
        Some(Duration::from_millis(DEFAULT_PIPELINE_WAIT_MS))
    );
    assert_eq!(parse_wait_budget(Some("")), None);
    assert_eq!(parse_wait_budget(Some("0")), None);
    assert_eq!(parse_wait_budget(Some(" 0 ")), None);
    assert_eq!(parse_wait_budget(Some("-5")), None);
    assert_eq!(parse_wait_budget(Some("invalid")), None);
    assert_eq!(parse_wait_budget(Some("8")), Some(Duration::from_millis(8)));
    assert_eq!(
        parse_wait_budget(Some(" 12 ")),
        Some(Duration::from_millis(12))
    );
}

#[test]
fn wait_once_stamps_all_cold_psos_when_frame_budget_exhausted() {
    let psos: Vec<Pending> = (0..4).map(|_| Pending::new(Vec::new(), None)).collect();
    let budget = Duration::from_millis(33);
    let mut spent = (u64::MAX, Duration::ZERO);

    assert_eq!(
        reserve_wait_budget(&psos[0], 100, budget, true, &mut spent),
        ReserveWait::Wait(budget)
    );
    for p in &psos[1..] {
        assert_eq!(
            reserve_wait_budget(p, 100, budget, true, &mut spent),
            ReserveWait::BudgetExhausted
        );
    }
    for p in &psos {
        assert_eq!(p.waited_frame.load(Ordering::Relaxed), 100);
    }

    for p in &psos {
        assert_eq!(
            reserve_wait_budget(p, 101, budget, true, &mut spent),
            ReserveWait::SkippedOnce
        );
    }
    assert_eq!(spent.0, 100);

    let fresh = Pending::new(Vec::new(), None);
    assert_eq!(
        reserve_wait_budget(&fresh, 101, budget, true, &mut spent),
        ReserveWait::Wait(budget)
    );
    assert_eq!(fresh.waited_frame.load(Ordering::Relaxed), 101);
}

#[test]
fn builtin_early_keys_load_and_parse_cleanly() {
    let mut set = HashSet::new();
    parse_early_keys(BUILTIN_EARLY_KEYS, &mut set);
    assert!(set.len() >= 1900);
    assert!(set.iter().all(|k| k.len() == 32));
}

#[test]
fn grouped_lpt_chunks_prioritize_compute_weight_and_split_overflow() {
    let cs_big = super::super::shader("compute", &vec![0x11u8; 4096]);
    let cs_small = super::super::shader("compute", &vec![0x22u8; 512]);
    let ms_heavy = super::super::shader("mesh", &vec![0x33u8; 2048]);
    let ps_heavy = super::super::shader("pixel", &vec![0x44u8; 1024]);
    let vs_light = super::super::shader("vertex", &vec![0x55u8; 128]);
    let ps_light = super::super::shader("pixel", &vec![0x66u8; 128]);

    let p_cs_small = Arc::new(Pending::new(vec![cs_small], None));
    let p_cs_big = Arc::new(Pending::new(vec![cs_big], None));
    let p_mesh_1 = Arc::new(Pending::new(
        vec![ms_heavy.clone(), ps_heavy.clone()],
        Some(Box::new(GraphicsState::default())),
    ));
    let p_mesh_2 = Arc::new(Pending::new(
        vec![ms_heavy, ps_heavy],
        Some(Box::new(GraphicsState::default())),
    ));
    let p_mesh_quad = Arc::new(Pending::quad_of(&p_mesh_1));

    assert!(p_cs_big.is_tier1());
    assert!(p_mesh_quad.is_tier1());
    assert!(!p_mesh_1.is_tier1());

    let light_perms: Vec<Arc<Pending>> = (0..6)
        .map(|_| {
            Arc::new(Pending::new(
                vec![vs_light.clone(), ps_light.clone()],
                Some(Box::new(GraphicsState::default())),
            ))
        })
        .collect();

    let mut input = vec![
        light_perms[0].clone(),
        p_mesh_1.clone(),
        p_cs_small.clone(),
        p_mesh_quad.clone(),
        light_perms[1].clone(),
        p_cs_big.clone(),
        light_perms[2].clone(),
        p_mesh_2.clone(),
    ];
    input.extend(light_perms[3..].iter().cloned());

    let chunks = build_grouped_lpt_chunks(input, 4);
    assert_eq!(chunks.len(), 7);
    assert_eq!(chunks.iter().map(Vec::len).sum::<usize>(), 11);

    assert_eq!(chunks[0].len(), 1);
    assert_eq!(chunks[0][0].key(), p_cs_big.key());
    assert_eq!(chunks[1].len(), 1);
    assert_eq!(chunks[1][0].key(), p_cs_small.key());

    assert_eq!(chunks[2].len(), 2);
    assert!(chunks[2].iter().all(|p| p.base.is_none()));
    assert_eq!(chunks[3].len(), 1);
    assert!(chunks[3][0].base.is_some());

    assert_eq!(chunks[4].len(), 4);
    assert_eq!(chunks[4][0].key(), light_perms[0].key());
    assert_eq!(chunks[5].len(), 1);
    assert_eq!(chunks[6].len(), 1);
    assert_eq!(chunks[5][0].key(), light_perms[0].key());
    assert_eq!(chunks[6][0].key(), light_perms[0].key());
}

#[test]
fn warm_graphics_cap_scales_with_ram_and_clamps_to_ram_ceiling() {
    let gib = 1u64 << 30;

    assert_eq!(resolve_warm_graphics_cap(None, Some(16 * gib)), 2_000);
    assert_eq!(resolve_warm_graphics_cap(None, Some(19 * gib)), 2_000);
    assert_eq!(resolve_warm_graphics_cap(None, Some(20 * gib)), 5_000);
    assert_eq!(resolve_warm_graphics_cap(None, Some(23 * gib)), 5_000);
    assert_eq!(resolve_warm_graphics_cap(None, None), 5_000);
    assert_eq!(resolve_warm_graphics_cap(None, Some(24 * gib)), 8_000);
    assert_eq!(resolve_warm_graphics_cap(None, Some(32 * gib)), 8_000);
    assert_eq!(resolve_warm_graphics_cap(None, Some(43 * gib)), 8_000);
    assert_eq!(resolve_warm_graphics_cap(None, Some(44 * gib)), 16_000);
    assert_eq!(resolve_warm_graphics_cap(None, Some(48 * gib)), 16_000);
    assert_eq!(resolve_warm_graphics_cap(None, Some(64 * gib)), 16_000);

    assert_eq!(resolve_warm_graphics_cap(Some("0"), Some(64 * gib)), 0);
    assert_eq!(
        resolve_warm_graphics_cap(Some("3000"), Some(16 * gib)),
        3_000
    );
    assert_eq!(
        resolve_warm_graphics_cap(Some("90000"), Some(16 * gib)),
        4_000
    );
    assert_eq!(
        resolve_warm_graphics_cap(Some("90000"), Some(22 * gib)),
        8_000
    );
    assert_eq!(resolve_warm_graphics_cap(Some("90000"), None), 8_000);
    assert_eq!(
        resolve_warm_graphics_cap(Some("20000"), Some(32 * gib)),
        20_000
    );
    assert_eq!(
        resolve_warm_graphics_cap(Some("90000"), Some(32 * gib)),
        24_000
    );
    assert_eq!(
        resolve_warm_graphics_cap(Some("90000"), Some(44 * gib)),
        90_000
    );
    assert_eq!(
        resolve_warm_graphics_cap(Some("200000"), Some(64 * gib)),
        120_000
    );

    assert_eq!(
        resolve_warm_graphics_cap_with_force(Some("90000"), false, Some(16 * gib)),
        (4_000, Some(90_000))
    );
    assert_eq!(
        resolve_warm_graphics_cap_with_force(Some("90000"), true, Some(16 * gib)),
        (90_000, None)
    );
    assert_eq!(
        resolve_warm_graphics_cap_with_force(Some("200000"), true, Some(16 * gib)),
        (120_000, Some(200_000))
    );
}

#[test]
fn worker_count_capped_by_physical_ram_unless_forced() {
    let gib = 1u64 << 30;
    let mib = 1u64 << 20;

    assert_eq!(ram_worker_cap(Some(16 * gib)), 4);
    assert_eq!(ram_worker_cap(Some(16 * gib + 512 * mib)), 4);
    assert_eq!(ram_worker_cap(Some(16 * gib + 513 * mib)), 4);
    assert_eq!(ram_worker_cap(Some(24 * gib + 512 * mib)), 4);
    assert_eq!(ram_worker_cap(Some(25 * gib)), 12);
    assert_eq!(ram_worker_cap(Some(32 * gib + 512 * mib)), 12);
    assert_eq!(ram_worker_cap(Some(33 * gib)), 16);
    assert_eq!(ram_worker_cap(Some(64 * gib + 512 * mib)), 16);
    assert_eq!(ram_worker_cap(Some(65 * gib)), 24);
    assert_eq!(ram_worker_cap(Some(128 * gib)), 24);

    assert_eq!(
        resolve_worker_count_for(16, None, Some(16 * gib), false),
        (4, Some(8))
    );
    assert_eq!(
        resolve_worker_count_for(16, Some("6"), Some(16 * gib), false),
        (4, Some(6))
    );
    assert_eq!(
        resolve_worker_count_for(16, Some("12"), Some(16 * gib), true),
        (12, None)
    );
    assert_eq!(
        resolve_worker_count_for(4, None, Some(16 * gib), false),
        (2, None)
    );

    assert_eq!(
        resolve_worker_count_for(32, Some("high"), Some(24 * gib), false),
        (4, Some(24))
    );
    assert_eq!(
        resolve_worker_count_for(24, None, Some(32 * gib), false),
        (12, Some(18))
    );
    assert_eq!(
        resolve_worker_count_for(32, None, Some(64 * gib), false),
        (16, Some(24))
    );
    assert_eq!(
        resolve_worker_count_for(32, None, Some(96 * gib), false),
        (24, None)
    );
}

#[test]
fn queue_pops_requested_before_compute_before_graphics() {
    let vs1 = super::super::shader("vertex", b"queue-test-vs-1");
    let ps1 = super::super::shader("pixel", b"queue-test-ps-1");
    let vs2 = super::super::shader("vertex", b"queue-test-vs-2");
    let ps2 = super::super::shader("pixel", b"queue-test-ps-2");
    let vs3 = super::super::shader("vertex", b"queue-test-vs-3");
    let ps3 = super::super::shader("pixel", b"queue-test-ps-3");
    let cs1 = super::super::shader("compute", b"queue-test-cs-1");
    let cs2 = super::super::shader("compute", b"queue-test-cs-2");

    let gfx1 = Arc::new(Pending::new(
        vec![vs1, ps1],
        Some(Box::new(GraphicsState::default())),
    ));
    let gfx2 = Arc::new(Pending::new(
        vec![vs2, ps2],
        Some(Box::new(GraphicsState::default())),
    ));
    let gfx_req = Arc::new(Pending::new(
        vec![vs3, ps3],
        Some(Box::new(GraphicsState::default())),
    ));
    let comp1 = Arc::new(Pending::new(vec![cs1], None));
    let comp2 = Arc::new(Pending::new(vec![cs2], None));

    let mut q = Queue::new();

    assert_eq!(q.push(&gfx1, QUEUED), Some(true));
    assert_eq!(q.push(&gfx2, QUEUED), Some(true));
    assert_eq!(q.push(&comp1, QUEUED), Some(true));
    assert_eq!(q.push(&comp2, QUEUED), Some(true));
    assert_eq!(q.push(&gfx_req, REQUESTED), Some(true));

    assert_eq!(q.push(&gfx2, REQUESTED), Some(false));

    let (p0, req0) = q.pop().expect("first requested");
    assert!(req0);
    assert_eq!(p0.key(), gfx_req.key());

    let (p1, req1) = q.pop().expect("upgraded requested");
    assert!(req1);
    assert_eq!(p1.key(), gfx2.key());

    let (p2, req2) = q.pop().expect("compute 1 ahead of graphics");
    assert!(!req2);
    assert!(p2.computes());
    assert_eq!(p2.key(), comp1.key());

    let (p3, req3) = q.pop().expect("compute 2 ahead of graphics");
    assert!(!req3);
    assert!(p3.computes());
    assert_eq!(p3.key(), comp2.key());

    let (p4, req4) = q.pop().expect("remaining graphics");
    assert!(!req4);
    assert!(!p4.computes());
    assert_eq!(p4.key(), gfx1.key());

    assert!(q.pop().is_none());
}

#[test]
fn trickle_pauses_on_wait_requested_hold_and_memory_pressure() {
    let gib = 1u64 << 30;
    let mib = 1u64 << 20;
    let healthy = Some((16 * gib, 4 * gib, 6 * gib));

    assert!(!trickle_should_pause(0, false, false, 0, healthy));

    assert!(!trickle_should_pause(
        0,
        false,
        false,
        0,
        Some((16 * gib, 3 * gib, 4 * gib))
    ));

    assert!(!trickle_should_pause(0, false, false, 0, None));

    assert!(trickle_should_pause(1, false, false, 0, healthy));
    assert!(trickle_should_pause(0, true, false, 0, healthy));
    assert!(trickle_should_pause(0, false, true, 0, healthy));
    assert!(trickle_should_pause(0, false, false, 1, healthy));

    assert!(trickle_should_pause(
        0,
        false,
        false,
        0,
        Some((16 * gib, 3 * gib - mib, 6 * gib))
    ));
    assert!(trickle_should_pause(
        0,
        false,
        false,
        0,
        Some((16 * gib, 4 * gib, 4 * gib - mib))
    ));

    assert!(!parse_tier2_trickle(None));
    assert!(!parse_tier2_trickle(Some("")));
    assert!(!parse_tier2_trickle(Some("0")));
    assert!(!parse_tier2_trickle(Some("false")));
    assert!(!parse_tier2_trickle(Some("off")));
    assert!(parse_tier2_trickle(Some("1")));
    assert!(parse_tier2_trickle(Some(" true ")));
    assert!(parse_tier2_trickle(Some("ON")));

    assert_eq!(
        trickle_yield_duration(Some(16 * gib), 16),
        Duration::from_millis(100)
    );
    assert_eq!(
        trickle_yield_duration(Some(32 * gib), 8),
        Duration::from_millis(100)
    );
    assert_eq!(
        trickle_yield_duration(Some(32 * gib), 16),
        Duration::from_millis(60)
    );
    assert_eq!(trickle_yield_duration(None, 12), Duration::from_millis(60));
}

#[test]
fn intel_adapter_serializes_pso_workers_unless_overridden() {
    assert_eq!(resolve_worker_pool(8, false, false, false), (8, 4, false));
    assert_eq!(resolve_worker_pool(4, true, false, false), (4, 2, false));

    assert_eq!(resolve_worker_pool(1, false, false, false), (1, 0, false));

    assert_eq!(resolve_worker_pool(12, false, true, false), (1, 0, true));
    assert_eq!(resolve_worker_pool(4, true, true, false), (1, 0, true));

    assert_eq!(resolve_worker_pool(8, false, true, true), (8, 4, false));
    assert_eq!(resolve_worker_pool(4, true, true, true), (4, 2, false));
}

#[test]
fn dropped_once_disables_wait_budget_on_subsequent_draw() {
    let vs = super::super::shader("vertex", &[1u8; 64]);
    let ps = super::super::shader("pixel", &[2u8; 64]);
    let p = Pending::new(vec![vs, ps], Some(Box::new(GraphicsState::default())));
    let budget = Some(Duration::from_millis(8));
    assert!(!p.dropped_once.load(Ordering::Relaxed));
    assert_eq!(budget_for_ready(&p, budget), budget);
    p.dropped_once.store(true, Ordering::Relaxed);
    assert_eq!(budget_for_ready(&p, budget), None);

    let cs = super::super::shader("compute", &[3u8; 64]);
    let pc = Pending::new(vec![cs], None);
    assert_eq!(budget_for_ready(&pc, budget), None);
}

#[test]
fn compile_drop_env_gating_and_lasting_or_screen_protection() {
    use windows::Win32::Graphics::Direct3D12::D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE;

    assert!(parse_compile_drop(None));
    assert!(parse_compile_drop(Some("")));
    assert!(parse_compile_drop(Some("1")));
    assert!(parse_compile_drop(Some("on")));
    assert!(parse_compile_drop(Some("true")));
    assert!(!parse_compile_drop(Some("0")));
    assert!(!parse_compile_drop(Some(" 0 ")));
    assert!(!parse_compile_drop(Some("off")));
    assert!(!parse_compile_drop(Some("OFF")));
    assert!(!parse_compile_drop(Some("false")));

    let vs = super::super::shader("vertex", b"cd-vs-world");
    let ms = super::super::shader("mesh", b"cd-ms-world");
    let ps = super::super::shader("pixel", b"cd-ps-world");
    let cs = super::super::shader("compute", b"cd-cs-world");

    let world_gfx = Pending::new(
        vec![vs.clone(), ps.clone()],
        Some(Box::new(GraphicsState::default())),
    );
    assert!(!world_gfx.screen);
    assert!(!world_gfx.lasting());
    assert!(can_compile_drop_with(&world_gfx, true));
    assert!(!can_compile_drop_with(&world_gfx, false));

    let mut mesh_state = GraphicsState::default();
    mesh_state.targets.NumRenderTargets = 1;
    mesh_state.topology = D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE;
    let world_mesh = Pending::new(vec![ms, ps.clone()], Some(Box::new(mesh_state)));
    assert!(
        !world_mesh.screen,
        "mesh shader draws are never screen passes"
    );
    assert!(can_compile_drop_with(&world_mesh, true));

    let mut screen_state = GraphicsState::default();
    screen_state.targets.NumRenderTargets = 1;
    screen_state.topology = D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE;
    let screen_pso = Pending::new(vec![vs.clone(), ps], Some(Box::new(screen_state)));
    assert!(screen_pso.screen);
    assert!(!can_compile_drop_with(&screen_pso, true));

    let compute_pso = Pending::new(vec![cs], None);
    assert!(compute_pso.lasting());
    assert!(!can_compile_drop_with(&compute_pso, true));

    let bake_ps = Arc::new(Shader {
        stage: "pixel",
        hash: crate::Graphics::Draw::BAKE_PIXEL_SHADERS[0].to_owned(),
        container: Vec::new(),
        translated: OnceLock::new(),
        quad: OnceLock::new(),
        native_meta: OnceLock::new(),
        quad_mask_ps: OnceLock::new(),
    });
    let bake_pso = Pending::new(vec![vs, bake_ps], Some(Box::new(GraphicsState::default())));
    assert!(bake_pso.lasting());
    assert!(!can_compile_drop_with(&bake_pso, true));
}
