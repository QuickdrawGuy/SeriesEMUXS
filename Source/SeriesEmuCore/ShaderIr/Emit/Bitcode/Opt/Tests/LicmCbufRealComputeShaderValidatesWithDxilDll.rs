use super::*;

#[test]
pub(in crate::ShaderIr::Emit::Bitcode::Opt::Tests) fn bounded_and_float_k_exact_semantics() {
    let mut k = kit();
    let (i32t, i64t, f32t) = (k.m.int(32), k.m.int(64), k.m.float());
    let unary = declare(
        &mut k.m,
        "dx.op.unary.f32",
        f32t,
        vec![i32t, f32t],
        Some(Attr::ReadNone),
        false,
    );
    let binary = declare(
        &mut k.m,
        "dx.op.binary.f32",
        f32t,
        vec![i32t, f32t, f32t],
        Some(Attr::ReadNone),
        false,
    );

    let k2_f = k.m.f32(2.0f32.to_bits());
    let k2_i = k.m.i32(2.0f32.to_bits());
    let k2_bc = k.m.cast(k.b, Cast::Bitcast, k2_i, f32t);
    let neg0 = k.m.f32(0x8000_0000);
    let neg2 = k.m.bin(k.b, Bin::Sub, neg0, k2_bc);
    let k6 = k.m.i32(6);
    let abs_neg2 = k.m.call(k.b, unary, vec![k6, neg2]);
    assert_eq!(k.m.float_k(k2_f), Some(2.0));
    assert_eq!(k.m.float_k(k2_bc), Some(2.0));
    assert_eq!(k.m.float_k(neg2), Some(-2.0));
    assert_eq!(k.m.float_k(abs_neg2), Some(2.0));

    let k0 = k.m.i32(0);
    let dyn_i = k.m.call(k.b, k.reads, vec![k0, k0]);
    let dyn_f = k.m.cast(k.b, Cast::Bitcast, dyn_i, f32t);
    let u32_f = k.m.cast(k.b, Cast::UiToFp, dyn_i, f32t);
    let dyn_i64 = k.m.cast(k.b, Cast::ZExt, dyn_i, i64t);
    let u64_f = k.m.cast(k.b, Cast::UiToFp, dyn_i64, f32t);
    let u64_sq = k.m.bin(k.b, Bin::Mul, u64_f, u64_f);
    assert_eq!(k.m.bounded(dyn_f, 12), None);
    assert_eq!(k.m.bounded(u32_f, 12), Some(32.0));
    assert_eq!(k.m.bounded(u64_f, 12), Some(64.0));
    assert_eq!(
        k.m.bounded(u64_sq, 12),
        None,
        "2^64 * 2^64 can overflow f32"
    );

    let k7 = k.m.i32(7);
    let sat = k.m.call(k.b, unary, vec![k7, dyn_f]);
    assert_eq!(k.m.bounded(sat, 12), Some(0.0));

    let k13 = k.m.i32(13);
    let sin_dyn = k.m.call(k.b, unary, vec![k13, dyn_f]);
    let sin_sat = k.m.call(k.b, unary, vec![k13, sat]);
    assert_eq!(k.m.bounded(sin_dyn, 12), None);
    assert_eq!(k.m.bounded(sin_sat, 12), Some(0.0));

    let k28 = k.m.i32(28);
    let tiny = k.m.f32(0.001f32.to_bits());
    let rounded = k.m.call(k.b, unary, vec![k28, tiny]);
    assert!(
        k.m.bounded(rounded, 12).is_some_and(|b| b >= 0.0),
        "ceil(0.001) == 1.0 must have log2 bound >= 0.0"
    );

    let (k35, k36) = (k.m.i32(35), k.m.i32(36));
    let lo = k.m.f32((-5.0f32).to_bits());
    let hi = k.m.f32(10.0f32.to_bits());
    let clamped_lo = k.m.call(k.b, binary, vec![k35, dyn_f, lo]);
    let clamped = k.m.call(k.b, binary, vec![k36, clamped_lo, hi]);
    assert_eq!(k.m.bounded(clamped_lo, 12), None);
    assert_eq!(k.m.bounded(clamped, 12), Some(4.0));

    let inf = k.m.f32(f32::INFINITY.to_bits());
    let nan = k.m.f32(f32::NAN.to_bits());
    assert_eq!(k.m.bounded(inf, 12), None);
    assert_eq!(k.m.bounded(nan, 12), None);
}

#[test]
pub(in crate::ShaderIr::Emit::Bitcode::Opt::Tests) fn licm_cbuf_real_compute_shader_validates_with_dxil_dll() {
    let _guard = LicmCbufGuard::set(1);
    let mut s = Shader::new(false);
    s.threads = Some([32, 1, 1]);
    let entry = s.entry;
    let cbv = s.root_cbv_handle(0);
    let uav = s.root_uav_handle(1);
    let i32t = s.t.i32;
    let void = s.t.void;
    let cbuf_ret = s.t.cbuf_ret;

    let (k0, k1, k2, k4) = (s.m.i32(0), s.m.i32(1), s.m.i32(2), s.m.i32(4));
    let tid = s.op(
        entry,
        "flattenedThreadIdInGroup.i32",
        Attr::ReadNone,
        i32t,
        96,
        &[],
    );
    let byte_off = s.m.bin(entry, Bin::Shl, tid, k2);
    let nz = s.m.cmp(entry, Pred::NE, tid, k0);

    let (head, guarded, latch, exit) = (
        s.m.new_block(),
        s.m.new_block(),
        s.m.new_block(),
        s.m.new_block(),
    );
    s.m.terminate(entry, Term::Br(head));
    let idx = s.m.phi(head, i32t);
    let acc = s.m.phi(head, i32t);
    s.m.terminate(head, Term::CondBr(nz, guarded, latch));

    let row = s.op(
        guarded,
        "cbufferLoadLegacy.i32",
        Attr::ReadOnly,
        cbuf_ret,
        59,
        &[cbv, k2],
    );
    let lane = s.m.extract(guarded, row, 1);
    let acc_g = s.m.bin(guarded, Bin::Add, acc, lane);
    s.m.terminate(guarded, Term::Br(latch));

    let acc_next = s.m.phi(latch, i32t);
    s.m.set_phi(acc_next, vec![(acc, head), (acc_g, guarded)]);
    let next = s.m.bin(latch, Bin::Add, idx, k1);
    let more = s.m.cmp(latch, Pred::IULT, next, k4);
    s.m.terminate(latch, Term::CondBr(more, head, exit));
    s.m.set_phi(idx, vec![(k0, entry), (next, latch)]);
    s.m.set_phi(acc, vec![(k0, entry), (acc_next, latch)]);

    let undef = s.m.undef(i32t);
    let mask = s.m.i8(1);
    let align = s.m.i32(4);
    s.op(
        exit,
        "rawBufferStore.i32",
        Attr::NoUnwind,
        void,
        140,
        &[
            uav, byte_off, undef, acc_next, undef, undef, undef, mask, align,
        ],
    );
    s.m.terminate(exit, Term::Ret);

    s.m.optimise(MODULE);
    let pos_cbv = s.m.blocks[entry]
        .body
        .iter()
        .position(|&id| id == inst_id(cbv))
        .expect("cbv handle in entry");
    let pos_row = s.m.blocks[entry]
        .body
        .iter()
        .position(|&id| id == inst_id(row))
        .expect("constant-index cbufferLoadLegacy hoisted to entry");
    let pos_lane = s.m.blocks[entry]
        .body
        .iter()
        .position(|&id| id == inst_id(lane))
        .expect("extractvalue hoisted to entry");
    assert!(pos_cbv < pos_row && pos_row < pos_lane);
    assert!(!s.m.blocks[guarded].body.contains(&inst_id(row)));

    let mut dxil = s.finish();
    match Validator::load(Validator::default_path().as_deref()) {
        Ok(mut v) => v
            .validate(&mut dxil)
            .expect("dxil.dll accepts LICM-hoisted shader"),
        Err(e) => eprintln!("no dxil.dll ({e}): skipped validation"),
    }
}
