use super::*;

#[test]
fn with_views_replaces_generic_rtas_ordering_without_conflict() {
    let host = HostShader {
        stage: HwStage::Cs,
        dxil: Vec::new(),
        user_data: vec![
            UserData {
                index: 0,
                slot: 0,
                root: RootType::Table,
                dword: 0,
            },
            UserData {
                index: 1,
                slot: 1,
                root: RootType::Other(USER_RTAS),
                dword: 8,
            },
            UserData {
                index: 2,
                slot: 1,
                root: RootType::Other(USER_RTAS + 1),
                dword: 24,
            },
            UserData {
                index: 3,
                slot: 0,
                root: RootType::Other(USER_RTAS_HEAP),
                dword: 0,
            },
        ],
        samplers: Vec::new(),
        static_samplers: Vec::new(),
        root_cbvs: Vec::new(),
        root_srvs: vec![SLOT_TABLES, SLOT_RTAS, SLOT_RTAS + 1],
        root_uavs: Vec::new(),
        root_indexed_views: Vec::new(),
        half_views: Vec::new(),
        half_accesses: 0,
        lds_meetings: [0; 2],
        constant_reads: Vec::new(),
        slot_views: Vec::new(),
    };
    let declared = [
        View {
            k: 0,
            slot: 1,
            dword: 24,
            positions: true,
        },
        View {
            k: 1,
            slot: 1,
            dword: 8,
            positions: false,
        },
    ];
    let out = with_views(&host, &declared).expect("views should install cleanly");
    assert!(out.root_srvs.contains(&SLOT_RTAS));
    assert!(out.root_srvs.contains(&(SLOT_RTAS + 1)));
    assert!(out.root_uavs.contains(&crate::Graphics::RayTracing::SLOT_INSTANCES));
    assert!(out.root_uavs.contains(&crate::Graphics::RayTracing::SLOT_POOL));
    assert!(out.root_uavs.contains(&SLOT_RT_COUNTS));
    assert!(
        !out.user_data
            .iter()
            .any(|u| u.root == RootType::Other(USER_RTAS_HEAP)),
        "USER_RTAS_HEAP should be stripped when replacement declares its own .views"
    );
    let k0 = out
        .user_data
        .iter()
        .find(|u| u.root == RootType::Other(USER_RTAS))
        .expect("k=0 user data");
    assert_eq!((k0.slot, k0.dword), (1, 24));
}

#[test]
fn nvidia_umd_version_parsing_and_oom_range() {
    let pack = |a: u64, b: u64, c: u64, d: u64| (a << 48) | (b << 32) | (c << 16) | d;

    let v61742 = parse_nvidia_umd_version(pack(32, 0, 16, 1742)).expect("617.42");
    assert_eq!(v61742, 61_742);
    assert!(is_nvidia_616_oom_driver(v61742));

    let v61599 = parse_nvidia_umd_version(pack(32, 0, 16, 1599)).expect("615.99");
    assert_eq!(v61599, 61_599);
    assert!(!is_nvidia_616_oom_driver(v61599));

    let v61600 = parse_nvidia_umd_version(pack(32, 0, 16, 1600)).expect("616.00");
    assert_eq!(v61600, 61_600);
    assert!(is_nvidia_616_oom_driver(v61600));

    let v62099 = parse_nvidia_umd_version(pack(32, 0, 16, 2099)).expect("620.99");
    assert_eq!(v62099, 62_099);
    assert!(is_nvidia_616_oom_driver(v62099));

    let v62100 = parse_nvidia_umd_version(pack(32, 0, 16, 2100)).expect("621.00");
    assert_eq!(v62100, 62_100);
    assert!(is_nvidia_616_oom_driver(v62100));

    let v56636 = parse_nvidia_umd_version(pack(32, 0, 15, 6636)).expect("566.36");
    assert_eq!(v56636, 56_636);
    assert!(!is_nvidia_616_oom_driver(v56636));

    let v70100 = parse_nvidia_umd_version(pack(33, 0, 17, 100)).expect("701.00");
    assert_eq!(v70100, 70_100);
    assert!(is_nvidia_616_oom_driver(v70100));

    assert_eq!(parse_nvidia_umd_version(0), None);
    assert_eq!(parse_nvidia_umd_version(pack(32, 0, 9, 1742)), None);
    assert_eq!(parse_nvidia_umd_version(pack(32, 0, 16, 10_000)), None);
}

#[test]
fn compiled_replacement_folder_loads_with_zero_refusals() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("target")
        .join("shader-replace");
    if !dir.is_dir() {
        return;
    }
    let before_refused = REFUSED.load(Relaxed);
    let loaded = read(&dir).expect("shader-replace folder should read cleanly");
    let added_refused = REFUSED.load(Relaxed) - before_refused;
    assert_eq!(
        added_refused, 0,
        "expected 0 refused replacement shader files"
    );
    assert_eq!(
        loaded.len(),
        85,
        "expected all 85 compiled replacement shaders"
    );
    assert_eq!(loaded.values().filter(|f| !f.views.is_empty()).count(), 64);
    assert_eq!(loaded.values().filter(|f| f.interface.is_some()).count(), 5);
    for ((hash, stage), f) in &loaded {
        for b in &f.bindings {
            if b.structure {
                assert!(
                    u8::try_from(b.lower).is_ok_and(is_rtas_slot),
                    "{hash}.{stage} binds RTAS at unexpected register {b}"
                );
            }
        }
    }
}

#[test]
fn digest_hashes_interface_fields_and_hw_rt() {
    let make_file = |iface: Option<Interface>| File {
        path: PathBuf::from("0123456789abcdef.compute.dxil"),
        bytes: vec![1, 2, 3, 4],
        digest_set: false,
        bindings: Vec::new(),
        views: Vec::new(),
        heap: false,
        interface: iface,
        small: None,
    };
    let digest_with = |iface: Option<Interface>, hw_rt: bool| {
        let mut m = HashMap::new();
        m.insert(("0123456789abcdef".to_owned(), "compute"), make_file(iface));
        hash_files(&m, hw_rt)
    };

    let d_none = digest_with(None, false);
    let d_empty = digest_with(Some(Interface::default()), false);
    let d_gb = digest_with(
        Some(Interface {
            group_base: Some(7),
            strides: false,
            samplers: Vec::new(),
        }),
        false,
    );
    let d_gb2 = digest_with(
        Some(Interface {
            group_base: Some(8),
            strides: false,
            samplers: Vec::new(),
        }),
        false,
    );
    let d_strides = digest_with(
        Some(Interface {
            group_base: Some(7),
            strides: true,
            samplers: Vec::new(),
        }),
        false,
    );
    let d_samp_a = digest_with(
        Some(Interface {
            group_base: Some(7),
            strides: true,
            samplers: vec![([1, 2, 3, 4], false)],
        }),
        false,
    );
    let d_samp_b = digest_with(
        Some(Interface {
            group_base: Some(7),
            strides: true,
            samplers: vec![([1, 2, 3, 4], true)],
        }),
        false,
    );
    let d_samp_c = digest_with(
        Some(Interface {
            group_base: Some(7),
            strides: true,
            samplers: vec![([1, 2, 3, 5], true)],
        }),
        false,
    );
    let d_rt = digest_with(Some(Interface::default()), true);

    let all = [
        d_none, d_empty, d_gb, d_gb2, d_strides, d_samp_a, d_samp_b, d_samp_c, d_rt,
    ];
    for i in 0..all.len() {
        for j in (i + 1)..all.len() {
            assert_ne!(all[i], all[j], "digest pair ({i}, {j}) should differ");
        }
    }
}
