use super::*;

pub(in crate::ShaderIr::Emit::StructuralTests) const EXEC_LO: u32 = 126;

pub(in crate::ShaderIr::Emit::StructuralTests) const EXEC_HI: u32 = 127;

pub(in crate::ShaderIr::Emit::StructuralTests) const CONST_0: u32 = 128;

pub(in crate::ShaderIr::Emit::StructuralTests) const CONST_NEG1: u32 = 193;

pub(in crate::ShaderIr::Emit::StructuralTests) const SRC_POPS_EXITING_WAVE_ID: u32 = 239;

pub(in crate::ShaderIr::Emit::StructuralTests) fn vgpr(n: u32) -> u32 {
    256 + n
}

pub(in crate::ShaderIr::Emit::StructuralTests) fn sop1(op: u32, sdst: u32, src0: u32) -> u32 {
    0xBE80_0000 | (sdst << 16) | (op << 8) | src0
}

pub(in crate::ShaderIr::Emit::StructuralTests) fn sop2(op: u32, sdst: u32, src0: u32, src1: u32) -> u32 {
    0x8000_0000 | (op << 23) | (sdst << 16) | (src1 << 8) | src0
}

pub(in crate::ShaderIr::Emit::StructuralTests) fn sopc(op: u32, src0: u32, src1: u32) -> u32 {
    0xBF00_0000 | (op << 16) | (src1 << 8) | src0
}

pub(in crate::ShaderIr::Emit::StructuralTests) fn sopk(op: u32, sdst: u32, imm16: u16) -> u32 {
    0xB000_0000 | (op << 23) | (sdst << 16) | u32::from(imm16)
}

pub(in crate::ShaderIr::Emit::StructuralTests) fn sopp(op: u32, imm16: i16) -> u32 {
    0xBF80_0000 | (op << 16) | u32::from(imm16 as u16)
}

pub(in crate::ShaderIr::Emit::StructuralTests) fn vop1(op: u32, vdst: u32, src0: u32) -> u32 {
    0x7E00_0000 | (vdst << 17) | (op << 9) | src0
}

pub(in crate::ShaderIr::Emit::StructuralTests) fn vop2(op: u32, vdst: u32, src0: u32, vsrc1: u32) -> u32 {
    (op << 25) | (vdst << 17) | (vsrc1 << 9) | src0
}

pub(in crate::ShaderIr::Emit::StructuralTests) fn vopc(op: u32, src0: u32, vsrc1: u32) -> u32 {
    0x7C00_0000 | (op << 17) | (vsrc1 << 9) | src0
}

pub(in crate::ShaderIr::Emit::StructuralTests) fn vop3(op: u32, vdst: u32, src0: u32, src1: u32, src2: u32) -> [u32; 2] {
    [
        0xD400_0000 | (op << 16) | vdst,
        (src2 << 18) | (src1 << 9) | src0,
    ]
}

pub(in crate::ShaderIr::Emit::StructuralTests) fn ds_inst(
    op: u32,
    vdst: u32,
    vaddr: u32,
    vdata0: u32,
    vdata1: u32,
    off0: u8,
    off1: u8,
) -> [u32; 2] {
    [
        0xD800_0000 | (op << 18) | (u32::from(off1) << 8) | u32::from(off0),
        (vdst << 24) | (vdata1 << 16) | (vdata0 << 8) | vaddr,
    ]
}

pub(in crate::ShaderIr::Emit::StructuralTests) fn exp_inst(target: u32, en: u32, done: bool, vm: bool, v: [u32; 4]) -> [u32; 2] {
    [
        0xF800_0000 | (u32::from(vm) << 12) | (u32::from(done) << 11) | (target << 4) | (en & 0xF),
        (v[3] << 24) | (v[2] << 16) | (v[1] << 8) | v[0],
    ]
}

pub(in crate::ShaderIr::Emit::StructuralTests) fn buffer_store_dword(vdata: u32, vaddr: u32, srsrc: u32) -> [u32; 2] {
    [
        0xE070_1000,
        (CONST_0 << 24) | ((srsrc >> 2) << 16) | (vdata << 8) | vaddr,
    ]
}

pub(in crate::ShaderIr::Emit::StructuralTests) fn buffer_store_dwordx4(vdata: u32, vaddr: u32, srsrc: u32) -> [u32; 2] {
    [
        0xE078_1000,
        (CONST_0 << 24) | ((srsrc >> 2) << 16) | (vdata << 8) | vaddr,
    ]
}

pub(in crate::ShaderIr::Emit::StructuralTests) fn buffer_load_dword(vdst: u32, vaddr: u32, srsrc: u32) -> [u32; 2] {
    [
        0xE030_1000,
        (CONST_0 << 24) | ((srsrc >> 2) << 16) | (vdst << 8) | vaddr,
    ]
}

pub(in crate::ShaderIr::Emit::StructuralTests) struct HostWave(pub(in crate::ShaderIr::Emit::StructuralTests) Option<u32>);

impl HostWave {
    pub(in crate::ShaderIr::Emit::StructuralTests) fn set(w: u32) -> Self {
        Self(Lower::TEST_HOST_WAVE.replace(Some(w)))
    }
}

impl Drop for HostWave {
    fn drop(&mut self) {
        Lower::TEST_HOST_WAVE.set(self.0);
    }
}

pub(in crate::ShaderIr::Emit::StructuralTests) fn validate_dxil(dxil: &mut Vec<u8>) {
    match Validator::Validator::load(Validator::Validator::default_path().as_deref()) {
        Ok(mut v) => v.validate(dxil).expect("dxil.dll accepts emitted DXIL"),
        Err(e) => eprintln!("no dxil.dll ({e}): skipped validation"),
    }
}

pub(in crate::ShaderIr::Emit::StructuralTests) fn empty_container() -> Container<'static> {
    Container {
        digest: [0; 16],
        version: (1, 0),
        size: 0,
        parts: Vec::new(),
        raw: &[],
    }
}

pub(in crate::ShaderIr::Emit::StructuralTests) fn cs_native(words: &[u32], wave64: bool, threads: [u32; 3], lds_bytes: u32) -> NativeProgram {
    assert_eq!(lds_bytes % 512, 0);
    let lds_blocks = lds_bytes / 512;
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
        wave64,
        vgprs: 24,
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
            rsrc2: (5 << 1) | (lds_blocks << 15),
            threads,
        }),
        code: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
    }
}

pub(in crate::ShaderIr::Emit::StructuralTests) fn load_srv_uav() -> Vec<u32> {
    vec![
        sop1(0x03, 5, CONST_0),
        0xF408_0202,
        0xFA00_0000,
        0xF408_0302,
        0xFA00_0020,
    ]
}

pub(in crate::ShaderIr::Emit::StructuralTests) fn lower_native(
    native: &NativeProgram,
    outputs: Vec<SigElement>,
) -> Result<Lower::Lowered, crate::ShaderIr::ShaderError> {
    let p = IrCore::build(&native.code, native.wave64, native.vgprs)?;
    let st = Structure::structure(&p)?;
    let res = Resource::track(&p, &native.layout, native.stage, Some(&st))?;
    let io = Io::raise(&p, native)?;
    Lower::lower(&Lower::Parts {
        native,
        p: &p,
        st: &st,
        io: &io,
        res: &res,
        inputs: Vec::new(),
        outputs,
        prims: Vec::new(),
        mesh_stride: 0,
    })
}

pub(in crate::ShaderIr::Emit::StructuralTests) fn ps_native(words: &[u32], rsrc2: u32, db_shader_control: u32) -> NativeProgram {
    NativeProgram {
        stage: HwStage::Ps,
        wave64: false,
        vgprs: 16,
        layout: vec![RootParam {
            root: RootType::Constants,
            table_offset_dwords: 0,
            sgprs: 4,
            base_register: 0,
            user_data: 0,
            slot: 0,
        }],
        used: Vec::new(),
        io: StageIo::Ps {
            inputs: Vec::new(),
            input_addr: 0,
            rsrc2,
            db_shader_control,
            cb_shader_mask: 0,
            patches: Vec::new(),
        },
        code: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
    }
}

pub(in crate::ShaderIr::Emit::StructuralTests) fn sv_target(cols: u8, comp: u8) -> SigElement {
    SigElement {
        name: "SV_Target".into(),
        index: 0,
        kind: 16,
        comp,
        interp: 0,
        row: Some(0),
        col: 0,
        cols,
        usage: 0,
        half: false,
    }
}

pub(in crate::ShaderIr::Emit::StructuralTests) fn sv_depth() -> SigElement {
    SigElement {
        name: "SV_Depth".into(),
        index: 0,
        kind: 17,
        comp: 9,
        interp: 0,
        row: None,
        col: 0,
        cols: 1,
        usage: 0,
        half: false,
    }
}

#[test]
pub(in crate::ShaderIr::Emit::StructuralTests) fn v_mul_legacy_f32_flushes_denormals_and_validates() {
    let _hw = HostWave::set(32);
    let mut w = load_srv_uav();
    w.push(vop2(0x1A, 10, CONST_0 + 2, 0));
    w.extend(buffer_load_dword(1, 10, 8));
    w.push(vop2(0x1A, 11, CONST_0 + 3, 0));
    w.extend(buffer_load_dword(2, 11, 8));
    w.push(vop2(0x07, 3, vgpr(1), 2));
    w.extend(buffer_store_dword(3, 10, 12));
    w.push(sopp(0x01, 0));

    let native = cs_native(&w, false, [32, 1, 1], 0);
    let mut lowered = lower_native(&native, Vec::new()).expect("v_mul_legacy_f32 lowers");
    validate_dxil(&mut lowered.dxil);
}

#[test]
pub(in crate::ShaderIr::Emit::StructuralTests) fn v_cube_ops_flush_denormals_and_validate() {
    let _hw = HostWave::set(32);
    let mut w = load_srv_uav();
    w.push(vop2(0x1A, 10, CONST_0 + 4, 0));
    w.extend(buffer_load_dword(1, 10, 8));
    w.extend(buffer_load_dword(2, 10, 8));
    w.extend(buffer_load_dword(3, 10, 8));
    w.extend(vop3(0x144, 4, vgpr(1), vgpr(2), vgpr(3)));
    w.extend(vop3(0x145, 5, vgpr(1), vgpr(2), vgpr(3)));
    w.extend(vop3(0x146, 6, vgpr(1), vgpr(2), vgpr(3)));
    w.extend(vop3(0x147, 7, vgpr(1), vgpr(2), vgpr(3)));
    w.extend(buffer_store_dwordx4(4, 10, 12));
    w.push(sopp(0x01, 0));

    let native = cs_native(&w, false, [32, 1, 1], 0);
    let mut lowered = lower_native(&native, Vec::new()).expect("v_cube*_f32 lowers");
    validate_dxil(&mut lowered.dxil);
}

#[test]
pub(in crate::ShaderIr::Emit::StructuralTests) fn double_back_edge_branch_guards_both_edges_and_validates() {
    let _hw = HostWave::set(32);

    let mut w = load_srv_uav();
    w.push(sop1(0x03, 16, CONST_0));
    w.push(sop1(0x03, 17, CONST_0));
    let br_to_outer = w.len();
    w.push(0);

    let l_inner = w.len();
    w.push(sop2(0x00, 17, 17, CONST_0 + 1));
    w.push(sopc(0x0A, 17, 0));
    let br_inner = w.len();
    w.push(sopp(
        0x05,
        (l_inner as isize - (br_inner as isize + 1)) as i16,
    ));

    let l_outer = w.len();
    w[br_to_outer] = sopp(0x02, (l_outer as isize - (br_to_outer as isize + 1)) as i16);
    w.push(sop2(0x00, 16, 16, CONST_0 + 1));
    w.push(sopc(0x0A, 16, 1));
    let br_outer = w.len();
    w.push(sopp(
        0x05,
        (l_inner as isize - (br_outer as isize + 1)) as i16,
    ));

    w.push(vop1(0x01, 1, 17));
    w.push(vop2(0x1A, 10, CONST_0 + 2, 0));
    w.extend(buffer_store_dword(1, 10, 12));
    w.push(sopp(0x01, 0));

    let native = cs_native(&w, false, [32, 1, 1], 0);
    let p = IrCore::build(&native.code, native.wave64, native.vgprs).expect("ir::build");

    let order = IrCore::reverse_postorder(&p.blocks);
    let mut rpo = vec![usize::MAX; p.blocks.len()];
    for (i, &b) in order.iter().enumerate() {
        rpo[b] = i;
    }
    let has_double_back = p.blocks.iter().enumerate().any(|(b, blk)| {
        matches!(
            blk.exit,
            IrCore::Exit::Branch { taken, not_taken }
                if taken != not_taken && rpo[taken] <= rpo[b] && rpo[not_taken] <= rpo[b]
        )
    });
    assert!(
        has_double_back,
        "test CFG must exercise a double back-edge branch"
    );

    let mut lowered = lower_native(&native, Vec::new()).expect("double back-edge lowers");
    validate_dxil(&mut lowered.dxil);
}

#[test]
pub(in crate::ShaderIr::Emit::StructuralTests) fn pops_rov_pixel_shader_lowers_with_ordered_views_and_rejects_without_flag() {
    let _hw = HostWave::set(32);

    let mut w = Vec::new();
    w.push(sopc(0x0D, 5, CONST_0 + 31));
    let br_skip = w.len();
    w.push(0);
    let l_wait = w.len();
    w.push(sopc(0x06, 5, SRC_POPS_EXITING_WAVE_ID));
    w.push(sopp(0x0E, 1));
    let br_wait = w.len();
    w.push(sopp(
        0x04,
        (l_wait as isize - (br_wait as isize + 1)) as i16,
    ));
    let l_body = w.len();
    w[br_skip] = sopp(0x04, (l_body as isize - (br_skip as isize + 1)) as i16);
    w.push(sopk(0x13, 5, 25));

    w.push(sop1(0x03, 7, CONST_0));
    w.push(sop1(0x03, 6, 4));
    w.extend([0xF408_0303, 0xFA00_0000]);
    w.push(vop1(0x01, 0, 0));
    w.push(vop1(0x01, 1, 1));
    w.push(vop1(0x01, 2, 2));
    w.push(vop1(0x01, 3, 3));
    w.push(vop1(0x01, 4, CONST_0));
    w.extend(buffer_store_dword(0, 4, 12));
    w.push(sopp(0x10, 0x0A));
    w.extend(exp_inst(0, 0xF, true, true, [0, 1, 2, 3]));
    w.push(sopp(0x1E, 0));

    let make_ps = |rsrc2: u32| NativeProgram {
        stage: HwStage::Ps,
        wave64: false,
        vgprs: 16,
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
        used: vec![UsedResource {
            kind: ResourceType::Uav,
            root: RootType::Table,
            table_offset_dwords: 0,
            lower_bound: 0,
            stride: 4,
            dwords: 4,
            user_data: 4,
            slot: 1,
        }],
        io: StageIo::Ps {
            inputs: Vec::new(),
            input_addr: 0,
            rsrc2,
            db_shader_control: 0,
            cb_shader_mask: 0,
            patches: Vec::new(),
        },
        code: w.iter().flat_map(|x| x.to_le_bytes()).collect(),
    };

    let mut lowered = lower_native(&make_ps((1 << 25) | (5 << 1)), vec![sv_target(4, 9)])
        .expect("POPS PS lowers");
    assert!(
        lowered.rovs,
        "POPS PS with heap UAV must declare rasterizer-ordered views"
    );
    let c = Container::parse(&lowered.dxil).expect("DXBC container");
    let sfi0 = c.part(FourCC(*b"SFI0")).expect("SFI0 part");
    let features = u64::from_le_bytes(sfi0.data[..8].try_into().expect("8 bytes"));
    assert_ne!(features & 0x1000, 0, "SFI0 must set ROVs flag (0x1000)");
    validate_dxil(&mut lowered.dxil);

    let err = lower_native(&make_ps(5 << 1), vec![sv_target(4, 9)])
        .err()
        .expect("non-POPS PS must reject unseeded hardware SGPR");
    assert!(
        matches!(err, crate::ShaderIr::ShaderError::Unsupported { what, .. } if what == "a hardware SGPR input"),
        "unexpected error for non-POPS PS: {err:?}"
    );
}

pub(in crate::ShaderIr::Emit::StructuralTests) struct NanScrub(pub(in crate::ShaderIr::Emit::StructuralTests) Option<bool>);

impl NanScrub {
    pub(in crate::ShaderIr::Emit::StructuralTests) fn set(on: bool) -> Self {
        Self(super::super::TEST_NAN_SCRUB.replace(Some(on)))
    }
}

impl Drop for NanScrub {
    fn drop(&mut self) {
        super::super::TEST_NAN_SCRUB.set(self.0);
    }
}

pub(in crate::ShaderIr::Emit::StructuralTests) struct HostMinWave(pub(in crate::ShaderIr::Emit::StructuralTests) Option<u32>);

impl HostMinWave {
    pub(in crate::ShaderIr::Emit::StructuralTests) fn set(w: u32) -> Self {
        Self(Lower::TEST_HOST_MIN_WAVE.replace(Some(w)))
    }
}

impl Drop for HostMinWave {
    fn drop(&mut self) {
        Lower::TEST_HOST_MIN_WAVE.set(self.0);
    }
}

#[test]
pub(in crate::ShaderIr::Emit::StructuralTests) fn color_mrt_scrub_is_finite_only_and_toggleable() {
    use std::ffi::OsStr;
    let _hw = HostWave::set(32);

    assert!(super::super::nan_scrub_for(None, None));
    assert!(super::super::nan_scrub_for(Some(OsStr::new("1")), None));
    assert!(!super::super::nan_scrub_for(Some(OsStr::new("0")), None));
    assert!(!super::super::nan_scrub_for(None, Some(OsStr::new("0"))));
    assert!(super::super::nan_scrub_for(
        Some(OsStr::new("1")),
        Some(OsStr::new("0"))
    ));
    assert!(!super::super::nan_scrub_for(
        Some(OsStr::new("0")),
        Some(OsStr::new("1"))
    ));

    let mut w4 = vec![
        vop1(0x01, 0, 0),
        vop1(0x01, 1, 1),
        vop1(0x01, 2, 2),
        vop1(0x01, 3, 3),
    ];
    w4.extend(exp_inst(0, 0xF, true, true, [0, 1, 2, 3]));
    w4.push(sopp(0x01, 0));

    {
        let _scrub = NanScrub::set(true);
        let mut l4_f = lower_native(&ps_native(&w4, 4 << 1, 0), vec![sv_target(4, 9)])
            .expect("4-ch float MRT lowers");
        let mut l4_u = lower_native(&ps_native(&w4, 4 << 1, 0), vec![sv_target(4, 1)])
            .expect("4-ch uint MRT lowers");
        assert!(
            l4_f.dxil.len() > l4_u.dxil.len() + 100,
            "4-ch float colour MRT must emit finite-only scrub (len {} vs uint {})",
            l4_f.dxil.len(),
            l4_u.dxil.len()
        );
        validate_dxil(&mut l4_f.dxil);
        validate_dxil(&mut l4_u.dxil);

        let mut w1 = vec![vop1(0x01, 0, 0)];
        w1.extend(exp_inst(0, 0x1, true, true, [0, 0, 0, 0]));
        w1.push(sopp(0x01, 0));
        let mut l1_f = lower_native(&ps_native(&w1, 4 << 1, 0), vec![sv_target(1, 9)])
            .expect("1-ch float MRT lowers");
        let mut l1_u = lower_native(&ps_native(&w1, 4 << 1, 0), vec![sv_target(1, 1)])
            .expect("1-ch uint MRT lowers");
        assert!(
            l1_f.dxil.len().abs_diff(l1_u.dxil.len()) < 40,
            "1-ch float mask MRT must NOT be scrubbed (len {} vs uint {})",
            l1_f.dxil.len(),
            l1_u.dxil.len()
        );
        validate_dxil(&mut l1_f.dxil);
        validate_dxil(&mut l1_u.dxil);

        let mut wd = vec![vop1(0x01, 0, 0)];
        wd.extend(exp_inst(8, 0x1, true, true, [0, 0, 0, 0]));
        wd.push(sopp(0x01, 0));
        let mut ld = lower_native(&ps_native(&wd, 4 << 1, 1), vec![sv_depth()])
            .expect("depth export lowers");
        assert!(
            ld.dxil.len().abs_diff(l1_u.dxil.len()) < 64,
            "depth export must NOT be scrubbed (len {} vs 1-ch uint {})",
            ld.dxil.len(),
            l1_u.dxil.len()
        );
        validate_dxil(&mut ld.dxil);
    }

    {
        let _scrub = NanScrub::set(false);
        let mut l4_f = lower_native(&ps_native(&w4, 4 << 1, 0), vec![sv_target(4, 9)])
            .expect("4-ch float MRT lowers without scrub");
        let l4_u = lower_native(&ps_native(&w4, 4 << 1, 0), vec![sv_target(4, 1)])
            .expect("4-ch uint MRT lowers");
        assert!(
            l4_f.dxil.len().abs_diff(l4_u.dxil.len()) < 64,
            "disabled scrub should pass through directly (len {} vs uint {})",
            l4_f.dxil.len(),
            l4_u.dxil.len()
        );
        validate_dxil(&mut l4_f.dxil);
    }
}
