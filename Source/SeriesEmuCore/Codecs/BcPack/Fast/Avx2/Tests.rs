use super::super::{
    AVX2_OVERRIDE, BC1_WIDTHS, BC2_WIDTHS, BC3_WIDTHS, BC4_WIDTHS, BC5_WIDTHS, BC6_WIDTHS,
    BC7_WIDTHS, BUCKETS, Error, MODELS, PIPELINE_MIN_BLOCKS, TABLES_SIZE, decode,
    decode_pipelined,
};
use super::*;
use std::collections::VecDeque;
use std::sync::atomic::Ordering::Relaxed;

struct OverrideGuard;

impl Drop for OverrideGuard {
    fn drop(&mut self) {
        AVX2_OVERRIDE.set(0);
    }
}

fn xorshift64(seed: &mut u64) -> u64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    *seed
}

fn synthetic_tables(mode: u8) -> Vec<u8> {
    let mut raw = Vec::with_capacity(TABLES_SIZE);
    for m in 0..MODELS {
        let g = m / 16;
        let used = g + 2;
        let upper_slots: u32 = (1..used).map(|b| 1u32 << (b - 1)).sum();
        let tail_slots: u32 = (2..used).map(|b| 1u32 << (b - 1)).sum();
        for b in 0..BUCKETS {
            let f: u16 = if b >= used {
                0
            } else {
                match mode {
                    0 => 1u16 << (15 - g),
                    1 => {
                        if b == 0 {
                            ((1u32 << 16) - upper_slots) as u16
                        } else {
                            1
                        }
                    }
                    _ => {
                        if b == 0 {
                            1
                        } else if b == 1 {
                            ((1u32 << 16) - 1 - tail_slots) as u16
                        } else {
                            1
                        }
                    }
                }
            };
            raw.extend_from_slice(&f.to_le_bytes());
        }
    }

    raw.extend((0..=255u8).map(|v| v & 0x77));
    raw.extend(0..64u8);
    raw.extend(0..=255u8);
    raw.extend((0..64u8).map(|v| (v & 7) | ((v >> 3) << 4)));
    raw.extend(0..64u8);

    for code in 0..512u16 {
        let ctrl: u16 = if code == 0 { 0x46 } else { 0 };
        raw.extend_from_slice(&ctrl.to_le_bytes());
    }
    raw.resize(TABLES_SIZE, 0);
    raw
}

fn encode_fragment(
    t: &Tables,
    width: u8,
    shrink: u8,
    shape: u8,
    reset: bool,
    symbols: &[u8],
) -> Vec<u8> {
    let group = width - shrink;
    let model = usize::from(group * 16 + (shape & 15));
    let mt = &t.models[model];
    let mut x = LOW;
    let mut bytes = Vec::new();
    for &s in symbols.iter().rev() {
        let (freq, start) = if s == 0 {
            (
                u32::from(mt.buckets[0].eff_freq),
                u32::from(mt.buckets[0].eff_start),
            )
        } else {
            let k = (8 - s.leading_zeros()) as usize;
            let entry = &mt.buckets[k];
            let f = u32::from(entry.eff_freq);
            let st =
                u32::from(entry.eff_start) + (u32::from(s) - u32::from(entry.base_sym)) * f;
            (f, st)
        };
        while x >= (freq << 16) {
            bytes.push(x as u8);
            x >>= 8;
        }
        x = ((x / freq) << 16) + (x % freq) + start;
    }
    bytes.extend_from_slice(&x.to_le_bytes());
    bytes.reverse();
    let mut header = (shrink << 6) | (shape & 15);
    if reset {
        header |= 0x10;
    }
    let mut out = vec![header];
    if bytes.len() > 256 {
        out[0] |= 0x20;
        let n = bytes.len() - 257;
        out.extend_from_slice(&[n as u8, (n >> 8) as u8]);
    } else {
        out.push((bytes.len() - 1) as u8);
    }
    out.extend(bytes);
    out
}

fn valid_records(bc: u8, t: &Tables, blocks: usize, mut seed: u64) -> Vec<Vec<u8>> {
    let (widths, per): (&[u8], usize) = match bc {
        1 => (&BC1_WIDTHS, 1),
        2 => (&BC2_WIDTHS, 2),
        3 => (&BC3_WIDTHS, 2),
        4 => (&BC4_WIDTHS, 1),
        5 => (&BC5_WIDTHS, 2),
        6 => (&BC6_WIDTHS, 2),
        _ => (&BC7_WIDTHS, 2),
    };
    let valid_ctrl7: Vec<u16> = (0..512u16)
        .filter(|&c| t.ctrl7_meta[usize::from(c)].ctrl != 0)
        .collect();
    (0..blocks)
        .map(|bi| {
            let mut r: Vec<u8> = (0..widths.len() * per)
                .map(|k| {
                    let alphabet = 1u32 << (widths[k / per] + 1);
                    (xorshift64(&mut seed) as u32 % alphabet) as u8
                })
                .collect();
            if bc == 6 {
                r[30] = (bi % 14) as u8;
            } else if bc == 7 {
                let code = valid_ctrl7[bi % valid_ctrl7.len()];
                r[30] = (code & 31) as u8;
                r[31] = ((code >> 5) & 15) as u8;
            }
            r
        })
        .collect()
}

fn encode_multi_fragment_stream(
    t: &Tables,
    widths: &[u8],
    per: usize,
    records: &[Vec<u8>],
    chunk_syms: usize,
) -> Vec<u8> {
    let blocks = records.len();
    let symbols = blocks * per;
    let mut queues: Vec<VecDeque<u8>> = (0..widths.len())
        .map(|j| {
            let syms: Vec<u8> = records
                .iter()
                .flat_map(|r| r[j * per..j * per + per].iter().copied())
                .collect();
            let mut lane_bytes = Vec::new();
            for (ci, chunk) in syms.chunks(chunk_syms).enumerate() {
                let shape = ((j * 5 + ci * 3) & 15) as u8;
                lane_bytes.extend(encode_fragment(t, widths[j], 0, shape, true, chunk));
            }
            VecDeque::from(lane_bytes)
        })
        .collect();

    let mut out = Vec::new();
    let mut lanes = vec![Lane::new(symbols); widths.len()];
    let mut pos = 0usize;
    let mut slots = 0u32;
    let live = (1u32 << widths.len()) - 1;
    loop {
        let mut taken = 0usize;
        let mut stalled = 0u32;
        for (j, lane) in lanes.iter_mut().enumerate() {
            let bit = 1u32 << j;
            let blocked = lane.out >= 0 && (slots & bit) != 0;
            let need = lane.latch < 0 && (lane.phase < 3 || (lane.phase == 3 && lane.left > 0));
            if blocked || (need && taken == ROUND_BYTES) {
                stalled |= bit;
                continue;
            }
            if need {
                let b = queues[j]
                    .pop_front()
                    .expect("synthetic lane encoder ran out of bytes");
                out.push(b);
                lane.latch = i16::from(b);
                taken += 1;
            }
            if lane.out >= 0 {
                lane.out = NONE;
                slots |= bit;
            }
        }
        let mut finished = true;
        for (j, (lane, &w)) in lanes.iter_mut().zip(widths).enumerate() {
            if (stalled & (1u32 << j)) == 0 {
                lane.step_slow(w, t).expect("synthetic lane step failed");
            }
            finished &= lane.phase == 5 && lane.out < 0;
        }
        if slots == live {
            slots = 0;
            pos += 1;
        }
        if finished {
            assert_eq!(pos, symbols);
            assert!(queues.iter().all(|q| q.is_empty()));
            break;
        }
    }
    out
}

fn compare_scalar_and_avx2(
    bc: u8,
    src: &[u8],
    out_len: usize,
    t: &Tables,
) -> Result<(), Error> {
    let _guard = OverrideGuard;
    let mut out_scalar = vec![0x5au8; out_len];
    let mut out_avx2 = vec![0xa5u8; out_len];

    AVX2_OVERRIDE.set(1);
    let res_scalar = decode(bc, src, &mut out_scalar, t);

    AVX2_OVERRIDE.set(2);
    let res_avx2 = decode(bc, src, &mut out_avx2, t);

    assert_eq!(
        res_scalar, res_avx2,
        "BC{bc} result mismatch (len={out_len})"
    );
    if res_scalar.is_ok() {
        assert_eq!(
            out_scalar, out_avx2,
            "BC{bc} decoded output mismatch (len={out_len})"
        );
    }
    res_scalar
}

#[test]
fn vector_rans_matches_scalar_all_models() {
    if !usable() {
        return;
    }
    let builtin = Tables::builtin().unwrap();
    let uniform = Tables::parse(&synthetic_tables(0)).unwrap();
    let narrow = Tables::parse(&synthetic_tables(1)).unwrap();
    let min_b0 = Tables::parse(&synthetic_tables(2)).unwrap();
    let mut seed = 0x1234_5678_9abc_def1u64;

    for (label, t) in [
        ("builtin", &builtin),
        ("uniform", &uniform),
        ("narrow", &narrow),
        ("min_b0", &min_b0),
    ] {
        for model in 0..MODELS as u8 {
            let m = &t.models[usize::from(model)];
            let mut xs = Vec::new();
            for hi in [0x100u32, 0x101, 0x7fff, 0xffff] {
                for b in 0..BUCKETS {
                    for d in [0u32, 1, 2] {
                        for edge in [
                            u32::from(m.buckets[b].eff_start),
                            u32::from(m.buckets[b].last_slot),
                        ] {
                            for slot in [edge.saturating_sub(d), (edge + d).min(65535)] {
                                if slot != 0 {
                                    xs.push((hi << 16) | slot);
                                }
                            }
                        }
                    }
                }
            }
            let random_samples = if label == "builtin" { 2048 } else { 256 };
            for _ in 0..random_samples {
                let x = (xorshift64(&mut seed) >> 16) as u32;
                if x > LOW && (x as u16) != 0 {
                    xs.push(x);
                }
            }
            xs.truncate(xs.len() / 16 * 16);
            // SAFETY: guarded by `usable()` above.
            let got = unsafe { rans_all(t, model, &xs) };
            for (&x, (sym, next)) in xs.iter().zip(got) {
                let (s, n) = Lane::decode_symbol(m, x);
                assert_eq!(
                    (u32::from(s), n),
                    (sym & 0xff, next),
                    "{label} model {model} state {x:#x}"
                );
            }
        }
    }
}

#[test]
fn vector_decode_matches_scalar_all_formats_and_alignments() {
    if !usable() {
        return;
    }
    let t = Tables::builtin().unwrap();
    let formats: [(u8, &[u8], usize, usize); 7] = [
        (1, &BC1_WIDTHS, 1, 8),
        (2, &BC2_WIDTHS, 2, 16),
        (3, &BC3_WIDTHS, 2, 16),
        (4, &BC4_WIDTHS, 1, 8),
        (5, &BC5_WIDTHS, 2, 16),
        (6, &BC6_WIDTHS, 2, 16),
        (7, &BC7_WIDTHS, 2, 16),
    ];

    let calls_before = COUNTS[0].load(Relaxed);
    let rounds_before = COUNTS[1].load(Relaxed);
    for (bc, widths, per, block_bytes) in formats {
        for blocks in [1usize, 2, 7, 15, 16, 17, 255, 256, 257, 511, 512, 513] {
            for chunk_syms in [29usize, 400] {
                let seed = 0x9e37_79b9_7f4a_7c15u64
                    ^ (u64::from(bc) << 40)
                    ^ ((blocks as u64) << 16)
                    ^ (chunk_syms as u64);
                let recs = valid_records(bc, &t, blocks, seed);
                let src = encode_multi_fragment_stream(&t, widths, per, &recs, chunk_syms);
                compare_scalar_and_avx2(bc, &src, blocks * block_bytes, &t)
                    .unwrap_or_else(|e| panic!("BC{bc} {blocks} blocks failed: {e}"));

                if blocks == 257 && chunk_syms == 400 {
                    for pad in [1usize, 7, 15, 16, 17, 31] {
                        let mut padded = src.clone();
                        padded.resize(src.len() + pad, 0);
                        compare_scalar_and_avx2(bc, &padded, blocks * block_bytes, &t)
                            .unwrap_or_else(|e| {
                                panic!("BC{bc} zero-padded +{pad} failed: {e}")
                            });

                        let mut bad_tail = padded;
                        *bad_tail.last_mut().unwrap() = 0x01;
                        assert!(
                            compare_scalar_and_avx2(bc, &bad_tail, blocks * block_bytes, &t)
                                .is_err()
                        );
                    }
                }
            }
        }
    }
    assert!(
        COUNTS[0].load(Relaxed) > calls_before && COUNTS[1].load(Relaxed) > rounds_before,
        "expected AVX2 vector rounds to execute"
    );
}

#[test]
fn vector_decode_matches_scalar_truncated_and_corrupt() {
    if !usable() {
        return;
    }
    let t = Tables::builtin().unwrap();
    let formats: [(u8, &[u8], usize, usize); 7] = [
        (1, &BC1_WIDTHS, 1, 8),
        (2, &BC2_WIDTHS, 2, 16),
        (3, &BC3_WIDTHS, 2, 16),
        (4, &BC4_WIDTHS, 1, 8),
        (5, &BC5_WIDTHS, 2, 16),
        (6, &BC6_WIDTHS, 2, 16),
        (7, &BC7_WIDTHS, 2, 16),
    ];
    let mut seed = 0x0dd0_5eed_cafe_f00du64;

    for (bc, widths, per, block_bytes) in formats {
        let blocks = 300usize;
        let recs = valid_records(bc, &t, blocks, 0x55aa_1234_5678_9abcu64 ^ u64::from(bc));
        let src = encode_multi_fragment_stream(&t, widths, per, &recs, 120);
        let out_len = blocks * block_bytes;

        for cut in [
            0,
            1,
            7,
            15,
            16,
            src.len() / 2,
            src.len().saturating_sub(17),
            src.len().saturating_sub(16),
            src.len().saturating_sub(15),
            src.len().saturating_sub(1),
        ] {
            let _ = compare_scalar_and_avx2(bc, &src[..cut], out_len, &t);
        }

        for _ in 0..8 {
            let mut bad = src.clone();
            let at = (xorshift64(&mut seed) as usize) % bad.len();
            bad[at] ^= 1u8 << (xorshift64(&mut seed) % 8);
            let _ = compare_scalar_and_avx2(bc, &bad, out_len, &t);
        }
    }
}

#[test]
fn vector_decode_pipelined_matches_scalar() {
    if !usable() {
        return;
    }
    let t = Tables::builtin().unwrap();
    let _guard = OverrideGuard;

    for (bc, widths, per, block_bytes) in [
        (1u8, &BC1_WIDTHS[..], 1usize, 8usize),
        (7u8, &BC7_WIDTHS[..], 2usize, 16usize),
    ] {
        let blocks = PIPELINE_MIN_BLOCKS;
        let recs = valid_records(bc, &t, blocks, 0xfeed_f00d_1234_5678u64 ^ u64::from(bc));
        let src = encode_multi_fragment_stream(&t, widths, per, &recs, 512);
        let out_len = blocks * block_bytes;

        let mut out_scalar = vec![0x5au8; out_len];
        let mut out_avx2 = vec![0xa5u8; out_len];

        AVX2_OVERRIDE.set(1);
        let mut handle_s = None;
        decode_pipelined(bc, &src, &mut out_scalar, &t, PIPELINE_MIN_BLOCKS, |job| {
            handle_s = Some(std::thread::spawn(job));
            Ok(())
        })
        .unwrap();
        if let Some(h) = handle_s {
            h.join().unwrap();
        }

        AVX2_OVERRIDE.set(2);
        let mut handle_v = None;
        decode_pipelined(bc, &src, &mut out_avx2, &t, PIPELINE_MIN_BLOCKS, |job| {
            handle_v = Some(std::thread::spawn(job));
            Ok(())
        })
        .unwrap();
        if let Some(h) = handle_v {
            h.join().unwrap();
        }

        assert_eq!(out_scalar, out_avx2, "pipelined BC{bc} output mismatch");
    }
}
