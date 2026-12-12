use super::Bitcode::{Attr, Cast, Term, Pred};
use super::Shader::{SLOT_FAULTS, SLOT_MEMORY, Shader, RqOp};
use super::Sites::SLOT_RTAS;
use super::{HostShader, TEST_HW_RT, TEST_HW_RT_LIFT, Lower, Validator};
use crate::ShaderIr::Bvh;
use crate::ShaderIr::Native::{
    ComputeIo, HwStage, NativeProgram, ResourceType, RootParam, RootType, StageIo, UsedResource,
};
use crate::ShaderIr::{Io, IrCore, Resource, Structure};

const THREADS: u32 = 32;

struct HwRt(Option<bool>, Option<u32>);

impl HwRt {
    fn on(on: bool) -> Self {
        Self(
            TEST_HW_RT.replace(Some(on)),
            Lower::TEST_HOST_WAVE.replace(Some(32)),
        )
    }
}

impl Drop for HwRt {
    fn drop(&mut self) {
        TEST_HW_RT.set(self.0);
        Lower::TEST_HOST_WAVE.set(self.1);
    }
}

struct Miss(Option<bool>);

impl Miss {
    fn set(on: bool) -> Self {
        Self(Lower::Intersect::TEST_MISS.replace(Some(on)))
    }
}

impl Drop for Miss {
    fn drop(&mut self) {
        Lower::Intersect::TEST_MISS.set(self.0);
    }
}

fn single_bvh_program(wide: bool) -> Vec<u32> {
    let mut w = vec![
        0xBE85_0380,
        0xF408_0202,
        0xFA00_0000,
        0xF408_0302,
        0xFA00_0020,
        0x3428_0086,
        0xE038_1000,
        0x8002_0114,
        0xE038_1010,
        0x8002_0514,
        0xE038_1020,
        0x8002_0914,
        0xE030_1030,
        0x8002_1114,
    ];
    for k in 0..4u32 {
        w.push(0x7E00_0200 | (13 + k) << 17 | (0x81 + k));
    }

    debug_assert_eq!(1u32.reverse_bits(), Bvh::BOX_SORT);
    w.extend([
        0xBE98_03FF,
        0x0000_0000,
        0xBE99_0B81,
        0xBE9A_03C1,
        0xBE9B_03FF,
        0x8900_03FF,
        0xBE94_037E,
        0x7DAA_2280,
    ]);
    let rsrc = 24u32;
    let first = 0x0000_0D01 | (rsrc >> 2) << 16;
    if wide {
        w.extend([0xF19C_9F07, first, 0x0504_0302, 0x0908_0706, 0x000C_0B0A]);
    } else {
        w.extend([0xF198_9F07, first, 0x0605_0403, 0x0A09_0807, 0x0000_0C0B]);
    }
    w.extend([
        0xBEFE_0314,
        0x342A_0084,
        0xE078_1000,
        0x8003_0D15,
        0xBF81_0000,
    ]);
    w
}

fn synthetic_native(words: &[u32]) -> NativeProgram {
    let table = |kind, at| UsedResource {
        kind,
        root: RootType::Table,
        table_offset_dwords: at,
        lower_bound: 0,
        stride: 4,
        dwords: 4,
        user_data: 4,
        slot: 1,
    };
    NativeProgram {
        stage: HwStage::Cs,
        wave64: false,
        vgprs: 22,
        layout: vec![
            RootParam {
                root: RootType::Constants,
                table_offset_dwords: 0,
                sgprs: 4,
                base_register: 0,
                user_data: 0,
                slot: 0,
            },
            RootParam {
                root: RootType::Table,
                table_offset_dwords: 0,
                sgprs: 1,
                base_register: 0,
                user_data: 4,
                slot: 1,
            },
        ],
        used: vec![table(ResourceType::Srv, 0), table(ResourceType::Uav, 8)],
        io: StageIo::Cs(ComputeIo {
            rsrc2: 5 << 1,
            threads: [THREADS, 1, 1],
        }),
        code: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
    }
}

fn lowered(words: &[u32]) -> Lower::Lowered {
    let native = synthetic_native(words);
    let p = IrCore::build(&native.code, native.wave64, native.vgprs).expect("ir::build");
    let st = Structure::structure(&p).expect("structure");
    let res = Resource::track(&p, &native.layout, native.stage, Some(&st)).expect("resources");
    let io = Io::raise(&p, &native).expect("io::raise");
    let l = Lower::lower(&Lower::Parts {
        native: &native,
        p: &p,
        st: &st,
        io: &io,
        res: &res,
        inputs: Vec::new(),
        outputs: Vec::new(),
        prims: Vec::new(),
        mesh_stride: 0,
    })
    .expect("lowered");
    assert!(l.ray_queries.tlas_srvs.is_empty() || l.ray_queries.lifted() > 0);
    l
}

#[test]
fn a_node_test_outside_a_traversal_loop_falls_back_to_miss_and_says_why() {
    let words = single_bvh_program(true);
    let walk = {
        let _g = HwRt::on(false);
        let _m = Miss::set(false);
        lowered(&words)
    };
    assert_eq!(
        walk.ray_queries,
        super::RayQueries::default(),
        "nothing is counted when HW RT is off"
    );
    assert!(
        walk.root_srvs.contains(&SLOT_MEMORY),
        "software walk reads title memory when bvh_miss is explicitly off"
    );

    let on = {
        let _g = HwRt::on(true);
        lowered(&words)
    };
    assert_eq!(on.ray_queries.found, [1, 0], "the one bvh64 site is found");
    assert_eq!(on.ray_queries.lifted, [0, 0], "and not lifted");
    assert!(on.ray_queries.tlas_srvs.is_empty());
    let why = on.ray_queries.why.as_deref().expect("a skip reason");
    assert!(why.contains("not inside a natural loop"), "{why}");
    assert!(
        !on.root_srvs.contains(&SLOT_MEMORY) && !on.root_uavs.contains(&SLOT_FAULTS),
        "fallback miss form binds neither SLOT_MEMORY nor SLOT_FAULTS"
    );

    let missed = {
        let _g = HwRt::on(false);
        let _m = Miss::set(true);
        lowered(&words)
    };
    assert_ne!(
        missed.dxil, walk.dxil,
        "the miss form differs from the full software walk"
    );
    assert_eq!(
        on.dxil, missed.dxil,
        "unlifted HW RT falls back to the miss form"
    );
}

#[test]
fn with_hw_rt_lift_0_the_program_is_the_fallback_miss_form() {
    for wide in [true, false] {
        let words = single_bvh_program(wide);
        let missed = {
            let _g = HwRt::on(false);
            let _m = Miss::set(true);
            lowered(&words).dxil
        };
        let unlifted = {
            let _g = HwRt::on(true);
            let old = TEST_HW_RT_LIFT.replace(Some(false));
            let out = lowered(&words);
            TEST_HW_RT_LIFT.set(old);
            out
        };
        assert_eq!(
            unlifted.ray_queries.lifted,
            [0, 0],
            "wide={wide}: nothing lifted"
        );
        assert!(
            unlifted.ray_queries.tlas_srvs.is_empty(),
            "wide={wide}: no TLAS bound"
        );
        assert_eq!(
            unlifted.dxil, missed,
            "wide={wide}: matches the fallback miss form"
        );
    }
}

#[test]
fn with_hw_rt_enabled_fallback_misses_even_when_bvh_miss_is_disabled() {
    for wide in [true, false] {
        let words = single_bvh_program(wide);
        let walk = {
            let _g = HwRt::on(false);
            let _m = Miss::set(false);
            lowered(&words).dxil
        };
        let missed = {
            let _g = HwRt::on(false);
            let _m = Miss::set(true);
            lowered(&words).dxil
        };
        let _m = Miss::set(false);
        let _g = HwRt::on(true);
        assert!(
            super::bvh_miss(),
            "wide={wide}: HW RT always forces bvh_miss"
        );
        let fallback = lowered(&words);
        assert_eq!(
            fallback.ray_queries.lifted,
            [0, 0],
            "wide={wide}: not lifted"
        );
        assert_ne!(
            fallback.dxil, walk,
            "wide={wide}: does not emit software walk"
        );
        assert_eq!(fallback.dxil, missed, "wide={wide}: emits miss form");
    }
}

#[test]
fn a_node_test_of_the_32_bit_form_alone_is_not_lifted_either() {
    let words = single_bvh_program(false);
    let _g = HwRt::on(true);
    let out = lowered(&words);
    assert_eq!(out.ray_queries.found, [0, 1]);
    assert_eq!(out.ray_queries.lifted, [0, 0]);
    assert!(out.ray_queries.why.is_some());
}

fn ray_query_program() -> HostShader {
    let mut s = Shader::new(false);
    s.threads = Some([32, 1, 1]);
    let entry = s.entry;
    let tlas = s.rtas_handle(SLOT_RTAS);
    let uav = s.root_uav_handle(0);
    let rq = s.allocate_ray_query(entry, 0);
    let zero = s.m.i32(0);
    let mask = s.m.i32(0xFF);
    let f = |s: &mut Shader, x: f32| s.m.f32(x.to_bits());
    let (ox, oy, oz) = (f(&mut s, 0.25), f(&mut s, 0.25), f(&mut s, -2.0));
    let (dx, dy, dz) = (f(&mut s, 0.0), f(&mut s, 0.0), f(&mut s, 1.0));
    let (tmin, tmax) = (f(&mut s, 0.001), f(&mut s, 100.0));
    s.ray_query_trace_inline(
        entry,
        rq,
        tlas,
        zero,
        mask,
        [ox, oy, oz],
        tmin,
        [dx, dy, dz],
        tmax,
    );
    let (head, body, commit, latch, done) = (
        s.m.new_block(),
        s.m.new_block(),
        s.m.new_block(),
        s.m.new_block(),
        s.m.new_block(),
    );
    s.m.terminate(entry, Term::Br(head));
    let more = s.ray_query_proceed(head, rq);
    s.m.terminate(head, Term::CondBr(more, body, done));
    let kind = s.ray_query_state_i32(body, rq, RqOp::CANDIDATE_TYPE);
    let triangle = s.m.cmp(body, Pred::EQ, kind, zero);
    s.m.terminate(body, Term::CondBr(triangle, commit, latch));
    s.ray_query_commit_non_opaque(commit, rq);
    s.m.terminate(commit, Term::Br(latch));
    s.m.terminate(latch, Term::Br(head));
    let i32t = s.t.i32;
    let void = s.t.void;
    let status = s.ray_query_state_i32(done, rq, RqOp::COMMITTED_STATUS);
    let t = s.ray_query_state_f32(done, rq, RqOp::COMMITTED_RAY_T);
    let t = s.m.cast(done, Cast::Bitcast, t, i32t);
    let u = s.ray_query_state_vec_f32(done, rq, RqOp::COMMITTED_TRIANGLE_BARYCENTRICS, 0);
    let u = s.m.cast(done, Cast::Bitcast, u, i32t);
    let front = s.ray_query_state_i1(done, rq, RqOp::COMMITTED_TRIANGLE_FRONT_FACE);
    let front = s.m.cast(done, Cast::ZExt, front, i32t);
    let instance = s.ray_query_state_i32(done, rq, RqOp::COMMITTED_INSTANCE_ID);
    let row = s.ray_query_state_matrix_f32(done, rq, RqOp::COMMITTED_OBJ_TO_WORLD_3X4, 0, 3);
    let row = s.m.cast(done, Cast::Bitcast, row, i32t);
    let undef = s.m.undef(i32t);
    let (mask4, align) = (s.m.i8(15), s.m.i32(4));
    let (at0, at16) = (s.m.i32(0), s.m.i32(16));
    s.op(
        done,
        "rawBufferStore.i32",
        Attr::NoUnwind,
        void,
        140,
        &[uav, at0, undef, status, t, u, front, mask4, align],
    );
    s.op(
        done,
        "rawBufferStore.i32",
        Attr::NoUnwind,
        void,
        140,
        &[uav, at16, undef, instance, row, zero, zero, mask4, align],
    );
    s.m.terminate(done, Term::Ret);
    HostShader {
        stage: HwStage::Cs,
        dxil: s.finish(),
        user_data: Vec::new(),
        samplers: Vec::new(),
        static_samplers: Vec::new(),
        root_cbvs: Vec::new(),
        root_srvs: vec![SLOT_RTAS],
        root_uavs: vec![0],
        root_indexed_views: Vec::new(),
        half_views: Vec::new(),
        half_accesses: 0,
        lds_meetings: [0; 2],
        constant_reads: Vec::new(),
        slot_views: Vec::new(),
    }
}

#[test]
fn a_ray_query_program_declares_inline_ray_tracing() {
    let cs = ray_query_program();
    let c = crate::ShaderIr::Dxbc::Container::parse(&cs.dxil).expect("a container");
    let sfi0 = c.part(crate::ShaderIr::Dxbc::FourCC(*b"SFI0")).expect("SFI0");
    let features = u64::from_le_bytes(sfi0.data[..8].try_into().expect("8 bytes"));
    assert_ne!(features & 0x10_0000, 0, "SFI0 declares Raytracing_Tier_1_1");
}

#[test]
fn a_ray_query_program_validates_and_makes_a_pipeline_on_host() {
    let mut cs = ray_query_program();
    match Validator::Validator::load(Validator::Validator::default_path().as_deref()) {
        Ok(mut v) => v
            .validate(&mut cs.dxil)
            .expect("dxil.dll accepts the RayQuery program"),
        Err(e) => eprintln!("no dxil.dll ({e}): not validated"),
    }
    #[cfg(feature = "host")]
    {
        use windows::Win32::Graphics::Direct3D12::{
            D3D12_FEATURE_D3D12_OPTIONS5, D3D12_FEATURE_DATA_D3D12_OPTIONS5,
            D3D12_RAYTRACING_TIER_1_1,
        };
        let host = match super::Host::Host::new() {
            Ok(h) => h,
            Err(e) => {
                eprintln!("no D3D12 host device ({e}): pipeline not made");
                return;
            }
        };
        let mut o5 = D3D12_FEATURE_DATA_D3D12_OPTIONS5::default();
        // SAFETY: the query writes the structure of the given size.
        let tier = unsafe {
            host.device.CheckFeatureSupport(
                D3D12_FEATURE_D3D12_OPTIONS5,
                (&raw mut o5).cast(),
                size_of_val(&o5) as u32,
            )
        }
        .is_ok()
            && o5.RaytracingTier.0 >= D3D12_RAYTRACING_TIER_1_1.0;
        if !tier {
            eprintln!("D3D12 host without DXR 1.1 here: pipeline not made");
            return;
        }
        host.compute_pipeline(&cs)
            .expect("a compute pipeline with the structure as root SRV");
    }
}

#[test]
fn hwrt_min_t_defaults_on_unless_zero() {
    use std::ffi::OsStr;
    assert!(super::hwrt_min_t_for(None, None), "unset defaults to on");
    assert!(!super::hwrt_min_t_for(Some(OsStr::new("0")), None));
    assert!(!super::hwrt_min_t_for(Some(OsStr::new(" 0 ")), None));
    assert!(!super::hwrt_min_t_for(None, Some(OsStr::new("0"))));
    assert!(super::hwrt_min_t_for(Some(OsStr::new("1")), None));
    assert!(super::hwrt_min_t_for(None, Some(OsStr::new("1"))));
    assert!(
        super::hwrt_min_t_for(Some(OsStr::new("1")), Some(OsStr::new("0"))),
        "hwrt min t takes precedence over hwrt min t"
    );
    assert!(
        !super::hwrt_min_t_for(Some(OsStr::new("0")), Some(OsStr::new("1"))),
        "hwrt min t=0 overrides hwrt min t=1"
    );
}

struct Shade(Option<bool>);

impl Shade {
    fn set(on: bool) -> Self {
        Self(Lower::Intersect::TEST_SHADE.replace(Some(on)))
    }
}

impl Drop for Shade {
    fn drop(&mut self) {
        Lower::Intersect::TEST_SHADE.set(self.0);
    }
}

#[test]
fn bvh_miss_shade_defaults_off_opt_in_when_hw_rt_off_and_always_off_when_hw_rt_on() {
    use std::ffi::OsStr;

    assert!(!Lower::Intersect::bvh_miss_shade_for(false, None, None));
    assert!(!Lower::Intersect::bvh_miss_shade_for(
        false,
        Some(OsStr::new("0")),
        None
    ));
    assert!(!Lower::Intersect::bvh_miss_shade_for(
        false,
        Some(OsStr::new(" 0 ")),
        None
    ));
    assert!(!Lower::Intersect::bvh_miss_shade_for(
        false,
        None,
        Some(OsStr::new("0"))
    ));
    assert!(!Lower::Intersect::bvh_miss_shade_for(
        false,
        Some(OsStr::new("true")),
        None
    ));

    assert!(Lower::Intersect::bvh_miss_shade_for(
        false,
        Some(OsStr::new("1")),
        None
    ));
    assert!(Lower::Intersect::bvh_miss_shade_for(
        false,
        Some(OsStr::new(" 1 ")),
        None
    ));
    assert!(Lower::Intersect::bvh_miss_shade_for(
        false,
        None,
        Some(OsStr::new("1"))
    ));
    assert!(Lower::Intersect::bvh_miss_shade_for(
        false,
        Some(OsStr::new("1")),
        Some(OsStr::new("0"))
    ));
    assert!(!Lower::Intersect::bvh_miss_shade_for(
        false,
        Some(OsStr::new("0")),
        Some(OsStr::new("1"))
    ));

    assert!(!Lower::Intersect::bvh_miss_shade_for(true, None, None));
    assert!(!Lower::Intersect::bvh_miss_shade_for(
        true,
        Some(OsStr::new("1")),
        Some(OsStr::new("1"))
    ));
}

#[test]
fn bvh_miss_shade_occludes_shadow_containers_only_when_opt_in_and_hw_rt_off() {
    assert!(Lower::Intersect::occlusion_program(
        b"prefix_CS_RaytraceShadows_Mixed_suffix"
    ));
    assert!(!Lower::Intersect::occlusion_program(
        b"prefix_CS_RayPrePass_Opaque_SSR"
    ));

    let shadow_bytes = b"CS_RaytraceShadows_Mixed";
    for wide in [true, false] {
        let words = single_bvh_program(wide);
        let plain_miss = {
            let _g = HwRt::on(false);
            let _m = Miss::set(true);
            lowered(&words)
        };
        let default_off = {
            let _g = HwRt::on(false);
            let _m = Miss::set(true);
            let _s = Shade::set(false);
            let _occ = Lower::Intersect::with_program(shadow_bytes);
            lowered(&words)
        };
        let mut shaded = {
            let _g = HwRt::on(false);
            let _m = Miss::set(true);
            let _s = Shade::set(true);
            let _occ = Lower::Intersect::with_program(shadow_bytes);
            lowered(&words)
        };
        let non_shadow = {
            let _g = HwRt::on(false);
            let _m = Miss::set(true);
            let _s = Shade::set(true);
            let _occ = Lower::Intersect::with_program(b"CS_RayPrePass_Opaque");
            lowered(&words)
        };
        let hw_rt_shadow = {
            let _g = HwRt::on(true);
            let _s = Shade::set(true);
            let _occ = Lower::Intersect::with_program(shadow_bytes);
            lowered(&words)
        };
        assert_eq!(
            default_off.dxil, plain_miss.dxil,
            "wide={wide}: default OFF emits plain miss"
        );
        assert_ne!(
            shaded.dxil, plain_miss.dxil,
            "wide={wide}: opt-in shadow program uses occluded fallback"
        );
        assert!(
            !shaded.root_srvs.contains(&SLOT_MEMORY),
            "wide={wide}: reads no title memory"
        );
        assert!(
            !shaded.root_uavs.contains(&SLOT_FAULTS),
            "wide={wide}: records no faults"
        );
        assert_eq!(
            non_shadow.dxil, plain_miss.dxil,
            "wide={wide}: non-shadow container still misses"
        );
        assert_eq!(
            hw_rt_shadow.dxil, plain_miss.dxil,
            "wide={wide}: HW RT forces bvh_miss_shade off"
        );
        if let Ok(mut v) =
            Validator::Validator::load(Validator::Validator::default_path().as_deref())
        {
            v.validate(&mut shaded.dxil)
                .unwrap_or_else(|e| panic!("wide={wide}: shaded DXIL invalid: {e}"));
        }
    }
}
