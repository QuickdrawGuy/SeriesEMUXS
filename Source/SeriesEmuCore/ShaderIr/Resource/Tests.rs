
use std::ffi::OsStr;

use super::*;

const VCC_LO: u32 = 106;
const M0_REG: u32 = 124;
const EXEC_LO: u32 = 126;

fn vgpr(n: u32) -> u32 {
    256 + n
}
fn sop1(op: u32, sdst: u32, src0: u32) -> u32 {
    0xBE80_0000 | (sdst << 16) | (op << 8) | src0
}
fn sop2(op: u32, sdst: u32, src0: u32, src1: u32) -> u32 {
    0x8000_0000 | (op << 23) | (sdst << 16) | (src1 << 8) | src0
}
fn sopp(op: u32, imm16: i16) -> u32 {
    0xBF80_0000 | (op << 16) | u32::from(imm16 as u16)
}
fn vop1(op: u32, vdst: u32, src0: u32) -> u32 {
    0x7E00_0000 | (vdst << 17) | (op << 9) | src0
}
fn vopc(op: u32, src0: u32, vsrc1: u32) -> u32 {
    0x7C00_0000 | (op << 17) | (vsrc1 << 9) | src0
}

struct MovrelGuard(Option<bool>);

impl MovrelGuard {
    fn set(on: bool) -> Self {
        Self(TEST_MOVREL_WATERFALL.replace(Some(on)))
    }
}

impl Drop for MovrelGuard {
    fn drop(&mut self) {
        TEST_MOVREL_WATERFALL.set(self.0);
    }
}

fn track_words(words: &[u32]) -> (Program, Resources) {
    let code: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    let p = crate::ShaderIr::IrCore::build(&code, false, 16).expect("ir::build");
    let st = crate::ShaderIr::Structure::structure(&p).expect("structure");
    let res = track(&p, &[], HwStage::Cs, Some(&st)).expect("resource::track");
    (p, res)
}

fn movrel_loop_words(
    cmp_inst: u32,
    m0_src: u32,
    movrel_inst: u32,
    retry_inst: u32,
) -> Vec<u32> {
    let mut w = vec![sop1(0x03, 20, EXEC_LO)];
    let loop_start = w.len();
    w.push(vop1(0x02, 16, vgpr(0)));
    w.push(cmp_inst);
    w.push(sop1(0x3C, 18, VCC_LO));
    w.push(sop1(0x03, M0_REG, m0_src));
    w.push(movrel_inst);
    w.push(retry_inst);
    let br = w.len();
    let rel = (loop_start as isize - (br as isize + 1)) as i16;
    w.push(sopp(0x09, rel));
    w.push(sop1(0x03, EXEC_LO, 20));
    w.push(sopp(0x01, 0));
    w
}

#[test]
fn parse_movrel_waterfalls_handles_aliases_and_disable_tokens() {
    let os = OsStr::new;
    assert!(parse_movrel_waterfalls(None, None));
    for off in ["0", "off", "OFF", "false", "False", " 0 ", " false "] {
        assert!(
            !parse_movrel_waterfalls(Some(os(off)), None),
            "SeriesEmu={off:?}"
        );
        assert!(
            !parse_movrel_waterfalls(None, Some(os(off))),
            "SeriesEmu={off:?}"
        );
    }
    for on in ["1", "on", "ON", "true", "True", " 1 "] {
        assert!(parse_movrel_waterfalls(Some(os(on)), None), "SeriesEmu={on:?}");
        assert!(
            parse_movrel_waterfalls(None, Some(os(on))),
            "SeriesEmu={on:?}"
        );
    }

    assert!(!parse_movrel_waterfalls(Some(os("0")), Some(os("1"))));
    assert!(parse_movrel_waterfalls(Some(os("1")), Some(os("0"))));
}

#[test]
fn movrel_waterfall_proves_m0_readfirstlane_loops_and_respects_toggle() {
    let _on = MovrelGuard::set(true);
    let cmp_ok = vopc(0xC2, 16, 0);
    let retry_ok = sop2(0x12, EXEC_LO, EXEC_LO, 18);

    for movrel_inst in [vop1(0x42, 4, vgpr(1)), vop1(0x43, 3, vgpr(4))] {
        let words = movrel_loop_words(cmp_ok, 16, movrel_inst, retry_ok);
        let (p, res) = track_words(&words);
        let rfl_val = p.blocks[1].insts[0]
            .write(Reg::S(16))
            .expect("v_readfirstlane_b32 writes s16");
        assert_eq!(
            res.waterfall.compares,
            vec![(1, 1)],
            "proven v_movrel* M0 waterfall must record compare site"
        );
        assert_eq!(
            res.waterfall.reads,
            vec![rfl_val],
            "proven v_movrel* M0 waterfall must record v_readfirstlane_b32 result"
        );
    }

    let _off = MovrelGuard::set(false);
    let words = movrel_loop_words(cmp_ok, 16, vop1(0x42, 4, vgpr(1)), retry_ok);
    let (_, res) = track_words(&words);
    assert!(res.waterfall.compares.is_empty());
    assert!(res.waterfall.reads.is_empty());
}

#[test]
fn movrel_waterfall_leaves_unproven_loops_uncollapsed() {
    let _on = MovrelGuard::set(true);
    let cmp_ok = vopc(0xC2, 16, 0);
    let retry_ok = sop2(0x12, EXEC_LO, EXEC_LO, 18);
    let movreld = vop1(0x42, 4, vgpr(1));

    let wrong_vgpr = movrel_loop_words(vopc(0xC2, 16, 1), 16, movreld, retry_ok);
    let (_, res) = track_words(&wrong_vgpr);
    assert!(res.waterfall.compares.is_empty());
    assert!(res.waterfall.reads.is_empty());

    let wrong_pred = movrel_loop_words(vopc(0xC1, 16, 0), 16, movreld, retry_ok);
    let (_, res) = track_words(&wrong_pred);
    assert!(res.waterfall.compares.is_empty());
    assert!(res.waterfall.reads.is_empty());

    let non_rfl_m0 = movrel_loop_words(cmp_ok, 0, movreld, retry_ok);
    let (_, res) = track_words(&non_rfl_m0);
    assert!(res.waterfall.compares.is_empty());
    assert!(res.waterfall.reads.is_empty());

    let bad_retry = movrel_loop_words(cmp_ok, 16, movreld, sop1(0x03, EXEC_LO, 18));
    let (_, res) = track_words(&bad_retry);
    assert!(res.waterfall.compares.is_empty());
    assert!(res.waterfall.reads.is_empty());
}
