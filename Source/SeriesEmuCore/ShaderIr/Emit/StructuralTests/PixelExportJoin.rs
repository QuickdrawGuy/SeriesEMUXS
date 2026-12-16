use super::*;
#[test]
fn pixel_export_join_preserves_colour_branch_and_discards_empty_branch() {
    let mut w = vec![vop1(0x01, 0, 242), sopc(0x00, 2, CONST_0), 0];
    w.extend(exp_inst(0, 0xf, true, true, [0, 0, 0, 0]));
    let branch_join = w.len();
    w.push(0);
    let empty = w.len();
    w.push(sopp(0x00, 0));
    let join = w.len();
    w.push(sopp(0x01, 0));
    w[2] = sopp(0x04, (empty as isize - 3) as i16);
    w[branch_join] = sopp(0x02, (join as isize - branch_join as isize - 1) as i16);
    let n = ps_native(&w, 4 << 1, 0);
    let mut l = lower_native(&n, vec![sv_target(4, 9)]).unwrap();
    assert!(
        l.exit_discard_values.iter().any(|v| v == &vec![0, 1]),
        "a shared return must preserve the exporting path and kill the empty path; got {:?}",
        l.exit_discard_values
    );
    validate_export_dxil(&mut l.dxil);
}

#[test]
fn pixel_empty_shared_exit_still_discards() {
    let w = vec![
        sopc(0x00, 2, CONST_0),
        sopp(0x04, 2),
        sopp(0x00, 0),
        sopp(0x02, 1),
        sopp(0x00, 0),
        sopp(0x01, 0),
    ];
    let n = ps_native(&w, 4 << 1, 0);
    let mut l = lower_native(&n, vec![sv_target(4, 9)]).unwrap();
    assert!(!l.exit_discard_values.is_empty());
    assert!(
        l.exit_discard_values.iter().all(|v| v == &vec![1]),
        "empty paths must still be killed: {:?}",
        l.exit_discard_values
    );
    validate_export_dxil(&mut l.dxil);
}
#[test]
fn pixel_export_before_loop_survives_shared_return() {
    let mut w = vec![vop1(0x01, 0, 242)];
    w.extend(exp_inst(0, 0xf, true, true, [0, 0, 0, 0]));
    let head = w.len();
    w.push(sop2(0x00, 2, 2, CONST_NEG1));
    w.push(sopc(0x04, 2, CONST_0));
    let br = w.len();
    w.push(sopp(0x05, (head as isize - br as isize - 1) as i16));
    w.push(sopp(0x01, 0));
    let n = ps_native(&w, 4 << 1, 0);
    let mut l = lower_native(&n, vec![sv_target(4, 9)]).unwrap();
    assert!(
        l.exit_discard_values.iter().any(|v| v == &vec![0]),
        "exported colour must survive the loop: {:?}",
        l.exit_discard_values
    );
    validate_export_dxil(&mut l.dxil);
}

fn validate_export_dxil(dxil: &mut Vec<u8>) {
    #[cfg(windows)]
    {
        let mut validator = Validator::Validator::load(Validator::Validator::default_path().as_deref())
            .expect("the Windows SDK DXIL validator is required for pixel export regression tests");
        validator.validate(dxil).expect("pixel export DXIL must validate");
    }
    #[cfg(not(windows))]
    let _ = dxil;
}
