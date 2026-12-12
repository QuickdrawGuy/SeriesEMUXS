use super::*;

#[inline(always)]
pub(in crate::Codecs::BcPack::Fast) fn bc7_pack(ep: &Bc7Ep, ix: &Bc7Ix, meta: &Ctrl7Meta, out: &mut [u8]) {
    let subsets = usize::from(meta.subsets);
    let mut w = Bits {
        lo: u64::from(meta.header_bits),
        hi: 0,
        at: u32::from(meta.header_len),
    };
    for &ch_u8 in &meta.order {
        let ch = usize::from(ch_u8);
        let p = u32::from(meta.prec[ch]);
        if p == 0 {
            continue;
        }
        let drop = u32::from(ch == 0 && meta.has_pbits);
        let shift = 16 - p + drop;
        let n = p - drop;
        let col = 2 * ch;
        for row in 0..subsets {
            w.put_unmasked(u64::from(ep.rows[row][col] >> shift), n);
            w.put_unmasked(u64::from(ep.rows[row][col + 1] >> shift), n);
        }
    }
    if meta.mode == 1 {
        let sh0 = 16 - u32::from(meta.prec[0]);
        for row in 0..subsets {
            w.put_unmasked(u64::from((ep.rows[row][0] >> sh0) & 1), 1);
        }
    } else if meta.has_pbits {
        let sh0 = 16 - u32::from(meta.prec[0]);
        for row in 0..subsets {
            w.put_unmasked(u64::from((ep.rows[row][0] >> sh0) & 1), 1);
            w.put_unmasked(u64::from((ep.rows[row][1] >> sh0) & 1), 1);
        }
    }
    let anchor_mask = meta.anchor_mask;
    match meta.mode {
        4 => {
            bc7_pack_indices(&mut w, &ix.ix[1], u32::from(ix.bits[1]), anchor_mask);
            bc7_pack_indices(&mut w, &ix.ix[0], u32::from(ix.bits[0]), anchor_mask);
        }
        5 => {
            bc7_pack_indices(&mut w, &ix.ix[0], u32::from(ix.bits[0]), anchor_mask);
            bc7_pack_indices(&mut w, &ix.ix[1], u32::from(ix.bits[1]), anchor_mask);
        }
        _ => {
            bc7_pack_indices(&mut w, &ix.ix[0], u32::from(ix.bits[0]), anchor_mask);
        }
    }
    w.write_to(out);
}

pub(in crate::Codecs::BcPack::Fast) const BC6_BITS: [[u8; 4]; 15] = [
    [0; 4],
    [10, 5, 5, 5],
    [7, 6, 6, 6],
    [11, 5, 4, 4],
    [11, 4, 5, 4],
    [11, 4, 4, 5],
    [9, 5, 5, 5],
    [8, 6, 5, 5],
    [8, 5, 6, 5],
    [8, 5, 5, 6],
    [6, 6, 6, 6],
    [10, 10, 10, 10],
    [11, 9, 9, 9],
    [12, 8, 8, 8],
    [16, 4, 4, 4],
];

pub(in crate::Codecs::BcPack::Fast) const BC6_CODE: [(u64, u32); 15] = [
    (0, 0),
    (0, 2),
    (1, 2),
    (2, 5),
    (6, 5),
    (10, 5),
    (14, 5),
    (18, 5),
    (22, 5),
    (26, 5),
    (30, 5),
    (3, 5),
    (7, 5),
    (11, 5),
    (15, 5),
];

#[derive(Clone, Copy)]
pub(in crate::Codecs::BcPack::Fast) struct Run {
    pub(in crate::Codecs::BcPack::Fast) ch: u8,
    pub(in crate::Codecs::BcPack::Fast) ep: u8,
    pub(in crate::Codecs::BcPack::Fast) first: u8,
    pub(in crate::Codecs::BcPack::Fast) len: u8,
}

pub(in crate::Codecs::BcPack::Fast) const fn r(ch: u8, ep: u8, first: u8, len: u8) -> Run {
    Run { ch, ep, first, len }
}

pub(in crate::Codecs::BcPack::Fast) const R: u8 = 0;

pub(in crate::Codecs::BcPack::Fast) const G: u8 = 1;

pub(in crate::Codecs::BcPack::Fast) const B: u8 = 2;

pub(in crate::Codecs::BcPack::Fast) const D: Run = r(3, 0, 0, 5);

#[rustfmt::skip]
pub(in crate::Codecs::BcPack::Fast) const BC6_LAYOUT: [&[Run]; 15] = [
    &[],
    &[
        r(G, 2, 4, 1), r(B, 2, 4, 1), r(B, 3, 4, 1), r(R, 0, 0, 10), r(G, 0, 0, 10), r(B, 0, 0, 10),
        r(R, 1, 0, 5), r(G, 3, 4, 1), r(G, 2, 0, 4), r(G, 1, 0, 5), r(B, 3, 0, 1), r(G, 3, 0, 4),
        r(B, 1, 0, 5), r(B, 3, 1, 1), r(B, 2, 0, 4), r(R, 2, 0, 5), r(B, 3, 2, 1), r(R, 3, 0, 5),
        r(B, 3, 3, 1), D,
    ],
    &[
        r(G, 2, 5, 1), r(G, 3, 4, 1), r(G, 3, 5, 1), r(R, 0, 0, 7), r(B, 3, 0, 1), r(B, 3, 1, 1),
        r(B, 2, 4, 1), r(G, 0, 0, 7), r(B, 2, 5, 1), r(B, 3, 2, 1), r(G, 2, 4, 1), r(B, 0, 0, 7),
        r(B, 3, 3, 1), r(B, 3, 5, 1), r(B, 3, 4, 1), r(R, 1, 0, 6), r(G, 2, 0, 4), r(G, 1, 0, 6),
        r(G, 3, 0, 4), r(B, 1, 0, 6), r(B, 2, 0, 4), r(R, 2, 0, 6), r(R, 3, 0, 6), D,
    ],
    &[
        r(R, 0, 0, 10), r(G, 0, 0, 10), r(B, 0, 0, 10), r(R, 1, 0, 5), r(R, 0, 10, 1), r(G, 2, 0, 4),
        r(G, 1, 0, 4), r(G, 0, 10, 1), r(B, 3, 0, 1), r(G, 3, 0, 4), r(B, 1, 0, 4), r(B, 0, 10, 1),
        r(B, 3, 1, 1), r(B, 2, 0, 4), r(R, 2, 0, 5), r(B, 3, 2, 1), r(R, 3, 0, 5), r(B, 3, 3, 1), D,
    ],
    &[
        r(R, 0, 0, 10), r(G, 0, 0, 10), r(B, 0, 0, 10), r(R, 1, 0, 4), r(R, 0, 10, 1), r(G, 3, 4, 1),
        r(G, 2, 0, 4), r(G, 1, 0, 5), r(G, 0, 10, 1), r(G, 3, 0, 4), r(B, 1, 0, 4), r(B, 0, 10, 1),
        r(B, 3, 1, 1), r(B, 2, 0, 4), r(R, 2, 0, 4), r(B, 3, 0, 1), r(B, 3, 2, 1), r(R, 3, 0, 4),
        r(G, 2, 4, 1), r(B, 3, 3, 1), D,
    ],
    &[
        r(R, 0, 0, 10), r(G, 0, 0, 10), r(B, 0, 0, 10), r(R, 1, 0, 4), r(R, 0, 10, 1), r(B, 2, 4, 1),
        r(G, 2, 0, 4), r(G, 1, 0, 4), r(G, 0, 10, 1), r(B, 3, 0, 1), r(G, 3, 0, 4), r(B, 1, 0, 5),
        r(B, 0, 10, 1), r(B, 2, 0, 4), r(R, 2, 0, 4), r(B, 3, 1, 1), r(B, 3, 2, 1), r(R, 3, 0, 4),
        r(B, 3, 4, 1), r(B, 3, 3, 1), D,
    ],
    &[
        r(R, 0, 0, 9), r(B, 2, 4, 1), r(G, 0, 0, 9), r(G, 2, 4, 1), r(B, 0, 0, 9), r(B, 3, 4, 1),
        r(R, 1, 0, 5), r(G, 3, 4, 1), r(G, 2, 0, 4), r(G, 1, 0, 5), r(B, 3, 0, 1), r(G, 3, 0, 4),
        r(B, 1, 0, 5), r(B, 3, 1, 1), r(B, 2, 0, 4), r(R, 2, 0, 5), r(B, 3, 2, 1), r(R, 3, 0, 5),
        r(B, 3, 3, 1), D,
    ],
    &[
        r(R, 0, 0, 8), r(G, 3, 4, 1), r(B, 2, 4, 1), r(G, 0, 0, 8), r(B, 3, 2, 1), r(G, 2, 4, 1),
        r(B, 0, 0, 8), r(B, 3, 3, 1), r(B, 3, 4, 1), r(R, 1, 0, 6), r(G, 2, 0, 4), r(G, 1, 0, 5),
        r(B, 3, 0, 1), r(G, 3, 0, 4), r(B, 1, 0, 5), r(B, 3, 1, 1), r(B, 2, 0, 4), r(R, 2, 0, 6),
        r(R, 3, 0, 6), D,
    ],
    &[
        r(R, 0, 0, 8), r(B, 3, 0, 1), r(B, 2, 4, 1), r(G, 0, 0, 8), r(G, 2, 5, 1), r(G, 2, 4, 1),
        r(B, 0, 0, 8), r(G, 3, 5, 1), r(B, 3, 4, 1), r(R, 1, 0, 5), r(G, 3, 4, 1), r(G, 2, 0, 4),
        r(G, 1, 0, 6), r(G, 3, 0, 4), r(B, 1, 0, 5), r(B, 3, 1, 1), r(B, 2, 0, 4), r(R, 2, 0, 5),
        r(B, 3, 2, 1), r(R, 3, 0, 5), r(B, 3, 3, 1), D,
    ],
    &[
        r(R, 0, 0, 8), r(B, 3, 1, 1), r(B, 2, 4, 1), r(G, 0, 0, 8), r(B, 2, 5, 1), r(G, 2, 4, 1),
        r(B, 0, 0, 8), r(B, 3, 5, 1), r(B, 3, 4, 1), r(R, 1, 0, 5), r(G, 3, 4, 1), r(G, 2, 0, 4),
        r(G, 1, 0, 5), r(B, 3, 0, 1), r(G, 3, 0, 4), r(B, 1, 0, 6), r(B, 2, 0, 4), r(R, 2, 0, 5),
        r(B, 3, 2, 1), r(R, 3, 0, 5), r(B, 3, 3, 1), D,
    ],
    &[
        r(R, 0, 0, 6), r(G, 3, 4, 1), r(B, 3, 0, 1), r(B, 3, 1, 1), r(B, 2, 4, 1), r(G, 0, 0, 6),
        r(G, 2, 5, 1), r(B, 2, 5, 1), r(B, 3, 2, 1), r(G, 2, 4, 1), r(B, 0, 0, 6), r(G, 3, 5, 1),
        r(B, 3, 3, 1), r(B, 3, 5, 1), r(B, 3, 4, 1), r(R, 1, 0, 6), r(G, 2, 0, 4), r(G, 1, 0, 6),
        r(G, 3, 0, 4), r(B, 1, 0, 6), r(B, 2, 0, 4), r(R, 2, 0, 6), r(R, 3, 0, 6), D,
    ],
    &[r(R, 0, 0, 10), r(G, 0, 0, 10), r(B, 0, 0, 10), r(R, 1, 0, 10), r(G, 1, 0, 10), r(B, 1, 0, 10)],
    &[
        r(R, 0, 0, 10), r(G, 0, 0, 10), r(B, 0, 0, 10), r(R, 1, 0, 9), r(R, 0, 10, 1), r(G, 1, 0, 9),
        r(G, 0, 10, 1), r(B, 1, 0, 9), r(B, 0, 10, 1),
    ],
    &[
        r(R, 0, 0, 10), r(G, 0, 0, 10), r(B, 0, 0, 10), r(R, 1, 0, 8), r(R, 0, 10, 2), r(G, 1, 0, 8),
        r(G, 0, 10, 2), r(B, 1, 0, 8), r(B, 0, 10, 2),
    ],
    &[
        r(R, 0, 0, 10), r(G, 0, 0, 10), r(B, 0, 0, 10), r(R, 1, 0, 4), r(R, 0, 10, 6), r(G, 1, 0, 4),
        r(G, 0, 10, 6), r(B, 1, 0, 4), r(B, 0, 10, 6),
    ],
];

#[inline(always)]
pub(in crate::Codecs::BcPack::Fast) const fn bc6_index_bits(mode: u8) -> u8 {
    match mode {
        1..=10 => 3,
        11..=14 => 4,
        _ => 0,
    }
}

#[inline(never)]
pub(in crate::Codecs::BcPack::Fast) fn decode_bc6(src: &[u8], dst: &mut [u8], t: &Tables) -> Result<(), Error> {
    BC6_HISTORY.with_borrow_mut(|history| {
        let history: &mut [(Bc6Ep, Bc6Ix); HISTORY] = history;
        decode_bc6_with(src, dst, t, history)
    })
}

#[inline(always)]
pub(in crate::Codecs::BcPack::Fast) fn reconstruct_bc6_strip(
    recs: &[[u8; 32]],
    out_strip: &mut [u8],
    block_base: usize,
    history: &mut [(Bc6Ep, Bc6Ix); HISTORY],
    t: &Tables,
) -> Result<(), Error> {
    let zero = (
        Bc6Ep::default(),
        Bc6Ix {
            mode: 11,
            ix: [0; 16],
        },
    );
    let dict = &t.bc6;
    let z = |v: u16| (v >> 1) ^ (v & 1).wrapping_neg();
    for (k, (s, block)) in recs.iter().zip(out_strip.chunks_exact_mut(16)).enumerate() {
        let i = block_base + k;
        let (ep_ref, ix_ref) = references_paired(s);
        let mode = s[30].wrapping_add(1);
        if !(1..=14).contains(&mode) {
            return Err(Error("BC6H mode out of range"));
        }
        let two = mode < 11;
        let shift = BC6_BITS[usize::from(mode)].map(|b| 16 - u32::from(b));
        let e0 = [wide(s[4], s[5]), wide(s[6], s[7]), wide(s[8], s[9])].map(z);
        let e1 = [wide(s[10], s[11]), wide(s[12], s[13]), wide(s[14], s[15])].map(z);
        let r = &pick(i, ep_ref, history, dict, &zero).0;
        let mut ep = Bc6Ep::default();
        let m0 = 0xffffu16 << shift[0];
        let m1 = [
            0xffffu16 << shift[1],
            0xffffu16 << shift[2],
            0xffffu16 << shift[3],
        ];
        for c in 0..3 {
            ep.e[0][c] = r.e[0][c].wrapping_add(e0[c] << shift[0]) & m0;
            ep.e[1][c] = r.e[1][c].wrapping_add(e1[c] << shift[1 + c]) & m1[c];
        }
        if two {
            let e2 = [
                z(u16::from(s[16])),
                z(u16::from(s[18])),
                z(u16::from(s[20])),
            ];
            let e3 = [
                z(u16::from(s[17])),
                z(u16::from(s[19])),
                z(u16::from(s[21])),
            ];
            for c in 0..3 {
                ep.e[2][c] = r.e[2][c].wrapping_add(e2[c] << shift[1 + c]) & m1[c];
                ep.e[3][c] = r.e[3][c].wrapping_add(e3[c] << shift[1 + c]) & m1[c];
            }
        } else {
            for c in 0..3 {
                ep.e[2][c] = (ep.e[0][c] >> shift[0]) << shift[1];
            }
            ep.e[3] = ep.e[1];
        }

        let rx = &pick(i, ix_ref, history, dict, &zero).1;
        let bits = bc6_index_bits(mode);
        let mut ix = Bc6Ix { mode, ix: [0; 16] };
        decode_index_set(
            [s[22], s[23], s[24], s[25], s[26], s[27], s[28], s[29]],
            bits,
            &rx.ix,
            bc6_index_bits(rx.mode),
            &mut ix.ix,
        );
        history[i & (HISTORY - 1)] = (ep, ix);

        let f = [
            [
                u64::from((ep.e[0][0] ^ 0x8000) >> shift[0]),
                u64::from((ep.e[0][1] ^ 0x8000) >> shift[0]),
                u64::from((ep.e[0][2] ^ 0x8000) >> shift[0]),
            ],
            [
                u64::from((ep.e[1][0] ^ 0x8000) >> shift[1]),
                u64::from((ep.e[1][1] ^ 0x8000) >> shift[2]),
                u64::from((ep.e[1][2] ^ 0x8000) >> shift[3]),
            ],
            [
                u64::from((ep.e[2][0] ^ 0x8000) >> shift[1]),
                u64::from((ep.e[2][1] ^ 0x8000) >> shift[2]),
                u64::from((ep.e[2][2] ^ 0x8000) >> shift[3]),
            ],
            [
                u64::from((ep.e[3][0] ^ 0x8000) >> shift[1]),
                u64::from((ep.e[3][1] ^ 0x8000) >> shift[2]),
                u64::from((ep.e[3][2] ^ 0x8000) >> shift[3]),
            ],
        ];
        let (code, code_len) = BC6_CODE[usize::from(mode)];
        let mut w = Bits {
            lo: code,
            hi: 0,
            at: code_len,
        };
        let part = s[31] & 31;
        for run in BC6_LAYOUT[usize::from(mode)] {
            if run.ch == 3 {
                w.put_unmasked(u64::from(part), 5);
            } else {
                w.put(
                    f[usize::from(run.ep)][usize::from(run.ch)] >> run.first,
                    u32::from(run.len),
                );
            }
        }

        let anchor_mask = if two {
            1u16 | (1u16 << ANCHOR2[usize::from(part)])
        } else {
            1u16
        };
        let bias = 1u16 << (bits - 1);
        let bits_u32 = u32::from(bits);
        let mut hi = w.hi;
        let mut sh = w.at - 64;
        for p in 0..16usize {
            let n = bits_u32 - u32::from((anchor_mask >> p) & 1);
            let v = u64::from((ix.ix[p] as u16).wrapping_add(bias)) & ((1u64 << n) - 1);
            hi |= v << sh;
            sh += n;
        }
        w.hi = hi;
        w.write_to(block);
    }
    Ok(())
}

#[inline(always)]
pub(in crate::Codecs::BcPack::Fast) fn decode_bc6_with(
    src: &[u8],
    dst: &mut [u8],
    t: &Tables,
    history: &mut [(Bc6Ep, Bc6Ix); HISTORY],
) -> Result<(), Error> {
    let mut lanes = [Lane::new(dst.len() / 16 * 2); 16];
    let mut src_pos = 0usize;
    let mut strip_buf = [[0u8; 32]; STRIP];
    let mut block_base = 0usize;

    for out_strip in dst.chunks_mut(STRIP * 16) {
        let n = out_strip.len() / 16;
        let recs = &mut strip_buf[..n];
        lanes_strip::<16, 2, 32>(t, &BC6_WIDTHS, &mut lanes, src, &mut src_pos, recs)?;
        reconstruct_bc6_strip(recs, out_strip, block_base, history, t)?;
        block_base += n;
    }
    Ok(())
}

pub(in crate::Codecs::BcPack::Fast) const PIPE_SLOTS: usize = 4;

pub(in crate::Codecs::BcPack::Fast) struct StripPipe<const STRIDE: usize> {
    pub(in crate::Codecs::BcPack::Fast) slots: [std::sync::Mutex<Box<[[u8; STRIDE]; STRIP]>>; PIPE_SLOTS],
    pub(in crate::Codecs::BcPack::Fast) lens: [std::sync::atomic::AtomicUsize; PIPE_SLOTS],
    pub(in crate::Codecs::BcPack::Fast) produced: std::sync::atomic::AtomicUsize,
    pub(in crate::Codecs::BcPack::Fast) consumed: std::sync::atomic::AtomicUsize,
    pub(in crate::Codecs::BcPack::Fast) producer_done: std::sync::atomic::AtomicBool,
    pub(in crate::Codecs::BcPack::Fast) consumer_abort: std::sync::atomic::AtomicBool,
    pub(in crate::Codecs::BcPack::Fast) consumer_err: std::sync::Mutex<Option<Error>>,
    pub(in crate::Codecs::BcPack::Fast) stage_b_done: (std::sync::Mutex<bool>, std::sync::Condvar),
}

impl<const STRIDE: usize> StripPipe<STRIDE> {
    pub(in crate::Codecs::BcPack::Fast) fn new() -> Self {
        Self {
            slots: std::array::from_fn(|_| {
                let boxed: Box<[[u8; STRIDE]; STRIP]> =
                    match vec![[0u8; STRIDE]; STRIP].into_boxed_slice().try_into() {
                        Ok(b) => b,
                        Err(_) => unreachable!(),
                    };
                std::sync::Mutex::new(boxed)
            }),
            lens: std::array::from_fn(|_| std::sync::atomic::AtomicUsize::new(0)),
            produced: std::sync::atomic::AtomicUsize::new(0),
            consumed: std::sync::atomic::AtomicUsize::new(0),
            producer_done: std::sync::atomic::AtomicBool::new(false),
            consumer_abort: std::sync::atomic::AtomicBool::new(false),
            consumer_err: std::sync::Mutex::new(None),
            stage_b_done: (std::sync::Mutex::new(false), std::sync::Condvar::new()),
        }
    }

    pub(in crate::Codecs::BcPack::Fast) fn signal_stage_b_done(&self) {
        self.consumer_abort
            .store(true, std::sync::atomic::Ordering::Release);
        let mut done = self
            .stage_b_done
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *done = true;
        self.stage_b_done.1.notify_all();
    }

    pub(in crate::Codecs::BcPack::Fast) fn wait_stage_b_done(&self) {
        let mut done = self
            .stage_b_done
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        while !*done {
            done = self
                .stage_b_done
                .1
                .wait(done)
                .unwrap_or_else(|e| e.into_inner());
        }
    }
}

pub(in crate::Codecs::BcPack::Fast) struct StageBDoneSignal<const STRIDE: usize>(pub(in crate::Codecs::BcPack::Fast) std::sync::Arc<StripPipe<STRIDE>>);

impl<const STRIDE: usize> Drop for StageBDoneSignal<STRIDE> {
    fn drop(&mut self) {
        self.0.signal_stage_b_done();
    }
}

pub(in crate::Codecs::BcPack::Fast) struct StageBJoinGuard<const STRIDE: usize> {
    pub(in crate::Codecs::BcPack::Fast) pipe: std::sync::Arc<StripPipe<STRIDE>>,
    pub(in crate::Codecs::BcPack::Fast) dispatched: bool,
}

impl<const STRIDE: usize> Drop for StageBJoinGuard<STRIDE> {
    fn drop(&mut self) {
        if self.dispatched {
            self.pipe
                .producer_done
                .store(true, std::sync::atomic::Ordering::Release);
            self.pipe
                .consumer_abort
                .store(true, std::sync::atomic::Ordering::Release);
            self.pipe.wait_stage_b_done();
        }
    }
}
