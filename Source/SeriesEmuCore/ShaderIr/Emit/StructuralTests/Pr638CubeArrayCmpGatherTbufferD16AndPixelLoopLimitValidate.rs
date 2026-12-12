use super::*;

#[test]
pub(in crate::ShaderIr::Emit::StructuralTests) fn alike_tracks_rmw_accumulators_and_16bit_partial_writes() {
    let _hw = HostWave::set(32);

    let mut w = load_srv_uav();
    w.push(vop2(0x1A, 10, CONST_0 + 2, 0));
    w.push(vop1(0x01, 1, vgpr(0)));
    w.push(vop1(0x01, 2, CONST_0 + 1));
    w.push(vop2(0x2B, 1, CONST_0 + 2, 2));
    w.push(vop1(0x01, 3, vgpr(0)));
    w.push(vop1(0x0A, 3, CONST_0 + 1));
    w.extend(buffer_store_dword(1, 10, 12));
    w.extend(buffer_store_dword(3, 10, 12));
    w.push(sopp(0x01, 0));

    let native = cs_native(&w, true, [64, 1, 1], 0);
    let p = IrCore::build(&native.code, native.wave64, native.vgprs).expect("ir::build");
    let st = Structure::structure(&p).expect("structure");
    let al = super::super::Alike::find(&p, &st, &[]).expect("alike::find");

    let find_val = |name: &str| {
        p.blocks
            .iter()
            .enumerate()
            .find_map(|(bi, b)| {
                b.insts
                    .iter()
                    .find(|inst| inst.machine.name() == Some(name))
                    .and_then(|inst| inst.writes.first().map(|(_, v)| (*v, bi)))
            })
            .unwrap_or_else(|| panic!("missing {name}"))
    };
    let (fmac_v, fmac_b) = find_val("v_fmac_f32");
    let (cvt_v, cvt_b) = find_val("v_cvt_f16_f32");
    let (uniform_v, uniform_b) = p
        .blocks
        .iter()
        .enumerate()
        .find_map(|(bi, b)| {
            b.insts
                .iter()
                .find(|inst| {
                    inst.machine.name() == Some("v_mov_b32")
                        && inst.writes.iter().any(|(r, _)| *r == IrCore::Reg::V(2))
                })
                .map(|inst| (inst.writes[0].1, bi))
        })
        .expect("v2 uniform mov");
    assert!(
        al.holds(uniform_v, uniform_b),
        "v2 = 1 must be wave-uniform"
    );
    assert!(
        !al.holds(fmac_v, fmac_b),
        "v_fmac_f32 reading divergent accumulator v1 must NOT be wave-uniform"
    );
    assert!(
        !al.holds(cvt_v, cvt_b),
        "v_cvt_f16_f32 preserving divergent upper 16 bits of v3 must NOT be wave-uniform"
    );

    let mut wb = load_srv_uav();
    wb.push(vop2(0x1A, 10, CONST_0 + 2, 0));
    wb.push(sopc(0x06, 0, CONST_0));
    let br_else = wb.len();
    wb.push(0);

    wb.push(sop1(0x04, 18, EXEC_LO));
    wb.push(vopc(0xD5, CONST_0, 0));
    let br_inner = wb.len();
    wb.push(0);
    wb.push(vop2(0x25, 1, CONST_0 + 1, 0));
    let l_inner_join = wb.len();
    wb[br_inner] = sopp(
        0x08,
        (l_inner_join as isize - (br_inner as isize + 1)) as i16,
    );
    wb.push(sop1(0x04, EXEC_LO, 18));
    wb.push(sop1(0x03, 16, CONST_0 + 1));
    let br_join = wb.len();
    wb.push(0);

    let l_else = wb.len();
    wb[br_else] = sopp(0x04, (l_else as isize - (br_else as isize + 1)) as i16);
    wb.push(sop1(0x03, 16, CONST_0 + 2));

    let l_join = wb.len();
    wb[br_join] = sopp(0x02, (l_join as isize - (br_join as isize + 1)) as i16);
    wb.push(sopc(0x06, 16, CONST_0 + 1));
    let br_post = wb.len();
    wb.push(0);
    wb.push(vop1(0x01, 2, CONST_0 + 7));
    wb.extend(buffer_store_dword(2, 10, 12));
    let l_end = wb.len();
    wb[br_post] = sopp(0x04, (l_end as isize - (br_post as isize + 1)) as i16);
    wb.push(sopp(0x01, 0));

    let native_b = cs_native(&wb, true, [64, 1, 1], 0);
    let pb = IrCore::build(&native_b.code, native_b.wave64, native_b.vgprs).expect("ir::build");
    let stb = Structure::structure(&pb).expect("structure");
    let alb = super::super::Alike::find(&pb, &stb, &[]).expect("alike::find");
    let post_br_block = pb
        .blocks
        .iter()
        .enumerate()
        .find(|(_, b)| {
            b.insts.iter().any(|inst| {
                inst.machine.name() == Some("s_cmp_eq_u32")
                    && inst.reads.iter().any(|(r, _)| *r == IrCore::Reg::S(16))
            })
        })
        .map(|(idx, _)| idx)
        .expect("post-join scalar compare block");
    assert!(
        alb.together[post_br_block],
        "outer scalar branch after reconverged inner divergent branch must stay wave-uniform"
    );
}

#[test]
pub(in crate::ShaderIr::Emit::StructuralTests) fn alike_branches_around_returns_none_for_divergent_scalar_branch() {
    let _hw = HostWave::set(32);

    let mut w = load_srv_uav();
    w.push(vop2(0x1A, 10, CONST_0 + 2, 0));
    w.extend(buffer_load_dword(1, 10, 8));
    w.push(sop1(0x03, 16, CONST_0));
    w.push(sop1(0x04, 18, EXEC_LO));
    w.push(vopc(0xD5, CONST_0, 1));
    let br_join = w.len();
    w.push(0);
    w.push(sop1(0x03, 16, CONST_0 + 1));
    let l_join = w.len();
    w[br_join] = sopp(0x08, (l_join as isize - (br_join as isize + 1)) as i16);
    w.push(sop1(0x04, EXEC_LO, 18));
    w.push(sopc(0x06, 16, CONST_0 + 1));
    let br_end = w.len();
    w.push(0);
    w.extend(vop3(0x360, 20, vgpr(1), CONST_0 + 40, 0));
    w.push(vop1(0x01, 2, 20));
    w.extend(buffer_store_dword(2, 10, 12));
    let l_end = w.len();
    w[br_end] = sopp(0x04, (l_end as isize - (br_end as isize + 1)) as i16);
    w.push(sopp(0x01, 0));

    let native = cs_native(&w, true, [64, 1, 1], 0);
    let p = IrCore::build(&native.code, native.wave64, native.vgprs).expect("ir::build");
    let st = Structure::structure(&p).expect("structure");
    let al = super::super::Alike::find(&p, &st, &[]).expect("alike::find");

    let exec_br_block = p
        .blocks
        .iter()
        .enumerate()
        .find(|(_, b)| {
            b.insts
                .last()
                .is_some_and(|i| i.name() == "s_cbranch_execz")
        })
        .map(|(idx, _)| idx)
        .expect("execz branch block");
    let then_block = match st.exits[exec_br_block] {
        Structure::LaneExit::Branch { not_taken, .. } => not_taken,
        _ => panic!("expected branch exit on exec_br_block"),
    };
    let scalar_br_block = p
        .blocks
        .iter()
        .enumerate()
        .find(|(_, b)| {
            b.insts.iter().any(|i| {
                i.name() == "s_cmp_eq_u32" && i.reads.iter().any(|(r, _)| *r == IrCore::Reg::S(16))
            })
        })
        .map(|(idx, _)| idx)
        .expect("divergent scalar branch block");
    let need_block = p
        .blocks
        .iter()
        .enumerate()
        .find(|(_, b)| b.insts.iter().any(|i| i.name() == "v_readlane_b32"))
        .map(|(idx, _)| idx)
        .expect("v_readlane_b32 need block");

    assert!(
        !al.together[exec_br_block],
        "execz branch on v1 must be divergent"
    );
    assert!(
        st.wave_any[exec_br_block].is_some(),
        "s_cbranch_execz is a wave_any branch"
    );
    assert_eq!(
        al.branches_around(&st, &[then_block]),
        Some(vec![exec_br_block]),
        "divergent wave_any branch enclosing needs must still be returned"
    );

    assert!(
        !al.together[scalar_br_block],
        "scalar branch on joined s16 must be divergent"
    );
    assert!(
        st.wave_any[scalar_br_block].is_none(),
        "s_cbranch_scc0 on s_cmp_eq_u32 is NOT a wave_any branch"
    );
    assert_eq!(
        al.branches_around(&st, &[need_block]),
        None,
        "divergent non-wave_any scalar branch enclosing needs MUST return None"
    );
}

#[test]
pub(in crate::ShaderIr::Emit::StructuralTests) fn single_wave_exact_widen_runs_before_approximate_local_waves_and_prefers_with_gone_false() {
    let _hw = HostWave::set(32);

    let mut w = load_srv_uav();
    w.push(vop2(0x1A, 10, CONST_0 + 2, 0));
    w.extend(buffer_load_dword(1, 10, 8));
    w.push(vop1(0x01, 2, CONST_0));
    w.push(sop1(0x04, 18, EXEC_LO));
    w.push(vopc(0xD5, CONST_0, 1));
    let br_else = w.len();
    w.push(0);
    w.push(sop1(0x10, 20, EXEC_LO));
    w.extend(vop3(0x360, 21, vgpr(1), CONST_0 + 40, 0));
    w.push(sop2(0x00, 20, 20, 21));
    w.push(vop1(0x01, 2, 20));
    let l_else = w.len();
    w[br_else] = sopp(0x08, (l_else as isize - (br_else as isize + 1)) as i16);
    w.push(sop2(0x15, EXEC_LO, 18, EXEC_LO));
    let br_end = w.len();
    w.push(0);
    w.push(vop2(0x25, 2, CONST_0 + 3, 1));
    let l_end = w.len();
    w[br_end] = sopp(0x08, (l_end as isize - (br_end as isize + 1)) as i16);
    w.push(sop1(0x04, EXEC_LO, 18));
    w.extend(ds_inst(0x0D, 0, 10, 2, 0, 0, 0));
    w.push(sopp(0x0A, 0));
    w.extend(ds_inst(0x36, 3, 10, 0, 0, 0, 0));
    w.extend(buffer_store_dword(3, 10, 12));
    w.push(sopp(0x01, 0));

    let native = cs_native(&w, true, [8, 8, 1], 512);
    let p = IrCore::build(&native.code, native.wave64, native.vgprs).expect("ir::build");
    let st = Structure::structure(&p).expect("structure");
    let io = Io::raise(&p, &native).expect("io::raise");
    let res = Resource::track(&p, &native.layout, native.stage, Some(&st)).expect("resources");
    let c = empty_container();

    assert!(
        lower_native(&native, Vec::new()).is_err(),
        "original per-lane lowering must fail on divergent v_readlane_b32"
    );
    assert!(
        Lower::wave_local(&p, &st).is_err(),
        "s_bcnt1 used as tile data must NOT pass exact wave_local"
    );

    let approx = Lower::with_local_waves_any(|| lower_native(&native, Vec::new()))
        .expect("local_waves_any accepts divergent s_bcnt1 + v_readlane_b32");

    let (mut host, wave) =
        IrCore::with_gone(false, || super::super::emit_forms(&c, &native, &p, &st, &io, &res))
            .expect("emit_forms succeeds");
    assert_eq!(wave, Some(32));
    assert_ne!(
        host.dxil, approx.dxil,
        "exact Wave64 lowering must emit cross-half exchange rather than approximate 8x4 half-wave"
    );
    validate_dxil(&mut host.dxil);

    let mut w_eo = load_srv_uav();
    w_eo.push(vop2(0x1A, 10, CONST_0 + 2, 0));
    w_eo.extend(buffer_load_dword(1, 10, 8));
    w_eo.push(vopc(0xD5, CONST_0, 1));
    let br_eo = w_eo.len();
    w_eo.push(0);
    w_eo.extend(vop3(0x360, 20, vgpr(1), CONST_0 + 40, 0));
    w_eo.push(vop1(0x01, 2, 20));
    w_eo.extend(buffer_store_dword(2, 10, 12));
    let l_eo_end = w_eo.len();
    w_eo[br_eo] = sopp(0x08, (l_eo_end as isize - (br_eo as isize + 1)) as i16);
    w_eo.push(sopp(0x01, 0));

    let native_eo = cs_native(&w_eo, true, [64, 1, 1], 0);
    let p_eo = IrCore::build(&native_eo.code, native_eo.wave64, native_eo.vgprs).expect("ir::build");
    let st_eo = Structure::structure(&p_eo).expect("structure");
    let io_eo = Io::raise(&p_eo, &native_eo).expect("io::raise");
    let res_eo = Resource::track(&p_eo, &native_eo.layout, native_eo.stage, Some(&st_eo))
        .expect("resources");
    let (gone_false, wf) = IrCore::with_gone(false, || {
        super::super::emit_forms(&c, &native_eo, &p_eo, &st_eo, &io_eo, &res_eo)
    })
    .expect("with_gone(false) succeeds");
    let (gone_true, wt) = IrCore::with_gone(true, || {
        super::super::emit_forms(&c, &native_eo, &p_eo, &st_eo, &io_eo, &res_eo)
    })
    .expect("with_gone(true) succeeds");
    assert_eq!(wf, Some(32));
    assert_eq!(wt, Some(32));
    assert_ne!(
        gone_false.dxil, gone_true.dxil,
        "with_gone(true) emits extra gone slot/checks whereas with_gone(false) does not"
    );
    let mut emitted_eo =
        super::super::emit(&c, &native_eo, &p_eo, &st_eo, &io_eo, &res_eo).expect("emit succeeds");
    assert_eq!(
        emitted_eo.dxil, gone_false.dxil,
        "emit must try with_gone(false) BEFORE with_gone(true)"
    );
    validate_dxil(&mut emitted_eo.dxil);
}

#[test]
pub(in crate::ShaderIr::Emit::StructuralTests) fn zero_lds_counted_loop_shadow_shader_uses_exact_lane_pairs() {
    let _hw = HostWave::set(32);

    let mut w = load_srv_uav();
    w.push(vop2(0x1A, 10, CONST_0 + 2, 0));
    w.extend(buffer_load_dword(1, 10, 8));
    w.push(vop1(0x01, 2, CONST_0));
    w.push(sop1(0x04, 18, EXEC_LO));
    w.push(vopc(0xD5, CONST_0, 1));
    let br_skip = w.len();
    w.push(0);

    w.push(sop1(0x03, 16, CONST_0));
    let l_loop = w.len();
    w.extend(vop3(0x360, 20, vgpr(1), CONST_0 + 40, 0));
    w.push(vop2(0x25, 2, 20, 2));
    w.push(sop2(0x00, 16, 16, CONST_0 + 1));
    w.push(sopc(0x0A, 16, 0));
    let br_back = w.len();
    w.push(sopp(
        0x05,
        (l_loop as isize - (br_back as isize + 1)) as i16,
    ));
    let l_done = w.len();
    w[br_skip] = sopp(0x08, (l_done as isize - (br_skip as isize + 1)) as i16);
    w.push(sop1(0x04, EXEC_LO, 18));
    w.extend(buffer_store_dword(2, 10, 12));
    w.push(sopp(0x01, 0));

    let native = cs_native(&w, true, [8, 16, 1], 0);
    let p = IrCore::build(&native.code, native.wave64, native.vgprs).expect("ir::build");
    let st = Structure::structure(&p).expect("structure");
    let io = Io::raise(&p, &native).expect("io::raise");
    let res = Resource::track(&p, &native.layout, native.stage, Some(&st)).expect("resources");
    let c = empty_container();

    assert!(
        IrCore::without_skips(&p, true).is_none(),
        "default stall guard keeps counted-loop lane-read skip closed"
    );

    let mut host = super::super::emit(&c, &native, &p, &st, &io, &res).expect("emit succeeds");
    let (_, _, threads) = psv0_info(&host.dxil);
    let total_threads: u32 = threads.iter().product();
    assert_eq!(
        total_threads, 64,
        "zero-LDS counted-loop Wave64 shader must use exact 64-thread lane_pairs (threads={threads:?})"
    );
    validate_dxil(&mut host.dxil);
}

#[test]
pub(in crate::ShaderIr::Emit::StructuralTests) fn pr638_cube_array_cmp_gather_tbuffer_d16_and_pixel_loop_limit_validate() {
    let _hw = HostWave::set(32);

    let make_tex_cs = |words: &[u32]| -> NativeProgram {
        let tbl = |kind, at, dwords| UsedResource {
            kind,
            root: RootType::Table,
            table_offset_dwords: at,
            lower_bound: 0,
            stride: 4,
            dwords,
            user_data: 4,
            slot: 1,
        };
        NativeProgram {
            stage: HwStage::Cs,
            wave64: false,
            vgprs: 32,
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
                RootParam {
                    root: RootType::Table,
                    table_offset_dwords: 0,
                    sgprs: 1,
                    base_register: 0,
                    user_data: 5,
                    slot: 2,
                },
            ],
            used: vec![
                tbl(ResourceType::Srv, 0, 8),
                tbl(ResourceType::Srv, 8, 8),
                tbl(ResourceType::Srv, 16, 8),
                tbl(ResourceType::Srv, 24, 4),
                tbl(ResourceType::Uav, 32, 4),
                UsedResource {
                    kind: ResourceType::Sampler,
                    root: RootType::Table,
                    table_offset_dwords: 0,
                    lower_bound: 0,
                    stride: 4,
                    dwords: 4,
                    user_data: 5,
                    slot: 2,
                },
            ],
            io: StageIo::Cs(ComputeIo {
                rsrc2: 6 << 1,
                threads: [32, 1, 1],
            }),
            code: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
        }
    };

    let sload = |op: u32, sdst: u32, sbase: u32, off: u32| -> [u32; 2] {
        [
            0xF400_0000 | (op << 18) | (sdst << 6) | (sbase >> 1),
            0xFA00_0000 | (off & 0x1F_FFFF),
        ]
    };

    let mut w = Vec::new();

    w.push(sop1(0x03, 6, 4));
    w.push(sop1(0x03, 7, CONST_0));
    w.push(sop1(0x03, 40, 5));
    w.push(sop1(0x03, 41, CONST_0));
    w.extend(sload(0x03, 8, 6, 0x00));
    w.extend(sload(0x03, 16, 6, 0x20));
    w.extend(sload(0x03, 24, 6, 0x40));
    w.extend(sload(0x02, 32, 6, 0x60));
    w.extend(sload(0x02, 36, 6, 0x80));
    w.extend(sload(0x02, 44, 40, 0x00));

    w.push(vop1(0x01, 1, CONST_0 + 1));
    w.push(vop1(0x01, 2, CONST_0 + 1));
    w.push(vop1(0x01, 3, CONST_0 + 2));
    w.push(vop1(0x01, 4, CONST_0));
    w.push(vop2(0x1A, 10, CONST_0 + 4, 0));

    w.extend(mimg_inst(0x27, 0xF, 3, 12, 1, 8, 44));

    w.extend(mimg_inst(0x2F, 0x2, 1, 16, 1, 16, 44));

    w.extend(mimg_inst(0x44, 0x1, 5, 20, 1, 24, 44));

    w.extend(mtbuf_load(0x0B, 71, 24, 10, 32));
    w.extend(mtbuf_load(0x0B, 69, 26, 10, 32));

    w.push(vop1(0x52, 28, vgpr(24)));
    w.push(vop1(0x53, 29, vgpr(25)));

    w.push(vop2(0x25, 12, vgpr(16), 12));
    w.push(vop2(0x25, 13, vgpr(20), 13));
    w.push(vop2(0x25, 14, vgpr(28), 14));
    w.push(vop2(0x25, 15, vgpr(29), 15));
    w.push(vop2(0x25, 15, vgpr(26), 15));
    w.extend(buffer_store_dwordx4(12, 10, 36));
    w.push(sopp(0x01, 0));

    let native = make_tex_cs(&w);
    let mut lowered = lower_native(&native, Vec::new()).expect("PR #638 compute ops lower");
    validate_dxil(&mut lowered.dxil);

    let mut wp = Vec::new();
    wp.push(sop1(0x03, 16, CONST_0));
    wp.push(vop1(0x01, 0, CONST_0));
    let l_hdr = wp.len();
    wp.push(vop2(0x25, 0, CONST_0 + 1, 0));
    wp.push(sop2(0x00, 16, 16, CONST_0 + 1));
    wp.push(sopc(0x0A, 16, 0));
    let br_back = wp.len();
    wp.push(sopp(0x05, (l_hdr as isize - (br_back as isize + 1)) as i16));
    wp.extend(exp_inst(0, 0x1, true, true, [0, 0, 0, 0]));
    wp.push(sopp(0x01, 0));
    let mut ps_low = lower_native(&ps_native(&wp, 4 << 1, 0), vec![sv_target(1, 9)])
        .expect("pixel shader loop lowers");
    validate_dxil(&mut ps_low.dxil);
}

#[test]
pub(in crate::ShaderIr::Emit::StructuralTests) fn pr757_fmac_accumulator_abs_and_neg_modifiers_lower_and_validate() {
    let _hw = HostWave::set(32);

    let build = |op: u32, abs: u32, neg: u32, opsel: u32| -> Lower::Lowered {
        let mut w = load_srv_uav();
        w.push(vop2(0x1A, 10, CONST_0 + 2, 0));
        w.extend(buffer_load_dword(1, 10, 8));
        w.extend(buffer_load_dword(2, 10, 8));
        w.extend(buffer_load_dword(3, 10, 8));
        w.extend(vop3_mod(op, 3, vgpr(1), vgpr(2), 0, abs, neg, opsel));
        w.extend(buffer_store_dword(3, 10, 12));
        w.push(sopp(0x01, 0));
        lower_native(&cs_native(&w, false, [32, 1, 1], 0), Vec::new()).expect("v_fmac/v_mac lowers")
    };

    for (name, op, opsel) in [
        ("v_fmac_f32", 0x12B, 0),
        ("v_mac_f32", 0x11F, 0),
        ("v_mac_legacy_f32", 0x106, 0),
        ("v_fmac_f16_lo", 0x136, 0),
        ("v_fmac_f16_hi", 0x136, 0b1000),
    ] {
        let mut plain = build(op, 0, 0, opsel);
        let mut abs_acc = build(op, 0b100, 0, opsel);
        let mut neg_acc = build(op, 0, 0b100, opsel);
        let mut abs_neg_acc = build(op, 0b100, 0b100, opsel);
        assert_ne!(
            plain.dxil, abs_acc.dxil,
            "{name}: VOP3 abs bit 2 must apply fabs to implicit accumulator"
        );
        assert_ne!(
            plain.dxil, neg_acc.dxil,
            "{name}: VOP3 neg bit 2 must apply fneg to implicit accumulator"
        );
        assert_ne!(
            abs_acc.dxil, abs_neg_acc.dxil,
            "{name}: VOP3 abs+neg bit 2 must apply both to implicit accumulator"
        );
        validate_dxil(&mut plain.dxil);
        validate_dxil(&mut abs_acc.dxil);
        validate_dxil(&mut neg_acc.dxil);
        validate_dxil(&mut abs_neg_acc.dxil);
    }
}
