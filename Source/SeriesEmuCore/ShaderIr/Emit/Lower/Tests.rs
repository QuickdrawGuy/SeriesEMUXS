
use super::*;

const EXEC_LO: u32 = 126;
const CONST_0: u32 = 128;

fn vgpr(n: u32) -> u32 {
    256 + n
}
fn sop1(op: u32, sdst: u32, src0: u32) -> u32 {
    0xBE80_0000 | (sdst << 16) | (op << 8) | src0
}
fn sopc(op: u32, src0: u32, src1: u32) -> u32 {
    0xBF00_0000 | (op << 16) | (src1 << 8) | src0
}
fn sopp(op: u32, imm16: i16) -> u32 {
    0xBF80_0000 | (op << 16) | u32::from(imm16 as u16)
}
fn vop1(op: u32, vdst: u32, src0: u32) -> u32 {
    0x7E00_0000 | (vdst << 17) | (op << 9) | src0
}
fn vop2(op: u32, vdst: u32, src0: u32, vsrc1: u32) -> u32 {
    (op << 25) | (vdst << 17) | (vsrc1 << 9) | src0
}
fn vopc(op: u32, src0: u32, vsrc1: u32) -> u32 {
    0x7C00_0000 | (op << 17) | (vsrc1 << 9) | src0
}
fn ds_inst(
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

fn build_structured(words: &[u32]) -> (Program, Structured) {
    let code: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    let p = crate::ShaderIr::IrCore::build(&code, true, 16).expect("ir::build");
    let st = crate::ShaderIr::Structure::structure(&p).expect("structure");
    (p, st)
}

#[test]
fn lds_barrier_phases_safe_requires_barrier_and_accepts_separated_phases() {
    let mut w_no_bar = vec![vop1(0x01, 2, CONST_0), vop1(0x01, 3, CONST_0 + 1)];
    w_no_bar.extend(ds_inst(0x0D, 0, 2, 3, 0, 0, 0));
    w_no_bar.push(sopp(0x01, 0));
    let (p, st) = build_structured(&w_no_bar);
    assert!(!lds_barrier_phases_safe(&p, &st, [64, 1, 1]));

    let mut w_sep = vec![vop1(0x01, 2, CONST_0), vop1(0x01, 3, CONST_0 + 1)];
    w_sep.extend(ds_inst(0x0D, 0, 2, 3, 0, 0, 0));
    w_sep.push(sopp(0x0A, 0));
    w_sep.extend(ds_inst(0x36, 4, 2, 0, 0, 0, 0));
    w_sep.push(sopp(0x01, 0));
    let (p, st) = build_structured(&w_sep);
    assert!(lds_barrier_phases_safe(&p, &st, [64, 1, 1]));

    let mut w_raw = vec![vop1(0x01, 2, CONST_0), vop1(0x01, 3, CONST_0 + 1)];
    w_raw.extend(ds_inst(0x0D, 0, 2, 3, 0, 0, 0));
    w_raw.extend(ds_inst(0x36, 4, 2, 0, 0, 0, 0));
    w_raw.push(sopp(0x0A, 0));
    w_raw.push(sopp(0x01, 0));
    let (p, st) = build_structured(&w_raw);
    assert!(!lds_barrier_phases_safe(&p, &st, [64, 1, 1]));

    let mut w_wa = vec![vop1(0x01, 2, CONST_0), vop1(0x01, 3, CONST_0 + 1)];
    w_wa.extend(ds_inst(0x0D, 0, 2, 3, 0, 0, 0));
    w_wa.extend(ds_inst(0x00, 0, 2, 3, 0, 4, 0));
    w_wa.push(sopp(0x0A, 0));
    w_wa.push(sopp(0x01, 0));
    let (p, st) = build_structured(&w_wa);
    assert!(!lds_barrier_phases_safe(&p, &st, [64, 1, 1]));
}

#[test]
fn lds_barrier_phases_safe_tid0_guards() {
    let mut w_br = vec![
        vop1(0x01, 2, CONST_0),
        vop1(0x01, 3, CONST_0 + 1),
        sop1(0x04, 16, EXEC_LO),
        vopc(0xD2, CONST_0, 0),
    ];
    let br_skip = w_br.len();
    w_br.push(0);
    w_br.extend(ds_inst(0x0D, 0, 2, 3, 0, 0, 0));
    w_br.extend(ds_inst(0x36, 4, 2, 0, 0, 0, 0));
    let l_after = w_br.len();
    w_br[br_skip] = sopp(0x08, (l_after as isize - (br_skip as isize + 1)) as i16);
    w_br.push(sop1(0x04, EXEC_LO, 16));
    w_br.push(sopp(0x0A, 0));
    w_br.extend(ds_inst(0x36, 5, 2, 0, 0, 0, 0));
    w_br.push(sopp(0x01, 0));
    let (p, st) = build_structured(&w_br);
    assert!(lds_barrier_phases_safe(&p, &st, [64, 1, 1]));

    let mut w_pred = vec![
        vop1(0x01, 2, CONST_0),
        vop1(0x01, 3, CONST_0 + 1),
        sop1(0x04, 16, EXEC_LO),
        vopc(0xD2, CONST_0, 0),
    ];
    w_pred.extend(ds_inst(0x0D, 0, 2, 3, 0, 0, 0));
    w_pred.extend(ds_inst(0x36, 4, 2, 0, 0, 0, 0));
    w_pred.push(sop1(0x04, EXEC_LO, 16));
    w_pred.push(sopp(0x0A, 0));
    w_pred.push(sopp(0x01, 0));
    let (p, st) = build_structured(&w_pred);
    assert!(lds_barrier_phases_safe(&p, &st, [64, 1, 1]));

    let mut w_mix = vec![
        vop1(0x01, 2, CONST_0),
        vop1(0x01, 3, CONST_0 + 1),
        sop1(0x04, 16, EXEC_LO),
        vopc(0xD2, CONST_0, 0),
    ];
    w_mix.extend(ds_inst(0x0D, 0, 2, 3, 0, 0, 0));
    w_mix.push(sop1(0x04, EXEC_LO, 16));
    w_mix.extend(ds_inst(0x36, 4, 2, 0, 0, 0, 0));
    w_mix.push(sopp(0x0A, 0));
    w_mix.push(sopp(0x01, 0));
    let (p, st) = build_structured(&w_mix);
    assert!(!lds_barrier_phases_safe(&p, &st, [64, 1, 1]));

    let mut w_2d_bad = vec![
        vop1(0x01, 2, CONST_0),
        vop1(0x01, 3, vgpr(1)),
        sop1(0x04, 16, EXEC_LO),
        vopc(0xD2, CONST_0, 0),
    ];
    w_2d_bad.extend(ds_inst(0x0D, 0, 2, 3, 0, 0, 0));
    w_2d_bad.extend(ds_inst(0x36, 4, 2, 0, 0, 0, 0));
    w_2d_bad.push(sop1(0x04, EXEC_LO, 16));
    w_2d_bad.push(sopp(0x0A, 0));
    w_2d_bad.push(sopp(0x01, 0));
    let (p, st) = build_structured(&w_2d_bad);
    assert!(!lds_barrier_phases_safe(&p, &st, [8, 8, 1]));

    let mut w_2d_ok = vec![
        vop1(0x01, 2, CONST_0),
        vop1(0x01, 3, CONST_0 + 1),
        vop2(0x1C, 6, vgpr(0), 1),
        sop1(0x04, 16, EXEC_LO),
        vopc(0xD2, CONST_0, 6),
    ];
    w_2d_ok.extend(ds_inst(0x0D, 0, 2, 3, 0, 0, 0));
    w_2d_ok.extend(ds_inst(0x36, 4, 2, 0, 0, 0, 0));
    w_2d_ok.push(sop1(0x04, EXEC_LO, 16));
    w_2d_ok.push(sopp(0x0A, 0));
    w_2d_ok.push(sopp(0x01, 0));
    let (p, st) = build_structured(&w_2d_ok);
    assert!(lds_barrier_phases_safe(&p, &st, [8, 8, 1]));
}

#[test]
fn lds_barrier_phases_safe_disjoint_atomic_and_reads() {
    let make =
        |const_read_off: u8, wide_const_read: bool, dyn_read_off: u8, dyn_atomic: bool| {
            let mut w = vec![vop1(0x01, 2, CONST_0), vop1(0x01, 3, CONST_0 + 1)];

            w.extend(ds_inst(0x0D, 0, 2, 3, 0, 0, 0));
            w.push(sopp(0x0A, 0));

            w.push(vop2(0x1A, 5, CONST_0 + 2, 0));
            if wide_const_read {
                w.extend(ds_inst(0x76, 6, 2, 0, 0, const_read_off, 0));
            } else {
                w.extend(ds_inst(0x36, 6, 2, 0, 0, const_read_off, 0));
            }
            w.extend(ds_inst(0x36, 8, 2, 0, 0, 12, 0));
            w.extend(ds_inst(0x36, 9, 5, 0, 0, dyn_read_off, 0));
            w.push(sop1(0x04, 16, EXEC_LO));
            w.push(vopc(0xD2, CONST_0, 0));
            w.push(vop1(0x01, 10, CONST_0));
            let atomic_addr = if dyn_atomic { 5 } else { 10 };
            w.extend(ds_inst(0x20, 11, atomic_addr, 3, 0, 4, 0));
            w.push(sop1(0x04, EXEC_LO, 16));
            w.push(sopp(0x01, 0));
            build_structured(&w)
        };

    let (p, st) = make(0, false, 16, false);
    assert!(lds_barrier_phases_safe(&p, &st, [64, 1, 1]));

    let (p, st) = make(0, false, 4, false);
    assert!(!lds_barrier_phases_safe(&p, &st, [64, 1, 1]));

    let (p, st) = make(0, false, 0, false);
    assert!(!lds_barrier_phases_safe(&p, &st, [64, 1, 1]));

    let (p, st) = make(4, false, 16, false);
    assert!(!lds_barrier_phases_safe(&p, &st, [64, 1, 1]));

    let (p, st) = make(0, true, 16, false);
    assert!(!lds_barrier_phases_safe(&p, &st, [64, 1, 1]));

    let (p, st) = make(0, false, 16, true);
    assert!(!lds_barrier_phases_safe(&p, &st, [64, 1, 1]));
}

#[test]
fn lds_barrier_phases_safe_swizzle_branch_and_loop_wraparound() {
    let mut w_swz = vec![vop1(0x01, 2, CONST_0), vop1(0x01, 3, CONST_0 + 1)];
    w_swz.extend(ds_inst(0x0D, 0, 2, 3, 0, 0, 0));
    w_swz.extend(ds_inst(0x35, 4, 3, 0, 0, 0x1B, 0x80));
    w_swz.push(sopp(0x0A, 0));
    w_swz.extend(ds_inst(0x36, 5, 2, 0, 0, 0, 0));
    w_swz.push(sopp(0x01, 0));
    let (p, st) = build_structured(&w_swz);
    assert!(lds_barrier_phases_safe(&p, &st, [64, 1, 1]));

    let mut w_loop = vec![vop1(0x01, 2, CONST_0), vop1(0x01, 3, CONST_0 + 1)];
    let l_loop = w_loop.len();
    w_loop.extend(ds_inst(0x36, 4, 2, 0, 0, 0, 0));
    w_loop.push(sopp(0x0A, 0));
    w_loop.extend(ds_inst(0x0D, 0, 2, 3, 0, 0, 0));
    w_loop.push(sopc(0x06, 0, CONST_0));
    let br = w_loop.len();
    w_loop.push(sopp(0x04, (l_loop as isize - (br as isize + 1)) as i16));
    w_loop.push(sopp(0x01, 0));
    let (p, st) = build_structured(&w_loop);
    assert!(!lds_barrier_phases_safe(&p, &st, [64, 1, 1]));
}

#[test]
fn legacy_mul_exact_guard_elision_and_dxil_validation() {
    use crate::ShaderIr::Native::{ComputeIo, RootParam};

    struct HostWaveGuard(Option<u32>);
    impl HostWaveGuard {
        fn set(w: u32) -> Self {
            Self(TEST_HOST_WAVE.replace(Some(w)))
        }
    }
    impl Drop for HostWaveGuard {
        fn drop(&mut self) {
            TEST_HOST_WAVE.set(self.0);
        }
    }
    let _hw = HostWaveGuard::set(32);

    let buffer_load_dword = |vdst: u32, vaddr: u32, srsrc: u32| -> [u32; 2] {
        [
            0xE030_1000,
            (CONST_0 << 24) | ((srsrc >> 2) << 16) | (vdst << 8) | vaddr,
        ]
    };
    let buffer_store_dword = |vdata: u32, vaddr: u32, srsrc: u32| -> [u32; 2] {
        [
            0xE070_1000,
            (CONST_0 << 24) | ((srsrc >> 2) << 16) | (vdata << 8) | vaddr,
        ]
    };

    let run_case = |mul_words: &[u32]| -> Lowered {
        let mut w = vec![
            sop1(0x03, 5, CONST_0),
            0xF408_0202,
            0xFA00_0000,
            0xF408_0302,
            0xFA00_0020,
            vop2(0x1A, 10, CONST_0 + 2, 0),
        ];
        w.extend(buffer_load_dword(1, 10, 8));
        w.push(vop2(0x1A, 11, CONST_0 + 3, 0));
        w.extend(buffer_load_dword(2, 11, 8));
        w.push(vop1(0x06, 4, vgpr(0)));
        w.push(vop2(0x1A, 12, CONST_0 + 1, 0));
        w.push(vop1(0x06, 5, vgpr(12)));
        w.extend_from_slice(mul_words);
        w.extend(buffer_store_dword(3, 10, 12));
        w.push(sopp(0x01, 0));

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
        let native = NativeProgram {
            stage: HwStage::Cs,
            wave64: false,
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
                rsrc2: 5 << 1,
                threads: [32, 1, 1],
            }),
            code: w.iter().flat_map(|x| x.to_le_bytes()).collect(),
        };
        let p = crate::ShaderIr::IrCore::build(&native.code, native.wave64, native.vgprs)
            .expect("ir::build");
        let st = crate::ShaderIr::Structure::structure(&p).expect("structure");
        let res = crate::ShaderIr::Resource::track(&p, &native.layout, native.stage, Some(&st))
            .expect("resource::track");
        let io = crate::ShaderIr::Io::raise(&p, &native).expect("io::raise");
        let mut l = lower(&Parts {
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
        .expect("lower succeeds");
        if let Ok(mut v) = super::super::Validator::Validator::load(
            super::super::Validator::Validator::default_path().as_deref(),
        ) {
            v.validate(&mut l.dxil)
                .expect("dxil.dll accepts legacy_mul shader");
        }
        l
    };

    assert_eq!(
        run_case(&[vop2(0x07, 3, 244, 1)]).legacy_mul_guard_checks,
        0,
        "2.0 * dynamic skips bitmask guard"
    );
    assert_eq!(
        run_case(&[vop2(0x07, 3, 245, 1)]).legacy_mul_guard_checks,
        0,
        "-2.0 * dynamic skips bitmask guard"
    );

    assert_eq!(
        run_case(&[vop2(0x07, 3, vgpr(4), 5)]).legacy_mul_guard_checks,
        0,
        "bounded * bounded skips bitmask guard"
    );

    assert_eq!(
        run_case(&[vop2(0x07, 3, vgpr(4), 1)]).legacy_mul_guard_checks,
        1,
        "bounded * dynamic checks only the bounded operand"
    );

    assert_eq!(
        run_case(&[vop2(0x07, 3, vgpr(1), 2)]).legacy_mul_guard_checks,
        2,
        "dynamic * dynamic must keep both bitmask guards"
    );

    assert_eq!(
        run_case(&[vop2(0x07, 3, CONST_0, 1)]).legacy_mul_guard_checks,
        0,
        "0.0 * dynamic folds directly to +0.0"
    );
    assert_eq!(
        run_case(&[vop2(0x07, 3, 255, 1), 0x0000_0001]).legacy_mul_guard_checks,
        0,
        "denormal constant * dynamic folds directly to +0.0"
    );

    assert_eq!(
        run_case(&[vop2(0x07, 3, 255, 1), 0x7F80_0000]).legacy_mul_guard_checks,
        2,
        "+Inf * dynamic must keep guard"
    );

    assert_eq!(
        run_case(&[vop2(0x07, 3, 255, 4), 0x7F80_0000]).legacy_mul_guard_checks,
        1,
        "+Inf * bounded must check bounded operand for zero"
    );
}
