

use super::*;

const S_ENDPGM: u32 = 0xBF81_0000;

fn built(words: &[u32]) -> Program {
    built_on(words, true)
}

fn built_on(words: &[u32], wave64: bool) -> Program {
    let mut words = words.to_vec();
    words.push(S_ENDPGM);
    let code: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    build(&code, wave64, 16).expect("ir::build")
}

fn branches_named(p: &Program, name: &str) -> usize {
    p.blocks
        .iter()
        .filter(|b| b.insts.last().is_some_and(|i| i.name() == name))
        .count()
}

fn far_early_out(extra: &[u32], work_at_end: bool) -> Program {
    let rest = [
        0x7E02_0281,
        0x3404_0082,
        0x38 << 26 | 0x1C << 18 | 1 << 12,
        0x80 << 24 | 2 << 16 | 1 << 8 | 2,
    ];
    let jump = [
        0xBE8E_1F00,
        0x800E_FF0E,
        4 * (4 + rest.len() as u32),
        0x820F_800F,
        0xBE80_200E,
    ];
    let mut words = vec![
        0x7D88_0000,
        0xBE8C_246A,
        0xBF89_0000 | (extra.len() + jump.len()) as u32,
    ];
    words.extend_from_slice(extra);
    words.extend_from_slice(&jump);
    words.extend_from_slice(&rest);
    if work_at_end {
        words.push(0x7E06_0281);
    }
    built(&words)
}

#[test]
fn a_far_early_out_is_left_out_by_both_stripped_forms() {
    let p = far_early_out(&[], false);
    assert_eq!(branches_named(&p, "s_cbranch_execnz"), 1);
    for gone in [false, true] {
        let forms = with_gone(gone, || {
            [
                ("early-outs", without_early_outs(&p)),
                ("skips", without_skips(&p, false)),
                ("deep", without_skips(&p, true)),
            ]
        });
        for (name, form) in forms {
            let form = form
                .unwrap_or_else(|| panic!("without {name}, gone {gone}: far early-out stayed"));
            assert_eq!(
                branches_named(&form, "s_cbranch_execnz"),
                0,
                "without {name}, gone {gone}"
            );
        }
    }
}

#[test]
fn what_follows_a_left_out_far_early_out_is_the_code_every_lane_runs() {
    let p = far_early_out(&[], false);
    let form = without_early_outs(&p).expect("left out");
    let b = form
        .blocks
        .iter()
        .position(|b| b.insts.iter().any(|i| i.name() == "buffer_store_dword"))
        .expect("the store");
    assert_eq!(form.blocks[b].preds.len(), 1, "reached by one way only");
    let before = form.blocks[b].preds[0];
    assert_eq!(form.blocks[before].exit, Exit::Jump(b));
    assert!(left(&form).is_empty());
}

#[test]
fn a_far_jump_that_does_work_is_not_an_early_out() {
    for (name, p) in [
        ("work in the jump", far_early_out(&[0xBE94_0385], false)),
        ("work at the target", far_early_out(&[], true)),
    ] {
        assert_eq!(branches_named(&p, "s_cbranch_execnz"), 1, "{name}");
        assert!(without_early_outs(&p).is_none(), "{name}");
        assert!(without_skips(&p, false).is_none(), "{name}");
        assert!(without_skips(&p, true).is_none(), "{name}");
    }
}

fn parked_across_an_inner_branch(then: u32) -> Program {
    let body = [
        0xBE96_0414,
        0xBF06_8001,
        0xBF85_0002,
        then,
        0xBF82_0001,
        0xBE98_0382,
        0xBE94_0416,
    ];
    let mut words = vec![
        0xBE94_0406,
        0x7D88_0000,
        0xBE8C_246A,
        0xBF88_0000 | body.len() as u32,
    ];
    words.extend_from_slice(&body);
    words.extend_from_slice(&[0xBEFE_040C, 0x7E02_0214]);
    built(&words)
}

#[test]
fn a_skip_whose_scalars_pass_an_inner_branch_unchanged_is_left_out() {
    let p = parked_across_an_inner_branch(0xBE96_0314);
    assert_eq!(branches_named(&p, "s_cbranch_execz"), 1);
    assert!(without_skips(&p, false).is_none());
    let deep = without_skips(&p, true).expect("left out");
    assert_eq!(branches_named(&deep, "s_cbranch_execz"), 0);
    let marked = with_gone(true, || without_skips(&p, true)).expect("left out as mark");
    assert_eq!(left(&marked).len(), 1);
}

#[test]
fn a_skip_whose_scalar_an_inner_branch_changes_is_kept() {
    let p = parked_across_an_inner_branch(0xBE96_0387);
    assert_eq!(branches_named(&p, "s_cbranch_execz"), 1);
    for gone in [false, true] {
        assert!(
            with_gone(gone, || without_skips(&p, false)).is_none(),
            "gone {gone}"
        );
        assert!(
            with_gone(gone, || without_skips(&p, true)).is_none(),
            "gone {gone}"
        );
    }
}

#[test]
fn a_skip_before_a_counted_loop_that_reads_a_lane_opens_only_under_stall_guard_off() {
    let words = [
        0x7D88_0000,
        0xBE8C_246A,
        0xBF88_0000 | 5,
        0x7E28_0501,
        0xBE95_0380,
        0x8015_8115,
        0xBF0A_1415,
        0xBF85_0000 | 0xFFFD,
        0xBEFE_040C,
    ];
    let p = built(&words);
    assert!(without_skips(&p, true).is_none());
    assert!(with_gone(true, || without_skips(&p, true)).is_none());
    let open = with_gone(true, || with_stall_guard_off(|| without_skips(&p, true)))
        .expect("opened under stall_guard_off with gone marks");
    assert_eq!(left(&open).len(), 1);
}

fn writelane(n: u32, x: u32, lane: u32) -> Vec<u32> {
    vec![0xD761_0000 | n, (128 + lane) << 9 | x]
}

fn readlane(x: u32, n: u32, lane: u32) -> Vec<u32> {
    vec![0xD760_0000 | x, (128 + lane) << 9 | (256 + n)]
}

fn instructions<'a>(p: &'a Program, name: &str) -> Vec<&'a Inst> {
    p.blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter(|i| i.name() == name)
        .collect()
}

fn regs<T>(of: &[(Reg, T)]) -> Vec<Reg> {
    of.iter().map(|r| r.0).collect()
}

#[test]
fn a_pair_parked_in_lanes_that_hold_other_scalars_elsewhere_moves_as_a_pair() {
    let p = built(
        &[
            writelane(10, 20, 4),
            writelane(10, 21, 5),
            vec![0x7E04_0281],
            readlane(22, 10, 4),
            readlane(23, 10, 5),
            writelane(10, 30, 4),
            readlane(31, 10, 4),
        ]
        .concat(),
    );
    let wide = instructions(&p, "s_mov_b64");
    let [save, restore] = wide[..] else {
        panic!("expected 2 pair moves, got {}", wide.len());
    };
    assert_eq!(regs(&save.reads), [Reg::S(20), Reg::S(21)]);
    assert_eq!(regs(&restore.writes), [Reg::S(22), Reg::S(23)]);
    assert_eq!(regs(&restore.reads), regs(&save.writes));
    let narrow = instructions(&p, "s_mov_b32");
    let lone_save = narrow
        .iter()
        .find(|i| regs(&i.reads) == [Reg::S(30)])
        .expect("the save of s30");
    let lone_restore = narrow
        .iter()
        .find(|i| regs(&i.writes) == [Reg::S(31)])
        .expect("the restore into s31");
    assert_eq!(regs(&lone_restore.reads), regs(&lone_save.writes));
    assert!(
        regs(&lone_save.writes)
            .iter()
            .all(|r| !regs(&save.writes).contains(r))
    );
}

#[test]
fn a_pair_parked_for_a_wave32_program_stays_two_scalars() {
    let p = built_on(
        &[
            writelane(10, 20, 4),
            writelane(10, 21, 5),
            vec![0x7E04_0281],
            readlane(22, 10, 4),
            readlane(23, 10, 5),
            writelane(10, 30, 4),
            readlane(31, 10, 4),
        ]
        .concat(),
        false,
    );
    assert!(instructions(&p, "s_mov_b64").is_empty());
    assert_eq!(instructions(&p, "s_mov_b32").len(), 6);
}

#[test]
fn a_parked_pair_another_save_or_restore_shares_stays_two_scalars() {
    let cases = [
        (
            "a lone restore of the lane",
            vec![
                writelane(10, 20, 4),
                writelane(10, 21, 5),
                readlane(22, 10, 4),
                readlane(23, 10, 5),
                readlane(24, 10, 4),
            ],
        ),
        (
            "another save of the lane on one path to the restore",
            vec![
                writelane(10, 20, 4),
                writelane(10, 21, 5),
                vec![0xBF06_8001, 0xBF85_0002],
                writelane(10, 30, 4),
                readlane(22, 10, 4),
                readlane(23, 10, 5),
            ],
        ),
    ];
    for (name, words) in cases {
        let p = built(&words.concat());
        assert!(instructions(&p, "s_mov_b64").is_empty(), "{name}");
        assert!(!instructions(&p, "s_mov_b32").is_empty(), "{name}");
    }
}
