use super::*;

pub(in crate::ShaderIr::Emit::Bitcode::Opt::Tests) struct LicmCbufGuard(pub(in crate::ShaderIr::Emit::Bitcode::Opt::Tests) Option<u32>);

impl LicmCbufGuard {
    pub(in crate::ShaderIr::Emit::Bitcode::Opt::Tests) fn set(level: u32) -> Self {
        Self(TEST_LICM_CBUF.replace(Some(level)))
    }
}

impl Drop for LicmCbufGuard {
    fn drop(&mut self) {
        TEST_LICM_CBUF.set(self.0);
    }
}

pub(in crate::ShaderIr::Emit::Bitcode::Opt::Tests) fn inst_id(v: V) -> u32 {
    match v {
        V::Inst(i) => i,
        _ => panic!("expected V::Inst, got {v:?}"),
    }
}

pub(in crate::ShaderIr::Emit::Bitcode::Opt::Tests) fn declare(
    m: &mut Module,
    name: &str,
    ret: Ty,
    params: Vec<Ty>,
    attr: Option<Attr>,
    body: bool,
) -> V {
    let fty = m.func_ty(ret, params);
    m.ptr(fty);
    m.function(name, fty, attr, body)
}

pub(in crate::ShaderIr::Emit::Bitcode::Opt::Tests) struct Kit {
    pub(in crate::ShaderIr::Emit::Bitcode::Opt::Tests) m: Module,
    pub(in crate::ShaderIr::Emit::Bitcode::Opt::Tests) b: usize,
    pub(in crate::ShaderIr::Emit::Bitcode::Opt::Tests) reads: V,
    pub(in crate::ShaderIr::Emit::Bitcode::Opt::Tests) writes: V,
}

pub(in crate::ShaderIr::Emit::Bitcode::Opt::Tests) fn kit() -> Kit {
    let mut m = Module::default();
    let void = m.void();
    let i32t = m.int(32);
    declare(&mut m, "main", void, vec![], None, true);
    let reads = declare(
        &mut m,
        "dx.op.rawBufferLoad.i32",
        i32t,
        vec![i32t, i32t],
        Some(Attr::ReadOnly),
        false,
    );
    let writes = declare(
        &mut m,
        "dx.op.rawBufferStore.i32",
        void,
        vec![i32t, i32t],
        Some(Attr::NoUnwind),
        false,
    );
    let b = m.new_block();
    Kit {
        m,
        b,
        reads,
        writes,
    }
}

#[test]
pub(in crate::ShaderIr::Emit::Bitcode::Opt::Tests) fn parse_licm_cbuf_handles_aliases_and_disable_tokens() {
    let os = OsStr::new;
    assert_eq!(parse_licm_cbuf(None, None), 1);
    for off in ["0", "off", "OFF", "false", "False", " 0 ", " off "] {
        assert_eq!(parse_licm_cbuf(Some(os(off)), None), 0, "SeriesEmu={off:?}");
        assert_eq!(
            parse_licm_cbuf(None, Some(os(off))),
            0,
            "SeriesEmu={off:?}"
        );
    }
    for on in ["1", "on", "ON", "true", "True", " 1 "] {
        assert_eq!(parse_licm_cbuf(Some(os(on)), None), 1, "SeriesEmu={on:?}");
        assert_eq!(
            parse_licm_cbuf(None, Some(os(on))),
            1,
            "SeriesEmu={on:?}"
        );
    }
    assert_eq!(parse_licm_cbuf(Some(os("2")), None), 2);

    assert_eq!(parse_licm_cbuf(Some(os("0")), Some(os("1"))), 0);
    assert_eq!(parse_licm_cbuf(Some(os("1")), Some(os("0"))), 1);
}

#[test]
pub(in crate::ShaderIr::Emit::Bitcode::Opt::Tests) fn licm_hoists_constant_index_cbuffer_load_and_extract_from_conditional_loop_branch() {
    let _guard = LicmCbufGuard::set(1);
    let mut k = kit();
    let (i32t, i1t) = (k.m.int(32), k.m.int(1));
    let cbuf_ret =
        k.m.named_struct("dx.types.CBufRet.i32", vec![i32t, i32t, i32t, i32t]);
    let heap = declare(
        &mut k.m,
        "dx.op.createHandleFromHeap",
        i32t,
        vec![i32t, i32t, i1t, i1t],
        Some(Attr::ReadNone),
        false,
    );
    let cb = declare(
        &mut k.m,
        "dx.op.cbufferLoadLegacy.i32",
        cbuf_ret,
        vec![i32t, i32t, i32t],
        Some(Attr::ReadOnly),
        false,
    );
    let (k0, k1, k3, k4, k59, k218) = (
        k.m.i32(0),
        k.m.i32(1),
        k.m.i32(3),
        k.m.i32(4),
        k.m.i32(59),
        k.m.i32(218),
    );
    let no = k.m.bool(false);
    let cond_val = k.m.call(k.b, k.reads, vec![k1, k0]);
    let handle = k.m.call(k.b, heap, vec![k218, k0, no, no]);

    let (head, guarded, latch, exit) = (
        k.m.new_block(),
        k.m.new_block(),
        k.m.new_block(),
        k.m.new_block(),
    );
    k.m.terminate(k.b, Term::Br(head));
    let idx = k.m.phi(head, i32t);
    let has = k.m.cmp(head, Pred::NE, cond_val, k0);
    k.m.terminate(head, Term::CondBr(has, guarded, latch));

    let const_row = k.m.call(guarded, cb, vec![k59, handle, k3]);
    let const_lane = k.m.extract(guarded, const_row, 0);

    let loop_row = k.m.call(guarded, cb, vec![k59, handle, idx]);
    let loop_lane = k.m.extract(guarded, loop_row, 0);

    let dyn_row = k.m.call(guarded, cb, vec![k59, handle, cond_val]);
    let dyn_lane = k.m.extract(guarded, dyn_row, 0);

    let s1 = k.m.bin(guarded, Bin::Add, const_lane, loop_lane);
    let s2 = k.m.bin(guarded, Bin::Add, s1, dyn_lane);
    k.m.call(guarded, k.writes, vec![idx, s2]);
    k.m.terminate(guarded, Term::Br(latch));

    let next = k.m.bin(latch, Bin::Add, idx, k1);
    let more = k.m.cmp(latch, Pred::IULT, next, k4);
    k.m.terminate(latch, Term::CondBr(more, head, exit));
    k.m.set_phi(idx, vec![(k0, k.b), (next, latch)]);
    k.m.terminate(exit, Term::Ret);

    k.m.optimise(LICM);

    let pre = &k.m.blocks[k.b].body;
    let pos_h = pre
        .iter()
        .position(|&id| id == inst_id(handle))
        .expect("handle in preheader");
    let pos_row = pre
        .iter()
        .position(|&id| id == inst_id(const_row))
        .expect("const row hoisted");
    let pos_ext = pre
        .iter()
        .position(|&id| id == inst_id(const_lane))
        .expect("extract hoisted");
    assert!(
        pos_h < pos_row && pos_row < pos_ext,
        "strict def-before-use order in preheader"
    );
    assert!(!k.m.blocks[guarded].body.contains(&inst_id(const_row)));
    assert!(!k.m.blocks[guarded].body.contains(&inst_id(const_lane)));

    for stay in [loop_row, loop_lane, dyn_row, dyn_lane] {
        assert!(
            k.m.blocks[guarded].body.contains(&inst_id(stay)),
            "dynamic-index cbufferLoadLegacy {stay:?} must stay in conditional block"
        );
        assert!(!pre.contains(&inst_id(stay)));
    }

    let bytes = k.m.write();
    assert!(!bytes.is_empty());
}

#[test]
pub(in crate::ShaderIr::Emit::Bitcode::Opt::Tests) fn licm_splits_conditional_preheader_and_updates_header_phis() {
    let _guard = LicmCbufGuard::set(1);
    let mut k = kit();
    let (i32t, i1t) = (k.m.int(32), k.m.int(1));
    let cbuf_ret =
        k.m.named_struct("dx.types.CBufRet.i32", vec![i32t, i32t, i32t, i32t]);
    let heap = declare(
        &mut k.m,
        "dx.op.createHandleFromHeap",
        i32t,
        vec![i32t, i32t, i1t, i1t],
        Some(Attr::ReadNone),
        false,
    );
    let cb = declare(
        &mut k.m,
        "dx.op.cbufferLoadLegacy.i32",
        cbuf_ret,
        vec![i32t, i32t, i32t],
        Some(Attr::ReadOnly),
        false,
    );
    let (k0, k1, k2, k4, k59, k218) = (
        k.m.i32(0),
        k.m.i32(1),
        k.m.i32(2),
        k.m.i32(4),
        k.m.i32(59),
        k.m.i32(218),
    );
    let no = k.m.bool(false);
    let cond_val = k.m.call(k.b, k.reads, vec![k1, k0]);
    let enter = k.m.cmp(k.b, Pred::NE, cond_val, k0);
    let handle = k.m.call(k.b, heap, vec![k218, k0, no, no]);

    let (head, guarded, latch, exit) = (
        k.m.new_block(),
        k.m.new_block(),
        k.m.new_block(),
        k.m.new_block(),
    );

    k.m.terminate(k.b, Term::CondBr(enter, head, exit));
    let idx = k.m.phi(head, i32t);
    let take = k.m.cmp(head, Pred::NE, idx, k0);
    k.m.terminate(head, Term::CondBr(take, guarded, latch));

    let row = k.m.call(guarded, cb, vec![k59, handle, k2]);
    let lane = k.m.extract(guarded, row, 1);
    k.m.call(guarded, k.writes, vec![idx, lane]);
    k.m.terminate(guarded, Term::Br(latch));

    let next = k.m.bin(latch, Bin::Add, idx, k1);
    let more = k.m.cmp(latch, Pred::IULT, next, k4);
    k.m.terminate(latch, Term::CondBr(more, head, exit));
    k.m.set_phi(idx, vec![(k0, k.b), (next, latch)]);
    k.m.terminate(exit, Term::Ret);

    k.m.optimise(LICM);

    let ph = match k.m.blocks[k.b].term {
        Some(Term::CondBr(_, t, f)) => {
            assert_eq!(f, exit);
            assert_ne!(
                t, head,
                "conditional entry edge must be split into a preheader"
            );
            t
        }
        other => panic!("unexpected entry terminator: {other:?}"),
    };
    assert!(matches!(k.m.blocks[ph].term, Some(Term::Br(t)) if t == head));
    let pos_row = k.m.blocks[ph]
        .body
        .iter()
        .position(|&id| id == inst_id(row))
        .expect("row hoisted to split preheader");
    let pos_ext = k.m.blocks[ph]
        .body
        .iter()
        .position(|&id| id == inst_id(lane))
        .expect("extract hoisted to split preheader");
    assert!(pos_row < pos_ext);
    assert!(!k.m.blocks[k.b].body.contains(&inst_id(row)));
    assert!(!k.m.blocks[guarded].body.contains(&inst_id(row)));
    if let Op::Phi(incoming) = &k.m.insts[inst_id(idx) as usize].op {
        assert!(
            incoming.contains(&(k0, ph)) && !incoming.contains(&(k0, k.b)),
            "header phi entry edge must be retargeted to split preheader"
        );
    } else {
        panic!("expected phi");
    }
    assert!(!k.m.write().is_empty());
}

#[test]
pub(in crate::ShaderIr::Emit::Bitcode::Opt::Tests) fn licm_respects_loop_defined_handle_discard_nested_loops_and_toggle() {
    {
        let _guard = LicmCbufGuard::set(1);
        let mut k = kit();
        let (i32t, i1t) = (k.m.int(32), k.m.int(1));
        let cbuf_ret =
            k.m.named_struct("dx.types.CBufRet.i32", vec![i32t, i32t, i32t, i32t]);
        let heap = declare(
            &mut k.m,
            "dx.op.createHandleFromHeap",
            i32t,
            vec![i32t, i32t, i1t, i1t],
            Some(Attr::ReadNone),
            false,
        );
        let cb = declare(
            &mut k.m,
            "dx.op.cbufferLoadLegacy.i32",
            cbuf_ret,
            vec![i32t, i32t, i32t],
            Some(Attr::ReadOnly),
            false,
        );
        let (k0, k1, k3, k4, k59, k218) = (
            k.m.i32(0),
            k.m.i32(1),
            k.m.i32(3),
            k.m.i32(4),
            k.m.i32(59),
            k.m.i32(218),
        );
        let no = k.m.bool(false);
        let slot = k.m.call(k.b, k.reads, vec![k0, k0]);

        let (head, guarded, latch, exit) = (
            k.m.new_block(),
            k.m.new_block(),
            k.m.new_block(),
            k.m.new_block(),
        );
        k.m.terminate(k.b, Term::Br(head));
        let idx = k.m.phi(head, i32t);
        let valid = k.m.cmp(head, Pred::NE, slot, k0);
        k.m.terminate(head, Term::CondBr(valid, guarded, latch));

        let loop_handle = k.m.call(guarded, heap, vec![k218, slot, no, no]);
        let row = k.m.call(guarded, cb, vec![k59, loop_handle, k3]);
        let lane = k.m.extract(guarded, row, 0);
        k.m.call(guarded, k.writes, vec![idx, lane]);
        k.m.terminate(guarded, Term::Br(latch));

        let next = k.m.bin(latch, Bin::Add, idx, k1);
        let more = k.m.cmp(latch, Pred::IULT, next, k4);
        k.m.terminate(latch, Term::CondBr(more, head, exit));
        k.m.set_phi(idx, vec![(k0, k.b), (next, latch)]);
        k.m.terminate(exit, Term::Ret);

        k.m.optimise(LICM);
        for v in [loop_handle, row, lane] {
            assert!(
                k.m.blocks[guarded].body.contains(&inst_id(v)),
                "loop-defined handle and its cbufferLoadLegacy must stay inside loop"
            );
            assert!(!k.m.blocks[k.b].body.contains(&inst_id(v)));
        }
        assert!(!k.m.write().is_empty());
    }

    {
        let _guard = LicmCbufGuard::set(0);
        let mut k = kit();
        let (i32t, i1t) = (k.m.int(32), k.m.int(1));
        let cbuf_ret =
            k.m.named_struct("dx.types.CBufRet.i32", vec![i32t, i32t, i32t, i32t]);
        let heap = declare(
            &mut k.m,
            "dx.op.createHandleFromHeap",
            i32t,
            vec![i32t, i32t, i1t, i1t],
            Some(Attr::ReadNone),
            false,
        );
        let cb = declare(
            &mut k.m,
            "dx.op.cbufferLoadLegacy.i32",
            cbuf_ret,
            vec![i32t, i32t, i32t],
            Some(Attr::ReadOnly),
            false,
        );
        let (k0, k1, k3, k4, k59, k218) = (
            k.m.i32(0),
            k.m.i32(1),
            k.m.i32(3),
            k.m.i32(4),
            k.m.i32(59),
            k.m.i32(218),
        );
        let no = k.m.bool(false);
        let cond_val = k.m.call(k.b, k.reads, vec![k1, k0]);
        let handle = k.m.call(k.b, heap, vec![k218, k0, no, no]);

        let (head, guarded, latch, exit) = (
            k.m.new_block(),
            k.m.new_block(),
            k.m.new_block(),
            k.m.new_block(),
        );
        k.m.terminate(k.b, Term::Br(head));
        let idx = k.m.phi(head, i32t);
        let has = k.m.cmp(head, Pred::NE, cond_val, k0);
        k.m.terminate(head, Term::CondBr(has, guarded, latch));
        let row = k.m.call(guarded, cb, vec![k59, handle, k3]);
        let lane = k.m.extract(guarded, row, 0);
        k.m.call(guarded, k.writes, vec![idx, lane]);
        k.m.terminate(guarded, Term::Br(latch));
        let next = k.m.bin(latch, Bin::Add, idx, k1);
        let more = k.m.cmp(latch, Pred::IULT, next, k4);
        k.m.terminate(latch, Term::CondBr(more, head, exit));
        k.m.set_phi(idx, vec![(k0, k.b), (next, latch)]);
        k.m.terminate(exit, Term::Ret);

        k.m.optimise(LICM);
        assert!(k.m.blocks[guarded].body.contains(&inst_id(row)));
        assert!(k.m.blocks[guarded].body.contains(&inst_id(lane)));
        assert!(!k.m.blocks[k.b].body.contains(&inst_id(row)));
    }

    {
        let _guard = LicmCbufGuard::set(1);
        let mut k = kit();
        let (i32t, i1t) = (k.m.int(32), k.m.int(1));
        let cbuf_ret =
            k.m.named_struct("dx.types.CBufRet.i32", vec![i32t, i32t, i32t, i32t]);
        let heap = declare(
            &mut k.m,
            "dx.op.createHandleFromHeap",
            i32t,
            vec![i32t, i32t, i1t, i1t],
            Some(Attr::ReadNone),
            false,
        );
        let cb = declare(
            &mut k.m,
            "dx.op.cbufferLoadLegacy.i32",
            cbuf_ret,
            vec![i32t, i32t, i32t],
            Some(Attr::ReadOnly),
            false,
        );
        let (k0, k1, k4, k59, k218) = (
            k.m.i32(0),
            k.m.i32(1),
            k.m.i32(4),
            k.m.i32(59),
            k.m.i32(218),
        );
        let no = k.m.bool(false);
        let handle = k.m.call(k.b, heap, vec![k218, k0, no, no]);

        let (outer_h, inner_h, inner_g, inner_l, outer_l, exit) = (
            k.m.new_block(),
            k.m.new_block(),
            k.m.new_block(),
            k.m.new_block(),
            k.m.new_block(),
            k.m.new_block(),
        );
        k.m.terminate(k.b, Term::Br(outer_h));
        let oi = k.m.phi(outer_h, i32t);
        k.m.terminate(outer_h, Term::Br(inner_h));
        let ii = k.m.phi(inner_h, i32t);
        let cond = k.m.cmp(inner_h, Pred::NE, ii, k0);
        k.m.terminate(inner_h, Term::CondBr(cond, inner_g, inner_l));
        let row = k.m.call(inner_g, cb, vec![k59, handle, k1]);
        let lane = k.m.extract(inner_g, row, 2);
        k.m.call(inner_g, k.writes, vec![ii, lane]);
        k.m.terminate(inner_g, Term::Br(inner_l));
        let next_i = k.m.bin(inner_l, Bin::Add, ii, k1);
        let more_i = k.m.cmp(inner_l, Pred::IULT, next_i, k4);
        k.m.terminate(inner_l, Term::CondBr(more_i, inner_h, outer_l));
        let next_o = k.m.bin(outer_l, Bin::Add, oi, k1);
        let more_o = k.m.cmp(outer_l, Pred::IULT, next_o, k4);
        k.m.terminate(outer_l, Term::CondBr(more_o, outer_h, exit));
        k.m.set_phi(oi, vec![(k0, k.b), (next_o, outer_l)]);
        k.m.set_phi(ii, vec![(k0, outer_h), (next_i, inner_l)]);
        k.m.terminate(exit, Term::Ret);

        k.m.optimise(LICM);
        assert!(k.m.blocks[k.b].body.contains(&inst_id(row)));
        assert!(k.m.blocks[k.b].body.contains(&inst_id(lane)));
        assert!(!k.m.blocks[inner_g].body.contains(&inst_id(row)));
        assert!(!k.m.write().is_empty());
    }

    {
        let _guard = LicmCbufGuard::set(1);
        let mut k = kit();
        let (void, i32t, i1t) = (k.m.void(), k.m.int(32), k.m.int(1));
        let discard = declare(
            &mut k.m,
            "dx.op.discard",
            void,
            vec![i32t, i1t],
            Some(Attr::NoUnwind),
            false,
        );
        let heap = declare(
            &mut k.m,
            "dx.op.createHandleFromHeap",
            i32t,
            vec![i32t, i32t, i1t, i1t],
            Some(Attr::ReadNone),
            false,
        );
        let (k0, k1, k4, k82, k218) = (
            k.m.i32(0),
            k.m.i32(1),
            k.m.i32(4),
            k.m.i32(82),
            k.m.i32(218),
        );
        let no = k.m.bool(false);
        let slot = k.m.call(k.b, k.reads, vec![k0, k0]);
        let kill = k.m.cmp(k.b, Pred::EQ, slot, k0);

        let (head, exit) = (k.m.new_block(), k.m.new_block());
        k.m.terminate(k.b, Term::Br(head));
        let idx = k.m.phi(head, i32t);
        let before_discard = k.m.call(head, heap, vec![k218, k0, no, no]);
        k.m.call(head, discard, vec![k82, kill]);
        let after_discard = k.m.call(head, heap, vec![k218, slot, no, no]);
        let sum = k.m.bin(head, Bin::Add, before_discard, after_discard);
        k.m.call(head, k.writes, vec![idx, sum]);
        let next = k.m.bin(head, Bin::Add, idx, k1);
        let more = k.m.cmp(head, Pred::IULT, next, k4);
        k.m.terminate(head, Term::CondBr(more, head, exit));
        k.m.set_phi(idx, vec![(k0, k.b), (next, head)]);
        k.m.terminate(exit, Term::Ret);

        k.m.optimise(LICM);
        assert!(
            k.m.blocks[k.b].body.contains(&inst_id(before_discard)),
            "handle before discard in header is guaranteed and hoists"
        );
        assert!(
            k.m.blocks[head].body.contains(&inst_id(after_discard)),
            "handle after discard in header must not hoist speculatively"
        );
        assert!(!k.m.write().is_empty());
    }
}
