use super::*;

#[test]
pub(in crate::Codecs::XmaCodec::Tests) fn a_carried_stream_goes_on_in_another_decoder() {
    let mut first = Decoder::new(2, 48_000);
    for c in 0..2 {
        first.ch[c].prev_block_len = 256 >> c;
        for i in 0..FRAME_SAMPLES / 2 {
            first.ch[c].out[i] =
                ((i as f32 / 40.0).sin() * 0.5) * if c == 0 { 1.0 } else { -0.25 };
        }
    }
    let carry = first.carry();
    assert_eq!(
        (carry.block_len, carry.samples.len()),
        ([256, 128], FRAME_SAMPLES)
    );
    let mut next = Decoder::new(2, 48_000);
    assert!(next.resume(&carry));
    assert_eq!(
        (next.ch[0].prev_block_len, next.ch[1].prev_block_len),
        (256, 128)
    );
    let (mut a, mut b) = (Vec::new(), Vec::new());
    first.flush(&mut a);
    next.flush(&mut b);
    assert!(
        a.iter().zip(&b).all(|(x, y)| x.abs_diff(*y) <= 1),
        "the same tail"
    );
    assert!(a.iter().any(|&s| s != 0));

    assert!(
        !Decoder::new(1, 48_000).resume(&carry),
        "another channel count"
    );
    let bad = Carry {
        block_len: [100, 256],
        ..carry
    };
    assert!(!Decoder::new(2, 48_000).resume(&bad), "not a block length");
}

pub(in crate::Codecs::XmaCodec::Tests) fn put_bits(data: &mut [u8], pos: usize, n: u32, value: u32) {
    for i in 0..n as usize {
        if value >> (n as usize - 1 - i) & 1 == 1 {
            data[(pos + i) / 8] |= 1 << (7 - (pos + i) % 8);
        }
    }
}

#[test]
pub(in crate::Codecs::XmaCodec::Tests) fn a_zero_length_frame_before_the_start_ends_the_search() {
    let mut data = vec![0u8; PACKET_BYTES];

    put_bits(&mut data, 0, 32, 2 << 26);
    let start = HEADER_BITS + 100;
    put_bits(&mut data, start, LENGTH_BITS, 200);
    let frame = read_frame(&data, start).expect("the frame at `start` is well formed");
    assert_eq!(frame.bits, 200);
    assert_eq!(frame.next, None);
}

#[test]
pub(in crate::Codecs::XmaCodec::Tests) fn the_frame_after_continuation_packets_starts_in_the_next_packet_with_frames() {
    let mut data = vec![0u8; 4 * PACKET_BYTES];
    let header = |frames: u32, first: u32| (frames << 26) | (first << 11);
    put_bits(&mut data, 0, 32, header(2, 0));

    put_bits(&mut data, PACKET_BITS, 32, header(0, 0x7fff));
    put_bits(&mut data, 2 * PACKET_BITS, 32, header(0, 64));
    put_bits(&mut data, 3 * PACKET_BITS, 32, header(1, 0));

    let second = HEADER_BITS + 16000;
    put_bits(&mut data, HEADER_BITS, LENGTH_BITS, 16000);
    let tail = PACKET_BITS - second;
    let bits = tail + (PACKET_BITS - HEADER_BITS) + 64;
    put_bits(&mut data, second, LENGTH_BITS, bits as u32);
    put_bits(&mut data, 3 * PACKET_BITS + HEADER_BITS, LENGTH_BITS, 100);
    let first = read_frame(&data, HEADER_BITS).unwrap();
    assert_eq!(first.next, Some(second));
    let frame = read_frame(&data, second).unwrap();
    assert_eq!(frame.bits, bits);
    assert_eq!(frame.next, Some(3 * PACKET_BITS + HEADER_BITS));
    assert_eq!(
        read_frame(&data, 3 * PACKET_BITS + HEADER_BITS)
            .unwrap()
            .next,
        None
    );
}

pub(in crate::Codecs::XmaCodec::Tests) fn imdct_reference(input: &[f32]) -> Vec<f32> {
    let n = input.len();
    (0..n)
        .map(|j| {
            let t = (j + n / 2) as f64 + 0.5 + n as f64 / 2.0;
            -(input
                .iter()
                .enumerate()
                .map(|(k, &x)| {
                    x as f64 * (std::f64::consts::PI / n as f64 * t * (k as f64 + 0.5)).cos()
                })
                .sum::<f64>() as f32)
        })
        .collect()
}

#[test]
pub(in crate::Codecs::XmaCodec::Tests) fn fast_imdct_matches_the_direct_sum() {
    for n in [128usize, 256, 512] {
        let input: Vec<f32> = (0..n).map(|i| ((i * 7919) % 97) as f32 - 48.0).collect();
        let mut fast = vec![0f32; n];
        imdct_half(&input, &mut fast, 1.0);
        let reference = imdct_reference(&input);
        for (a, b) in fast.iter().zip(&reference) {
            assert!((a - b).abs() < 1e-2 * (1.0 + b.abs()), "n {n}: {a} vs {b}");
        }
    }
}

pub(in crate::Codecs::XmaCodec::Tests) fn imdct_half_untabled(input: &[f32], out: &mut [f32], scale: f32) {
    let n = input.len();
    let m = n / 2;
    let mut re = vec![0f64; m];
    let mut im = vec![0f64; m];
    for k in 0..m {
        let (a, b) = (input[2 * k] as f64, input[n - 1 - 2 * k] as f64);
        let (s, c) = (-std::f64::consts::PI * k as f64 / n as f64).sin_cos();
        (re[k], im[k]) = (a * c - b * s, a * s + b * c);
    }
    let mut j = 0;
    for i in 1..m {
        let mut bit = m >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= m {
        let (ws, wc) = (-2.0 * std::f64::consts::PI / len as f64).sin_cos();
        for start in (0..m).step_by(len) {
            let (mut cr, mut ci) = (1.0, 0.0);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let (tr, ti) = (re[b] * cr - im[b] * ci, re[b] * ci + im[b] * cr);
                (re[b], im[b]) = (re[a] - tr, im[a] - ti);
                (re[a], im[a]) = (re[a] + tr, im[a] + ti);
                (cr, ci) = (cr * wc - ci * ws, cr * ws + ci * wc);
            }
        }
        len <<= 1;
    }
    for k in 0..m {
        let (s, c) = (-std::f64::consts::PI * (4 * k + 1) as f64 / (4 * n) as f64).sin_cos();
        let (wr, wi) = (re[k] * c - im[k] * s, re[k] * s + im[k] * c);
        out[n - 1 - 2 * k] = (wr as f32) * scale;
        out[2 * k] = -(wi as f32) * scale;
    }
}

pub(in crate::Codecs::XmaCodec::Tests) fn noise(n: usize, seed: u64) -> Vec<f32> {
    let mut state = seed | 1;
    (0..n)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let mantissa = (state >> 40) as f32 / (1u64 << 24) as f32 - 0.5;
            mantissa * 2f32.powi((state % 24) as i32 - 4)
        })
        .collect()
}

#[test]
pub(in crate::Codecs::XmaCodec::Tests) fn tabled_imdct_gives_the_same_bits() {
    for n in [2usize, 4, 8, 16, 32, 64, 128, 256, 512, 1024, 2048] {
        for seed in 0..16 {
            let input = noise(n, seed * 7919 + n as u64);
            let scale = 2.0 / n as f32 / 32768.0;
            let mut tabled = vec![0f32; n];
            let mut untabled = vec![0f32; n];
            imdct_half(&input, &mut tabled, scale);
            imdct_half_untabled(&input, &mut untabled, scale);
            let tabled: Vec<u32> = tabled.iter().map(|v| v.to_bits()).collect();
            let untabled: Vec<u32> = untabled.iter().map(|v| v.to_bits()).collect();
            assert_eq!(tabled, untabled, "n {n}, seed {seed}");
        }
    }
    let mut out = [0f32; 0];
    imdct_half(&[], &mut out, 1.0);
}

#[test]
pub(in crate::Codecs::XmaCodec::Tests) fn cached_rotations_match_their_sizes() {
    for (r, n) in rotations().iter().zip([128usize, 256, 512]) {
        let fresh = Rotations::new(n);
        assert_eq!((&r.pre_re, &r.pre_im), (&fresh.pre_re, &fresh.pre_im));
        assert_eq!((&r.post_re, &r.post_im), (&fresh.post_re, &fresh.post_im));
        assert_eq!(r.reversed, fresh.reversed);
        assert_eq!(
            (&r.twiddle_re, &r.twiddle_im),
            (&fresh.twiddle_re, &fresh.twiddle_im)
        );
        assert_eq!(r.pre_re.len(), n / 2);
        assert_eq!(r.twiddle_re.len(), n / 2 - 1);

        for (i, &to) in r.reversed.iter().enumerate() {
            assert_eq!(r.reversed[to as usize] as usize, i);
        }
    }
}

#[test]
#[ignore = "benchmark"]
pub(in crate::Codecs::XmaCodec::Tests) fn imdct_throughput() {
    for n in [128usize, 256, 512] {
        let inputs: Vec<Vec<f32>> = (0..64).map(|seed| noise(n, seed)).collect();
        let mut out = vec![0f32; n];
        let rounds = 20_000;
        let mut time = |f: fn(&[f32], &mut [f32], f32)| {
            let mut best = f64::MAX;
            for _ in 0..3 {
                let started = std::time::Instant::now();
                for i in 0..rounds {
                    f(
                        std::hint::black_box(&inputs[i % inputs.len()]),
                        &mut out,
                        1.0,
                    );
                    std::hint::black_box(&out);
                }
                best = best.min(started.elapsed().as_secs_f64() * 1e9 / rounds as f64);
            }
            best
        };
        let before = time(imdct_half_untabled);
        let after = time(imdct_half);
        println!(
            "n {n}: untabled {before:.0} ns, tabled {after:.0} ns, {:.1}x",
            before / after
        );
    }
}

#[test]
pub(in crate::Codecs::XmaCodec::Tests) fn vlc_tables_match_prefix_binary_search() {
    let c = codes();
    let tables = [
        &c.scale,
        &c.scale_rl,
        &c.coef[0],
        &c.coef[1],
        &c.vec4,
        &c.vec2,
        &c.vec1,
    ];
    let mut noise = Noise(0x9e37_79b9_7f4a_7c15);
    for t in tables {
        let mut probes = Vec::with_capacity(t.codes.len() * 3 + 4096);
        for &(code, _, _) in &t.codes {
            probes.push(code.wrapping_sub(1));
            probes.push(code);
            probes.push(code.wrapping_add(1));
        }
        for _ in 0..4096 {
            probes.push(noise.next() as u32);
        }
        for v in probes {
            let i = t.codes.partition_point(|entry| entry.0 <= v) - 1;
            let (_, exp_len, exp_sym) = t.codes[i];
            let data = v.to_be_bytes();
            let mut bits = Bits {
                data: &data,
                pos: 0,
                end: 32,
            };
            let got_sym = t.read(&mut bits);
            assert_eq!(
                (got_sym, bits.pos),
                (exp_sym, exp_len as usize),
                "v={v:#010x}"
            );
        }
    }
}

pub(in crate::Codecs::XmaCodec::Tests) fn stereo_frame() -> (Decoder, Vec<u8>, usize) {
    let c = codes();
    let mut frame = vec![0u8; 512];
    let mut bw = 0usize;
    let put_at = |buf: &mut [u8], pos: &mut usize, bits: u32, n: u32| {
        set_bits(buf, *pos, n, bits);
        *pos += n as usize;
    };
    put_at(&mut frame, &mut bw, 0, LENGTH_BITS);
    put_at(&mut frame, &mut bw, 1, 1);
    put_at(&mut frame, &mut bw, 0, 1);
    put_at(&mut frame, &mut bw, 0, 1);
    put_at(&mut frame, &mut bw, 0, 8);
    put_at(&mut frame, &mut bw, 0, 1);
    put_at(&mut frame, &mut bw, 0, 1);
    put_at(&mut frame, &mut bw, 0, 1);
    put_at(&mut frame, &mut bw, 0, 1);
    put_at(&mut frame, &mut bw, 0, 1);
    put_at(&mut frame, &mut bw, 1, 1);
    put_at(&mut frame, &mut bw, 1, 1);
    put_at(&mut frame, &mut bw, 1, 1);
    put_at(&mut frame, &mut bw, 1, 1);
    put_at(&mut frame, &mut bw, 16, 8);
    put_at(&mut frame, &mut bw, 16, 8);
    put_at(&mut frame, &mut bw, 0, 6);
    put_at(&mut frame, &mut bw, 0, 3);
    put_at(&mut frame, &mut bw, 0, 1);
    put_at(&mut frame, &mut bw, 0, 1);
    let decoder = Decoder::new(2, 48_000);
    let bands = decoder.num_sfb[0];

    put_at(&mut frame, &mut bw, 0, 2);
    put_at(&mut frame, &mut bw, 0xffff_ffff, bands as u32);
    put_at(&mut frame, &mut bw, 0, 2);
    put_at(&mut frame, &mut bw, 0xffff_ffff, bands as u32);
    let &(c0_end, c0_end_len, _) = c.coef[0].codes.iter().find(|c| c.2 == 1).unwrap();
    let &(c0_nz, c0_nz_len, _) = c.coef[0].codes.iter().find(|c| c.2 > 1).unwrap();
    let &(v4_nz, v4_nz_len, v4_sym) = c.vec4.codes.iter().find(|c| c.2 > 0).unwrap();
    let nz_v4: u32 = [0, 4, 8, 12]
        .into_iter()
        .filter(|sh| (v4_sym >> sh) & 0xf != 0)
        .count() as u32;
    for _ in 0..2 {
        put_at(&mut frame, &mut bw, 0, 1);
        for _ in 0..16 {
            put_at(
                &mut frame,
                &mut bw,
                v4_nz >> (32 - v4_nz_len),
                v4_nz_len as u32,
            );
            put_at(&mut frame, &mut bw, 0xA & ((1 << nz_v4) - 1), nz_v4);
        }
        for _ in 0..16 {
            put_at(
                &mut frame,
                &mut bw,
                c0_nz >> (32 - c0_nz_len),
                c0_nz_len as u32,
            );
            put_at(&mut frame, &mut bw, 1, 1);
        }
        put_at(
            &mut frame,
            &mut bw,
            c0_end >> (32 - c0_end_len),
            c0_end_len as u32,
        );
    }
    let total_bits = bw + 8;
    set_bits(&mut frame, 0, LENGTH_BITS, total_bits as u32);
    (decoder, frame, total_bits)
}

#[test]
pub(in crate::Codecs::XmaCodec::Tests) fn a_stereo_frame_decodes_to_its_pinned_samples() {
    let (mut decoder, frame, bits) = stereo_frame();
    let mut pcm = Vec::new();
    decoder.decode(&frame, bits, &mut pcm).unwrap();
    pcm.clear();
    decoder.decode(&frame, bits, &mut pcm).unwrap();
    assert_eq!(pcm.len(), FRAME_SAMPLES * 2);
    let energy = |ch: usize| {
        pcm.iter()
            .skip(ch)
            .step_by(2)
            .map(|&s| i64::from(s).pow(2))
            .sum::<i64>()
    };

    assert_eq!(energy(0), 0);
    let (got, want) = (energy(1), 1_250_019_378i64);
    assert!(
        (got - want).abs() <= want / 1000,
        "energy {got}, pinned {want}"
    );
    for (i, want) in [
        (0, -5),
        (1, 9),
        (64, -10),
        (255, 1645),
        (256, 3816),
        (511, 12),
    ] {
        let got = pcm[2 * i + 1];
        assert!(
            (i32::from(got) - want).abs() <= 2,
            "sample {i}: {got}, pinned {want}"
        );
    }
}

#[test]
#[ignore = "benchmark"]
pub(in crate::Codecs::XmaCodec::Tests) fn xma_throughput() {
    let mut noise = Noise(0x9e37_79b9_7f4a_7c15);
    let (stream, written) = noise_stream(&mut noise, 64, 0);
    let first_at = HEADER_BITS + packet(&stream, 0).unwrap().first_frame_bit as usize;
    let rounds = 400;
    let mut best_walk = f64::MAX;
    for _ in 0..5 {
        let started = std::time::Instant::now();
        for _ in 0..rounds {
            let mut at = Some(first_at);
            let mut n = 0;
            while let Some(frame) = at.and_then(|bit| read_frame(&stream, bit)) {
                std::hint::black_box(frame.data.len());
                n += 1;
                at = frame.next;
            }
            assert_eq!(n, written);
        }
        best_walk =
            best_walk.min(started.elapsed().as_secs_f64() * 1e9 / (rounds * written) as f64);
    }

    let c = codes();
    let tables = [
        &c.scale,
        &c.scale_rl,
        &c.coef[0],
        &c.coef[1],
        &c.vec4,
        &c.vec2,
        &c.vec1,
    ];
    let vlc_buf = noise.bytes(4096, 0);
    let vlc_iters = 50_000;
    let mut best_vlc = f64::MAX;
    for _ in 0..5 {
        let mut sum = 0i64;
        let started = std::time::Instant::now();
        for step in 0..vlc_iters {
            let mut b = Bits {
                data: &vlc_buf,
                pos: (step * 17) % ((vlc_buf.len() - 8) * 8),
                end: vlc_buf.len() * 8,
            };
            for t in tables {
                sum = sum.wrapping_add(i64::from(t.read(&mut b)));
            }
        }
        std::hint::black_box(sum);
        best_vlc = best_vlc
            .min(started.elapsed().as_secs_f64() * 1e9 / (vlc_iters * tables.len()) as f64);
    }

    let (mut decoder, frame, total_bits) = stereo_frame();
    let mut pcm = Vec::with_capacity(FRAME_SAMPLES * 2);
    decoder.decode(&frame, total_bits, &mut pcm).unwrap();

    let decode_rounds = 10_000;
    let mut best_dec = f64::MAX;
    for _ in 0..5 {
        let started = std::time::Instant::now();
        for _ in 0..decode_rounds {
            pcm.clear();
            let _ = decoder.decode(std::hint::black_box(&frame), total_bits, &mut pcm);
            std::hint::black_box(&pcm);
        }
        best_dec = best_dec.min(started.elapsed().as_secs_f64() * 1e9 / decode_rounds as f64);
    }
    println!(
        "xma: read_frame {best_walk:.1} ns/frame | vlc {best_vlc:.2} ns/sym | decode {best_dec:.0} ns/frame"
    );
}

#[test]
pub(in crate::Codecs::XmaCodec::Tests) fn imdct_and_window_reconstruct_a_signal() {
    let n = 256;
    let signal: Vec<f32> = (0..n * 6).map(|i| (i as f32 * 0.05).sin() * 0.3).collect();

    let window = |i: usize| ((i as f64 + 0.5) * std::f64::consts::PI / (2.0 * n as f64)).sin();
    let mut out = vec![0f32; n * 7];
    for block in 0..5 {
        let base = block * n;
        let coeffs: Vec<f32> = (0..n)
            .map(|k| {
                (0..2 * n)
                    .map(|i| {
                        let t = i as f64 + 0.5 + n as f64 / 2.0;

                        -signal[base + i] as f64
                            * window(i)
                            * (std::f64::consts::PI / n as f64 * t * (k as f64 + 0.5)).cos()
                    })
                    .sum::<f64>() as f32
            })
            .collect();

        let at = base + n / 2;
        imdct_half(&coeffs, &mut out[at..at + n], 2.0 / n as f32);
        if block > 0 {
            window_overlap(&mut out[at - n / 2..at + n / 2], &sine_window(n));
        }
    }
    for i in n..5 * n {
        assert!(
            (out[i] - signal[i]).abs() < 1e-3,
            "{i}: {} vs {}",
            out[i],
            signal[i]
        );
    }
}

#[test]
pub(in crate::Codecs::XmaCodec::Tests) fn packet_rejects_out_of_range_indices_and_partial_headers() {
    assert!(packet(&[0; 4], usize::MAX / PACKET_BYTES + 1).is_none());
    assert!(packet(&[0; 3], 0).is_none());
}

#[test]
pub(in crate::Codecs::XmaCodec::Tests) fn payload_bytes_match_bit_reads_at_packet_edges() {
    let mut data: Vec<u8> = (0..3 * PACKET_BYTES).map(|i| (i * 37 + 11) as u8).collect();
    data[..4].copy_from_slice(&1u32.to_be_bytes());
    data[PACKET_BYTES..2 * PACKET_BYTES].fill(0xee);
    for edge in [HEADER_BITS + 8, PACKET_BITS, 3 * PACKET_BITS] {
        for pos in edge - 8..=edge {
            let mut bytes = Cursor { data: &data, pos };
            let mut bits = Cursor { data: &data, pos };
            let expected = bits.bits(8).map(|v| v as u8);
            assert_eq!(bytes.byte(), expected, "bit {pos}");
            if expected.is_some() {
                assert_eq!(bytes.pos, bits.pos);
            }
        }
    }
}
