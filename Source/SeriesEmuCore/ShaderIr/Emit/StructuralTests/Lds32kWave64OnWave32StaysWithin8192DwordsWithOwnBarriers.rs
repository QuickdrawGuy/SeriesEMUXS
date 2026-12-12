use super::*;

#[test]
pub(in crate::ShaderIr::Emit::StructuralTests) fn lds_32k_wave64_on_wave32_stays_within_8192_dwords_with_own_barriers() {
    let _hw = HostWave::set(32);

    let mut w = load_srv_uav();
    w.push(vop2(0x1A, 10, CONST_0 + 2, 0));
    w.extend(buffer_load_dword(1, 10, 8));

    w.push(sop1(0x10, 16, EXEC_LO));
    w.push(sop1(0x14, 17, EXEC_LO));
    w.extend(vop3(0x365, 2, EXEC_LO, CONST_0, 0));
    w.extend(vop3(0x366, 2, EXEC_HI, vgpr(2), 0));
    w.extend(vop3(0x365, 3, CONST_NEG1, CONST_0, 0));
    w.extend(vop3(0x366, 3, CONST_NEG1, vgpr(3), 0));
    w.push(sop1(0x04, 18, EXEC_LO));
    w.push(vopc(0xD2, 17, 3));
    w.push(vop1(0x01, 4, 16));
    w.push(vop1(0x01, 5, CONST_0));
    w.extend(ds_inst(0x20, 6, 5, 4, 0, 0, 0));
    w.push(sop1(0x04, EXEC_LO, 18));
    w.push(vop1(0x02, 20, vgpr(6)));
    w.push(vop2(0x25, 7, 20, 2));
    w.push(sopp(0x0A, 0));

    w.push(sop1(0x04, 22, EXEC_LO));
    w.push(vopc(0xD5, CONST_0, 1));
    w.push(sopp(0x08, 2));
    w.extend(ds_inst(0x0D, 0, 10, 7, 0, 0, 0));
    w.push(sop1(0x04, EXEC_LO, 22));
    w.push(sopp(0x0A, 0));
    w.extend(ds_inst(0x36, 8, 10, 0, 0, 0, 0));
    w.extend(buffer_store_dword(8, 10, 12));
    w.push(sopp(0x01, 0));

    let native = cs_native(&w, true, [64, 1, 1], 32768);
    let p = IrCore::build(&native.code, native.wave64, native.vgprs).expect("ir::build");
    let st = Structure::structure(&p).expect("structure");
    assert!(
        Lower::wave_local(&p, &st).is_err(),
        "normal wave_local must not hijack LDS-counter shaders before OWN_BARRIERS fallback"
    );
    assert!(
        Lower::with_own_barriers(|| Lower::wave_local(&p, &st)).is_ok(),
        "wave_local must accept ds_add_rtn_u32 reservation under OWN_BARRIERS fallback"
    );

    let mut lowered =
        Lower::with_own_barriers(|| Lower::with_local_waves(|| lower_native(&native, Vec::new())))
            .expect("32 KiB LDS Wave64 shader lowers under local_waves + own_barriers");
    assert_eq!(lowered.wave_size, Some(32));
    assert_eq!(
        lowered.lds_dwords,
        Lower::MAX_LDS_DWORDS,
        "must not exceed D3D12's 8192-dword (32 KiB) LDS limit"
    );
    validate_dxil(&mut lowered.dxil);

    let io = Io::raise(&p, &native).expect("io::raise");
    let res = Resource::track(&p, &native.layout, native.stage, Some(&st)).expect("resources");
    let c = empty_container();
    let mut emitted = super::super::emit(&c, &native, &p, &st, &io, &res)
        .expect("emit lowers 32 KiB shader with split_lds barriers intact");
    assert!(
        emitted.lds_meetings[0] > 0,
        "emit must preserve split_lds barriers rather than dropping them"
    );
    validate_dxil(&mut emitted.dxil);

    let mut w2 = load_srv_uav();
    w2.push(vop2(0x1A, 10, CONST_0 + 2, 0));
    w2.extend(buffer_load_dword(1, 10, 8));
    w2.push(sop1(0x10, 16, EXEC_LO));
    w2.push(sop1(0x14, 17, EXEC_LO));
    w2.extend(vop3(0x365, 2, EXEC_LO, CONST_0, 0));
    w2.extend(vop3(0x366, 2, EXEC_HI, vgpr(2), 0));
    w2.extend(vop3(0x365, 3, CONST_NEG1, CONST_0, 0));
    w2.extend(vop3(0x366, 3, CONST_NEG1, vgpr(3), 0));
    w2.push(sop1(0x04, 18, EXEC_LO));
    w2.push(vopc(0xD2, 17, 3));
    w2.push(vop1(0x01, 4, 16));
    w2.push(vop1(0x01, 5, CONST_0));
    w2.extend(ds_inst(0x20, 6, 5, 4, 0, 0, 0));
    w2.push(sop1(0x04, EXEC_LO, 18));
    w2.push(vop1(0x02, 20, vgpr(6)));
    w2.push(vop2(0x25, 7, 20, 2));
    w2.push(sopp(0x0A, 0));
    w2.push(vop1(0x01, 9, CONST_0));
    w2.push(vop1(0x01, 11, CONST_0 + 1));
    w2.push(vop1(0x01, 8, CONST_0));
    w2.push(sop1(0x03, 21, CONST_0));
    w2.push(sop1(0x04, 22, EXEC_LO));
    w2.push(vopc(0xD5, CONST_0, 1));
    let br_skip2 = w2.len();
    w2.push(0);
    w2.extend(ds_inst(0x20, 12, 9, 11, 0, 0, 0));
    w2.extend(ds_inst(0x36, 8, 9, 0, 0, 64, 0));
    w2.push(vop2(0x25, 8, vgpr(12), 8));
    w2.push(sop1(0x03, 21, CONST_0 + 1));
    let l_after2 = w2.len();
    w2[br_skip2] = sopp(0x08, (l_after2 as isize - (br_skip2 as isize + 1)) as i16);
    w2.push(sop1(0x04, EXEC_LO, 22));
    w2.push(sopp(0x0A, 0));
    w2.push(vop2(0x25, 8, 21, 8));
    w2.push(vop2(0x25, 8, vgpr(7), 8));
    w2.extend(buffer_store_dword(8, 10, 12));
    w2.push(sopp(0x01, 0));

    let native2 = cs_native(&w2, true, [128, 1, 1], 32768);
    let p2 = IrCore::build(&native2.code, native2.wave64, native2.vgprs).expect("ir::build");
    let st2 = Structure::structure(&p2).expect("structure");
    let io2 = Io::raise(&p2, &native2).expect("io::raise");
    let res2 = Resource::track(&p2, &native2.layout, native2.stage, Some(&st2)).expect("resources");
    assert!(Lower::wave_local(&p2, &st2).is_err());
    assert!(Lower::with_own_barriers(|| Lower::wave_local(&p2, &st2)).is_ok());
    assert!(Lower::lds_barrier_phases_safe(&p2, &st2, [128, 1, 1]));

    let no_own = Lower::with_local_waves(|| lower_native(&native2, Vec::new()))
        .expect("normal local_waves lowers as Wave64 without dropping split_lds");
    assert_eq!(
        no_own.wave_size,
        Some(64),
        "without OWN_BARRIERS, unsynchronizable branched LDS must not drop split_lds"
    );
    let mut with_own =
        Lower::with_own_barriers(|| Lower::with_local_waves(|| lower_native(&native2, Vec::new())))
            .expect("explicit with_own_barriers helper lowers to Wave32");
    assert_eq!(with_own.wave_size, Some(32));
    assert_eq!(with_own.lds_dwords, Lower::MAX_LDS_DWORDS);
    assert_eq!(with_own.lds_meetings, [0, 0]);
    validate_dxil(&mut with_own.dxil);

    let host2 = super::super::emit(&c, &native2, &p2, &st2, &io2, &res2)
        .expect("emit succeeds without invoking OWN_BARRIERS");
    let (min_w2, max_w2, _) = psv0_info(&host2.dxil);
    assert_eq!(
        (min_w2, max_w2),
        (64, 64),
        "emit must NEVER invoke OWN_BARRIERS to drop split_lds barriers and force WaveSize(32)"
    );
}

#[test]
pub(in crate::ShaderIr::Emit::StructuralTests) fn batch_slots_respects_32k_lds_budget() {
    let _hw = HostWave::set(32);

    let mut w = load_srv_uav();
    w.push(vop2(0x1A, 10, CONST_0 + 2, 0));
    w.extend(buffer_load_dword(1, 10, 8));
    for k in 0..6u32 {
        w.extend(vop3(0x360, 16 + k, vgpr(1), CONST_0 + 3, 0));
    }
    w.push(sop2(0x00, 16, 16, 17));
    w.push(sop2(0x00, 16, 16, 18));
    w.push(sop2(0x00, 16, 16, 19));
    w.push(sop2(0x00, 16, 16, 20));
    w.push(sop2(0x00, 16, 16, 21));
    w.push(vop1(0x01, 2, 16));
    w.extend(buffer_store_dword(2, 10, 12));
    w.push(sopp(0x01, 0));

    let native_fits = cs_native(&w, true, [64, 1, 1], 63 * 512);
    let mut l_fits = lower_native(&native_fits, Vec::new()).expect("fits lowers");
    assert_eq!(l_fits.wave_size, Some(32));
    assert!(l_fits.lds_dwords <= Lower::MAX_LDS_DWORDS);
    validate_dxil(&mut l_fits.dxil);

    let mut w_many = load_srv_uav();
    w_many.push(vop2(0x1A, 10, CONST_0 + 2, 0));
    w_many.extend(buffer_load_dword(1, 10, 8));
    w_many.push(sop1(0x03, 16, CONST_0));
    for _ in 0..70u32 {
        w_many.extend(vop3(0x360, 17, vgpr(1), CONST_0 + 3, 0));
        w_many.push(sop2(0x00, 16, 16, 17));
    }
    w_many.push(vop1(0x01, 2, 16));
    w_many.extend(buffer_store_dword(2, 10, 12));
    w_many.push(sopp(0x01, 0));
    let native_tight = cs_native(&w_many, true, [128, 1, 1], 63 * 512);
    let mut l_tight = lower_native(&native_tight, Vec::new()).expect("tight lowers");
    assert_eq!(l_tight.wave_size, Some(32));
    assert!(
        l_tight.lds_dwords <= Lower::MAX_LDS_DWORDS,
        "lds_dwords={} exceeded 8192",
        l_tight.lds_dwords
    );
    validate_dxil(&mut l_tight.dxil);
}

#[test]
pub(in crate::ShaderIr::Emit::StructuralTests) fn negated_ds_add_lowers_via_cas_loop_and_validates() {
    let _hw = HostWave::set(32);
    let make = |negate: bool| -> Vec<u32> {
        let mut w = load_srv_uav();
        w.push(vop2(0x1A, 10, CONST_0 + 2, 0));
        w.extend(buffer_load_dword(1, 10, 8));
        w.push(vop1(0x01, 2, CONST_0));
        if negate {
            w.push(vop2(0x26, 3, CONST_0, 1));
        } else {
            w.push(vop2(0x25, 3, CONST_0 + 1, 1));
        }
        w.extend(ds_inst(0x00, 0, 2, 3, 0, 0, 0));
        w.push(sopp(0x0A, 0));
        w.extend(ds_inst(0x36, 4, 2, 0, 0, 0, 0));
        w.extend(buffer_store_dword(4, 10, 12));
        w.push(sopp(0x01, 0));
        w
    };

    let mut plain = lower_native(&cs_native(&make(false), false, [32, 1, 1], 512), Vec::new())
        .expect("plain ds_add_u32 lowers");
    let mut neg = lower_native(&cs_native(&make(true), false, [32, 1, 1], 512), Vec::new())
        .expect("negated ds_add_u32 lowers");

    assert!(
        neg.dxil.len() > plain.dxil.len(),
        "negated ds_add_u32 must emit CAS loop (len {} vs plain {})",
        neg.dxil.len(),
        plain.dxil.len()
    );
    validate_dxil(&mut plain.dxil);
    validate_dxil(&mut neg.dxil);
}

#[test]
pub(in crate::ShaderIr::Emit::StructuralTests) fn guarded_ds_read_swizzle_and_first_thread_init_lower_and_validate() {
    let _hw = HostWave::set(32);
    let mut w = load_srv_uav();
    w.push(vop2(0x1A, 10, CONST_0 + 2, 0));
    w.extend(buffer_load_dword(1, 10, 8));

    w.push(sop1(0x03, 16, EXEC_LO));
    w.push(vopc(0xD2, CONST_0, 0));
    w.push(vop1(0x01, 2, CONST_0));
    w.push(vop1(0x01, 3, CONST_0 + 42));
    w.extend(ds_inst(0x0D, 0, 2, 3, 0, 0, 0));
    w.push(sop1(0x03, EXEC_LO, 16));
    w.push(sopp(0x0A, 0));

    w.push(sop1(0x03, 17, EXEC_LO));
    w.push(vopc(0xD5, CONST_0, 1));
    w.extend(ds_inst(0x36, 4, 1, 0, 0, 0, 0));
    w.extend(ds_inst(0x35, 5, 4, 0, 0, 0x1B, 0x80));
    w.push(sop1(0x03, EXEC_LO, 17));
    w.extend(buffer_store_dword(5, 10, 12));
    w.push(sopp(0x01, 0));

    let native = cs_native(&w, false, [32, 1, 1], 512);
    let mut lowered = lower_native(&native, Vec::new()).expect("guarded LDS/swizzle lowers");
    validate_dxil(&mut lowered.dxil);
}

#[test]
pub(in crate::ShaderIr::Emit::StructuralTests) fn path_sensitive_phi_liveness_prunes_dead_valid_zero_edge() {
    let _hw = HostWave::set(32);

    let mut w = Vec::new();
    w.push(sopc(0x06, 0, CONST_0));
    let br_else = w.len();
    w.push(0);

    w.push(sop1(0x03, 16, CONST_0));
    w.push(sop1(0x03, 17, 24));
    let br_join = w.len();
    w.push(0);

    let l_else = w.len();
    w[br_else] = sopp(0x04, (l_else as isize - (br_else as isize + 1)) as i16);
    w.push(sop1(0x03, 16, CONST_0 + 1));
    w.push(sop1(0x03, 17, CONST_0 + 7));

    let l_join = w.len();
    w[br_join] = sopp(0x02, (l_join as isize - (br_join as isize + 1)) as i16);
    w.push(sopc(0x07, 16, CONST_0));
    let br_skip = w.len();
    w.push(0);

    w.push(vop1(0x01, 0, 17));
    w.extend(exp_inst(0, 0x1, true, true, [0, 0, 0, 0]));
    w.push(sopp(0x01, 0));

    let l_done = w.len();
    w[br_skip] = sopp(0x04, (l_done as isize - (br_skip as isize + 1)) as i16);
    w.push(vop1(0x01, 0, CONST_0));
    w.extend(exp_inst(0, 0x1, true, true, [0, 0, 0, 0]));
    w.push(sopp(0x01, 0));

    let native = ps_native(&w, 4 << 1, 0);
    let mut lowered = lower_native(&native, vec![sv_target(1, 9)])
        .expect("path-sensitive phi liveness must prune dead valid==0 edge");
    validate_dxil(&mut lowered.dxil);
}

#[test]
pub(in crate::ShaderIr::Emit::StructuralTests) fn wave64_on_wave32_promotes_zero_lds_to_lane_pairs_and_guards_unbounded_widen() {
    let _hw = HostWave::set(32);

    let mut w = load_srv_uav();
    w.push(vop2(0x1A, 10, CONST_0 + 2, 0));
    w.extend(buffer_load_dword(1, 10, 8));
    w.push(vop1(0x01, 2, CONST_0));
    w.push(sop1(0x04, 18, EXEC_LO));
    w.push(vopc(0xD5, CONST_0, 1));
    let br_else = w.len();
    w.push(0);

    w.extend(vop3(0x360, 20, vgpr(1), CONST_0 + 40, 0));
    w.push(vop1(0x01, 2, 20));
    let l_else = w.len();
    w[br_else] = sopp(0x08, (l_else as isize - (br_else as isize + 1)) as i16);

    w.push(sop2(0x15, EXEC_LO, 18, EXEC_LO));
    let br_end = w.len();
    w.push(0);
    w.push(vop2(0x25, 2, CONST_0 + 5, 1));
    let l_end = w.len();
    w[br_end] = sopp(0x08, (l_end as isize - (br_end as isize + 1)) as i16);
    w.push(sop1(0x04, EXEC_LO, 18));
    w.extend(buffer_store_dword(2, 10, 12));
    w.push(sopp(0x01, 0));

    let native = cs_native(&w, true, [64, 1, 1], 0);
    let p = IrCore::build(&native.code, native.wave64, native.vgprs).expect("ir::build");
    let st = Structure::structure(&p).expect("structure");
    let io = Io::raise(&p, &native).expect("io::raise");
    let res = Resource::track(&p, &native.layout, native.stage, Some(&st)).expect("resources");
    let c = empty_container();
    let mut host =
        super::super::emit(&c, &native, &p, &st, &io, &res).expect("emit promotes to lane_pairs");
    validate_dxil(&mut host.dxil);

    let mut wu = load_srv_uav();
    wu.push(vop2(0x1A, 10, CONST_0 + 2, 0));
    wu.extend(buffer_load_dword(1, 10, 8));
    wu.push(vop1(0x01, 2, CONST_0));
    wu.push(sop1(0x04, 18, EXEC_LO));
    let l_loop = wu.len();
    wu.push(vopc(0xD5, CONST_0, 1));
    let br_exit = wu.len();
    wu.push(0);
    wu.extend(vop3(0x360, 20, vgpr(1), CONST_0 + 1, 0));
    wu.push(vop2(0x25, 2, 20, 2));
    wu.push(vop2(0x26, 1, vgpr(1), 0));
    let br_back = wu.len();
    wu.push(sopp(
        0x02,
        (l_loop as isize - (br_back as isize + 1)) as i16,
    ));
    let l_exit = wu.len();
    wu[br_exit] = sopp(0x08, (l_exit as isize - (br_exit as isize + 1)) as i16);
    wu.push(sop1(0x04, EXEC_LO, 18));
    wu.extend(buffer_store_dword(2, 10, 12));
    wu.push(sopp(0x01, 0));

    let native_u = cs_native(&wu, true, [64, 1, 1], 512);
    let pu = IrCore::build(&native_u.code, native_u.wave64, native_u.vgprs).expect("ir::build");
    let stu = Structure::structure(&pu).expect("structure");
    let iou = Io::raise(&pu, &native_u).expect("io::raise");
    let resu =
        Resource::track(&pu, &native_u.layout, native_u.stage, Some(&stu)).expect("resources");
    let widened =
        super::super::Lower::with_console_branches(|| super::super::widen(&c, &native_u, &pu, true, true));
    assert!(
        widened.is_err(),
        "safe single-wave widen must reject barriers inside an unbounded per-lane loop"
    );
    let mut host_u = super::super::emit(&c, &native_u, &pu, &stu, &iou, &resu)
        .expect("emit falls back cleanly to local_waves_any");
    validate_dxil(&mut host_u.dxil);
}

#[test]
pub(in crate::ShaderIr::Emit::StructuralTests) fn single_wave_widen_accepts_forward_branch_with_lds_and_validates() {
    let _hw = HostWave::set(32);

    let mut w = load_srv_uav();
    w.push(vop2(0x1A, 10, CONST_0 + 2, 0));
    w.extend(buffer_load_dword(1, 10, 8));
    w.push(vop1(0x01, 2, CONST_0));
    w.push(sop1(0x04, 18, EXEC_LO));
    w.push(vopc(0xD5, CONST_0, 1));
    let br_else = w.len();
    w.push(0);
    w.extend(vop3(0x360, 20, vgpr(1), CONST_0 + 40, 0));
    w.push(vop1(0x01, 2, 20));
    let l_else = w.len();
    w[br_else] = sopp(0x08, (l_else as isize - (br_else as isize + 1)) as i16);
    w.push(sop2(0x15, EXEC_LO, 18, EXEC_LO));
    let br_end = w.len();
    w.push(0);
    w.push(vop2(0x25, 2, CONST_0 + 5, 1));
    let l_end = w.len();
    w[br_end] = sopp(0x08, (l_end as isize - (br_end as isize + 1)) as i16);
    w.push(sop1(0x04, EXEC_LO, 18));
    w.extend(ds_inst(0x0D, 0, 10, 2, 0, 0, 0));
    w.push(sopp(0x0A, 0));
    w.extend(ds_inst(0x36, 3, 10, 0, 0, 0, 0));
    w.extend(buffer_store_dword(3, 10, 12));
    w.push(sopp(0x01, 0));

    let native = cs_native(&w, true, [64, 1, 1], 512);
    let p = IrCore::build(&native.code, native.wave64, native.vgprs).expect("ir::build");
    let c = empty_container();
    let (mut host, wave, _meets) =
        Lower::with_console_branches(|| super::super::widen(&c, &native, &p, true, true))
            .expect("forward-branch single-wave widen must succeed");
    assert_eq!(wave, Some(32));
    validate_dxil(&mut host.dxil);
}

#[test]
pub(in crate::ShaderIr::Emit::StructuralTests) fn prefer_local_waves_uses_zero_extra_lds_for_allocation_idiom() {
    let _hw = HostWave::set(32);
    let mut w = load_srv_uav();
    w.push(vop2(0x1A, 10, CONST_0 + 2, 0));
    w.push(sop1(0x10, 16, EXEC_LO));
    w.push(sop1(0x14, 17, EXEC_LO));
    w.extend(vop3(0x365, 2, EXEC_LO, CONST_0, 0));
    w.extend(vop3(0x366, 2, EXEC_HI, vgpr(2), 0));
    w.extend(vop3(0x365, 3, CONST_NEG1, CONST_0, 0));
    w.extend(vop3(0x366, 3, CONST_NEG1, vgpr(3), 0));
    w.push(sop1(0x04, 18, EXEC_LO));
    w.push(vopc(0xD2, 17, 3));
    w.push(vop1(0x01, 4, 16));
    w.push(vop1(0x01, 5, CONST_0));
    w.extend(ds_inst(0x20, 6, 5, 4, 0, 0, 0));
    w.push(sop1(0x04, EXEC_LO, 18));
    w.push(vop1(0x02, 20, vgpr(6)));
    w.push(vop2(0x25, 7, 20, 2));
    w.push(sopp(0x0A, 0));
    w.extend(buffer_store_dword(7, 10, 12));
    w.push(sopp(0x01, 0));

    let native = cs_native(&w, true, [64, 1, 1], 512);
    let p = IrCore::build(&native.code, native.wave64, native.vgprs).expect("ir::build");
    let st = Structure::structure(&p).expect("structure");
    let res = Resource::track(&p, &native.layout, native.stage, Some(&st)).expect("resources");
    assert!(
        Lower::with_own_barriers(|| Lower::prefer_local_waves(&p, &st, &res)),
        "allocation idiom must prefer exact local waves before cross-wave exchange under OWN_BARRIERS"
    );
    let mut lowered =
        Lower::with_own_barriers(|| Lower::with_local_waves(|| lower_native(&native, Vec::new())))
            .expect("local_waves lowers");
    assert_eq!(lowered.wave_size, Some(32));
    assert_eq!(
        lowered.lds_dwords, 128,
        "local_waves must not allocate exchange or halves scratch dwords"
    );
    validate_dxil(&mut lowered.dxil);
}

pub(in crate::ShaderIr::Emit::StructuralTests) fn psv0_info(dxil: &[u8]) -> (u32, u32, [u32; 3]) {
    let c = Container::parse(dxil).expect("parse emitted DXIL");
    let psv = c
        .part(FourCC(*b"PSV0"))
        .expect("emitted DXIL has PSV0 part")
        .data;
    assert!(psv.len() >= 52, "PSV0 too short: {}", psv.len());
    let u32_at = |off: usize| u32::from_le_bytes(psv[off..off + 4].try_into().unwrap());
    (u32_at(20), u32_at(24), [u32_at(40), u32_at(44), u32_at(48)])
}

pub(in crate::ShaderIr::Emit::StructuralTests) fn vop3_mod(
    op: u32,
    vdst: u32,
    src0: u32,
    src1: u32,
    src2: u32,
    abs: u32,
    neg: u32,
    opsel: u32,
) -> [u32; 2] {
    [
        0xD400_0000 | (op << 16) | ((opsel & 0xF) << 11) | ((abs & 7) << 8) | vdst,
        ((neg & 7) << 29) | (src2 << 18) | (src1 << 9) | src0,
    ]
}

pub(in crate::ShaderIr::Emit::StructuralTests) fn mimg_inst(
    op: u32,
    dmask: u32,
    dim: u32,
    vdata: u32,
    vaddr: u32,
    srsrc: u32,
    ssamp: u32,
) -> [u32; 2] {
    [
        0xF000_0000
            | ((op & 0x7F) << 18)
            | ((dmask & 0xF) << 8)
            | ((dim & 7) << 3)
            | ((op >> 7) & 1),
        ((ssamp >> 2) << 21) | ((srsrc >> 2) << 16) | (vdata << 8) | vaddr,
    ]
}

pub(in crate::ShaderIr::Emit::StructuralTests) fn mtbuf_load(op: u32, format: u32, vdata: u32, vaddr: u32, srsrc: u32) -> [u32; 2] {
    [
        0xE800_1000 | ((format & 0x7F) << 19) | ((op & 7) << 16),
        (CONST_0 << 24) | (((op >> 3) & 1) << 21) | ((srsrc >> 2) << 16) | (vdata << 8) | vaddr,
    ]
}
