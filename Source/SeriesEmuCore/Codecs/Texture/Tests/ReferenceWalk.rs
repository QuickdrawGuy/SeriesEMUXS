use super::*;

#[test]
pub(in crate::Codecs::Texture::Tests) fn thick_3d_mip_chain_shrinks_and_round_trips() {
    // 64KB SW_64KB_S (9), RGBA8 (4 BPE), 128x128x64 full mip chain.
    let tex = Texture::new(&TextureDesc {
        dimension: Dimension::Tex3d,
        width: 128,
        height: 128,
        depth_or_array: 64,
        mips: 0,
        format: 28,
        samples: 1,
        swizzle: Swizzle(9),
    })
    .unwrap();
    let l = &tex.planes[0].layout;
    assert!(l.thick);
    assert_eq!(l.block, [32, 32, 16]);
    assert_eq!(l.first_tail_mip, 3);
    // Expected per-mip byte sizes:
    // mip 2 (32x32x16): 64 KB at 64 KB
    // mip 1 (64x64x32): 512 KB at 128 KB
    // mip 0 (128x128x64): 4096 KB at 640 KB; total = 4736 KB
    assert_eq!(l.mips[2].offset, 64 * 1024);
    assert_eq!(l.mips[1].offset, 128 * 1024);
    assert_eq!(l.mips[0].offset, 640 * 1024);
    assert_eq!(l.size, 4736 * 1024);

    // Verify distinct offsets and valid tail base offset matching Layout::offset.
    let mut ranges: Vec<(u64, u64)> = Vec::new();
    let mut tiled = vec![0u8; l.size as usize];
    for mip in 0..l.mips.len() as u32 {
        let m = &l.mips[mip as usize];
        if let Some(t) = m.tail {
            assert_eq!(u64::from(t.offset), l.offset(mip, 0, 0, 0).unwrap());
        } else {
            let end = m.offset
                + u64::from(m.pitch) * u64::from(m.rows) * u64::from(m.depth_pitch) * 4;
            ranges.push((m.offset, end));
        }
        let row_pitch = m.width as usize * 4;
        let depth_pitch = m.height as usize * row_pitch;
        let linear_len = m.depth as usize * depth_pitch;
        let src: Vec<u8> = (0..linear_len)
            .map(|i| ((i as u32 + mip * 17) & 0xff) as u8)
            .collect();
        l.tile(&mut tiled, mip, 0, &src, row_pitch, depth_pitch)
            .unwrap();
        let mut roundtrip = vec![0u8; linear_len];
        l.detile(&tiled, mip, 0, &mut roundtrip, row_pitch, depth_pitch)
            .unwrap();
        assert_eq!(roundtrip, src, "mip {mip} 3D round-trip mismatch");
    }
    ranges.sort_by_key(|r| r.0);
    for w in ranges.windows(2) {
        assert!(w[0].1 <= w[1].0, "overlapping mips: {:?} vs {:?}", w[0], w[1]);
    }
    assert!(ranges.iter().all(|&(start, _)| start >= l.alignment));
}


#[test]
pub(in crate::Codecs::Texture::Tests) fn thick_3d_tall_depth_does_not_enter_tail_too_early() {
    // 16x16x64 with block [32, 32, 16]: width/height fit in tail_max [16, 32, 16],
    // but depth=64 > fixed[2]=16 at mip 0 and depth=32 > 16 at mip 1.
    // Only mip 2 (4x4x16) and smaller can enter the tail.
    let tex = Texture::new(&TextureDesc {
        dimension: Dimension::Tex3d,
        width: 16,
        height: 16,
        depth_or_array: 64,
        mips: 0,
        format: 28,
        samples: 1,
        swizzle: Swizzle(9),
    })
    .unwrap();
    let l = &tex.planes[0].layout;
    assert_eq!(l.first_tail_mip, 2);
    assert!(l.mips[0].tail.is_none());
    assert!(l.mips[1].tail.is_none());
    assert!(l.mips[2].tail.is_some());
}


#[test]
pub(in crate::Codecs::Texture::Tests) fn block_log2_matches_block_and_tile_detile_round_trips() {
    for (dim, swizzle, bpe, width, height, depth) in [
        (Dimension::Tex2d, Swizzle::LINEAR, 4, 37, 19, 1),
        (Dimension::Tex2d, Swizzle::SW_64KB_S, 4, 128, 64, 1),
        (Dimension::Tex2d, Swizzle::SW_64KB_D, 16, 64, 32, 1),
        (Dimension::Tex3d, Swizzle::SW_64KB_S, 4, 32, 16, 12),
    ] {
        let layout = Layout::new(&Desc {
            dimension: dim,
            width,
            height,
            depth,
            mips: 2,
            element_bytes: bpe,
            block: 1,
            samples: 1,
            swizzle,
        })
        .unwrap();
        for i in 0..3 {
            assert_eq!(1u32 << layout.block_log2[i], layout.block[i]);
        }
        let row_pitch = width as usize * bpe as usize;
        let depth_pitch = row_pitch * height as usize;
        let linear: Vec<u8> = (0..(depth_pitch * depth as usize))
            .map(|i| ((i * 31 + 7) & 0xff) as u8)
            .collect();
        let mut tiled = vec![0u8; layout.size as usize];
        layout.tile(&mut tiled, 0, 0, &linear, row_pitch, depth_pitch).unwrap();
        let mut round = vec![0u8; linear.len()];
        layout.detile(&tiled, 0, 0, &mut round, row_pitch, depth_pitch).unwrap();
        assert_eq!(round, linear);
    }
}


pub(in crate::Codecs::Texture::Tests) fn desc(
    dimension: Dimension,
    [width, height, depth]: [u32; 3],
    mips: u32,
    element_bytes: u32,
    block: u32,
    swizzle: Swizzle,
) -> Desc {
    Desc {
        dimension,
        width,
        height,
        depth,
        mips,
        element_bytes,
        block,
        samples: 1,
        swizzle,
    }
}


pub(in crate::Codecs::Texture::Tests) fn fill_pattern(buf: &mut [u8], seed: u64) {
    let mut x = seed ^ 0x9e37_79b9_7f4a_7c15;
    for chunk in buf.chunks_mut(8) {
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        let bytes = x.wrapping_mul(0x2545_f491_4f6c_dd1d).to_le_bytes();
        chunk.copy_from_slice(&bytes[..chunk.len()]);
    }
}


pub(in crate::Codecs::Texture::Tests) fn verify_layout(d: Desc, extra_row_pad: usize) {
    let layout = Layout::new(&d).expect("valid layout");
    assert!(layout.addressable());
    let mut tiled = vec![0u8; layout.size as usize];
    fill_pattern(&mut tiled, 0x1234_5678);
    let bpe = d.element_bytes as usize;
    let slices = if d.dimension == Dimension::Tex3d {
        1
    } else {
        layout.slices
    };

    for mip in 0..d.mips {
        let m = &layout.mips[mip as usize];
        let row_bytes = m.width as usize * bpe;
        let row_pitch = (row_bytes + extra_row_pad).next_multiple_of(256);
        let depth_pitch = row_pitch * m.height as usize;
        let linear_len = depth_pitch * m.depth as usize;
        let mut linear = vec![0xAAu8; linear_len];

        for slice in 0..slices {
            linear.fill(0xAA);
            layout
                .detile(&tiled, mip, slice, &mut linear, row_pitch, depth_pitch)
                .unwrap();
            let mut retiled = vec![0x5Au8; layout.size as usize];
            layout
                .tile(&mut retiled, mip, slice, &linear, row_pitch, depth_pitch)
                .unwrap();

            for z in 0..m.depth {
                let z_arg = if d.dimension == Dimension::Tex3d {
                    z
                } else {
                    slice
                };
                for y in 0..m.height {
                    for x in 0..m.width {
                        let off = layout.offset(mip, x, y, z_arg).unwrap() as usize;
                        let lin = z as usize * depth_pitch
                            + y as usize * row_pitch
                            + x as usize * bpe;
                        assert_eq!(
                            &linear[lin..lin + bpe],
                            &tiled[off..off + bpe],
                            "detile {d:?} m={mip} ({x},{y},{z})"
                        );
                        assert_eq!(
                            &retiled[off..off + bpe],
                            &tiled[off..off + bpe],
                            "tile {d:?} m={mip} ({x},{y},{z})"
                        );
                    }
                }
            }

            // Also verify detile on a truncated buffer of exact `bytes_from(mip)` length.
            let min_bytes = layout.bytes_from(mip) as usize;
            if min_bytes < tiled.len() {
                let mut linear_min = vec![0x55u8; linear_len];
                layout
                    .detile(
                        &tiled[..min_bytes],
                        mip,
                        slice,
                        &mut linear_min,
                        row_pitch,
                        depth_pitch,
                    )
                    .unwrap();
                for z in 0..m.depth {
                    for y in 0..m.height {
                        let row = z as usize * depth_pitch + y as usize * row_pitch;
                        assert_eq!(
                            &linear_min[row..row + row_bytes],
                            &linear[row..row + row_bytes]
                        );
                    }
                }
            }
        }
    }
}


#[test]
pub(in crate::Codecs::Texture::Tests) fn detile_and_tile_match_offset_across_2d_swizzles_sizes_and_mips() {
    let swizzles = [
        Swizzle::LINEAR,
        Swizzle::SW_256B_S,
        Swizzle::SW_256B_D,
        Swizzle::SW_4KB_S,
        Swizzle::SW_4KB_D,
        Swizzle::SW_64KB_S,
        Swizzle::SW_64KB_D,
    ];
    // Power-of-two, odd, non-block-aligned, partial/multi macro-tiles, and mip tails.
    let shapes: &[(u32, u32, u32, u32)] = &[
        (1, 1, 1, 1),
        (3, 5, 1, 1),
        (13, 7, 1, 4),
        (65, 67, 1, 7),
        (128, 128, 2, 8),
        (260, 132, 1, 5),
    ];
    for swizzle in swizzles {
        for &bpe in &[1u32, 2, 4, 8, 16] {
            let blk = if bpe >= 8 { 4 } else { 1 };
            for &(w, h, depth, mips) in shapes {
                verify_layout(
                    desc(
                        Dimension::Tex2d,
                        [w * blk, h * blk, depth],
                        mips,
                        bpe,
                        blk,
                        swizzle,
                    ),
                    0,
                );
            }
        }
    }
}


#[test]
pub(in crate::Codecs::Texture::Tests) fn detile_and_tile_match_offset_for_non_minimal_pitch_and_odd_blocks() {
    for swizzle in [
        Swizzle::SW_64KB_S,
        Swizzle::SW_64KB_D,
        Swizzle::SW_4KB_S,
        Swizzle::SW_4KB_D,
    ] {
        for &bpe in &[1u32, 2, 4, 8, 16] {
            verify_layout(
                desc(Dimension::Tex2d, [197, 131, 1], 4, bpe, 1, swizzle),
                512,
            );
        }
    }
}


#[test]
pub(in crate::Codecs::Texture::Tests) fn detile_and_tile_match_offset_for_3d_thick_and_1d() {
    for swizzle in [Swizzle::LINEAR, Swizzle::SW_4KB_S, Swizzle::SW_64KB_S] {
        for &bpe in &[1u32, 2, 4, 8, 16] {
            verify_layout(desc(Dimension::Tex3d, [35, 19, 19], 4, bpe, 1, swizzle), 0);
        }
    }
    for swizzle in [
        Swizzle::LINEAR,
        Swizzle::SW_256B_S,
        Swizzle::SW_4KB_S,
        Swizzle::SW_64KB_S,
    ] {
        for &bpe in &[1u32, 4, 16] {
            verify_layout(desc(Dimension::Tex1d, [137, 1, 3], 3, bpe, 1, swizzle), 0);
        }
    }
}


#[test]
pub(in crate::Codecs::Texture::Tests) fn detile_and_tile_handle_unaligned_slices_and_tight_pitches() {
    let layout = Layout::new(&desc(
        Dimension::Tex2d,
        [133, 71, 1],
        1,
        4,
        1,
        Swizzle::SW_64KB_S,
    ))
    .unwrap();
    let m = &layout.mips[0];
    let row_pitch = m.width as usize * 4 + 3;
    let depth_pitch = row_pitch * m.height as usize;
    let mut tiled_buf = vec![0u8; layout.size as usize + 3];
    fill_pattern(&mut tiled_buf, 0xABCD_EF01);
    let tiled = &tiled_buf[1..1 + layout.size as usize];
    let mut linear_buf = vec![0xEEu8; depth_pitch + 3];
    let linear = &mut linear_buf[1..1 + depth_pitch];
    let mut retiled_buf = vec![0x33u8; layout.size as usize + 3];
    let retiled = &mut retiled_buf[1..1 + layout.size as usize];

    layout
        .detile(tiled, 0, 0, linear, row_pitch, depth_pitch)
        .unwrap();
    layout
        .tile(retiled, 0, 0, linear, row_pitch, depth_pitch)
        .unwrap();
    for y in 0..m.height {
        for x in 0..m.width {
            let off = layout.offset(0, x, y, 0).unwrap() as usize;
            let lin = y as usize * row_pitch + x as usize * 4;
            assert_eq!(&linear[lin..lin + 4], &tiled[off..off + 4]);
            assert_eq!(&retiled[off..off + 4], &tiled[off..off + 4]);
        }
    }
}


#[test]
pub(in crate::Codecs::Texture::Tests) fn swizzle_tables_select_coalesced_strips_for_all_thin_patterns() {
    for block_idx in 0..3 {
        for elem_log2 in 0..5 {
            assert_eq!(
                SWIZZLE_TABLES[0][elem_log2][block_idx].strip,
                StripKind::Rows4x16
            );
        }
        assert_eq!(SWIZZLE_TABLES[1][0][block_idx].strip, StripKind::SingleRow);
        assert_eq!(SWIZZLE_TABLES[1][1][block_idx].strip, StripKind::Rows4x16);
        assert_eq!(SWIZZLE_TABLES[1][2][block_idx].strip, StripKind::Rows4x16);
        assert_eq!(SWIZZLE_TABLES[1][3][block_idx].strip, StripKind::Rows2x16);
        assert_eq!(SWIZZLE_TABLES[1][4][block_idx].strip, StripKind::Rows2x32);
    }
    // Every table a layout can select copies whole runs (`copy_block`
    // has no per-element row path); thick ones copy a row at a time.
    // Thick tables exist for 4 KiB and 64 KiB blocks only.
    for (kind, by_element) in SWIZZLE_TABLES.iter().enumerate() {
        for by_block in by_element {
            for (block_idx, table) in by_block.iter().enumerate() {
                if kind == 2 && block_idx == 0 {
                    continue;
                }
                assert!(
                    matches!(table.run_bytes, 4 | 8 | 16 | 32),
                    "kind {kind} block {block_idx}: run_bytes {}",
                    table.run_bytes
                );
                if kind == 2 {
                    assert_eq!(table.strip, StripKind::SingleRow, "thick block {block_idx}");
                }
            }
        }
    }
}


/// Straightforward element-run walk kept as a test oracle for the
/// macro-tile copies. Its offsets come from `pattern` and `spread`
/// directly, not from the swizzle tables, so a wrong table entry shows
/// up as a difference. Copying equal runs as fixed-size chunks produces
/// the same bytes as copying every run with `copy_run`, done here.
pub(in crate::Codecs::Texture::Tests) fn reference_walk<const DETILE: bool>(
    l: &Layout,
    src: &[u8],
    dst: &mut [u8],
    mip: u32,
    slice: u32,
    row_pitch: usize,
    depth_pitch: usize,
) -> Result<(), Error> {
    let m = l.mips.get(mip as usize).ok_or(Error::Invalid)?;
    let depth = m.depth;
    let first = if l.desc.dimension == Dimension::Tex3d {
        if slice != 0 {
            return Err(Error::Invalid);
        }
        0
    } else {
        slice
    };
    if first >= l.slices {
        return Err(Error::Invalid);
    }
    if !l.addressable() {
        return Err(Error::Unsupported);
    }
    let n = l.desc.element_bytes as usize;
    let bytes = m.width as usize * n;
    let need = (depth as usize - 1)
        .checked_mul(depth_pitch)
        .zip((m.height as usize - 1).checked_mul(row_pitch))
        .and_then(|(depth_offset, row_offset)| depth_offset.checked_add(row_offset))
        .and_then(|offset| offset.checked_add(bytes))
        .ok_or(Error::TooSmall)?;
    let (tiled_len, linear_len) = if DETILE {
        (src.len(), dst.len())
    } else {
        (dst.len(), src.len())
    };
    if tiled_len < l.bytes_from(mip) as usize || linear_len < need || row_pitch < bytes {
        return Err(Error::TooSmall);
    }
    if l.desc.swizzle == Swizzle::LINEAR {
        for z in 0..depth {
            let (s, _) = l.split(first + z);
            let base = u64::from(s) * l.slice_size + m.offset;
            for y in 0..m.height {
                let linear_row = z as usize * depth_pitch + y as usize * row_pitch;
                let tiled_row = base + u64::from(y) * u64::from(m.pitch) * n as u64;
                copy_run::<DETILE>(src, dst, tiled_row as usize, linear_row, bytes);
            }
        }
        return Ok(());
    }
    let kind = if l.thick {
        2
    } else {
        usize::from(l.desc.swizzle.display())
    };
    let block_log2 = l.desc.swizzle.block_log2().expect("tiled swizzle");
    let pattern = pattern(kind, l.desc.element_bytes.trailing_zeros(), block_log2)
        .map(|bits| spread(&bits));
    let log2 = l.alignment.trailing_zeros();
    let [bw_l2, bh_l2, _] = l.block_log2;
    let row = |y: u32, z: u32| {
        let y = y + m.tail.map_or(0, |t| t.y);
        let z = z + m.tail.map_or(0, |t| t.z);
        let blocks = u64::from(y >> bh_l2) * u64::from(m.pitch >> bw_l2);
        (blocks << log2)
            + u64::from(pattern[1][(y & ((1 << bh_l2) - 1)) as usize] | pattern[2][z as usize])
    };
    let column = |x: u32| {
        let x = x + m.tail.map_or(0, |t| t.x);
        (u64::from(x >> bw_l2) << log2)
            + u64::from(pattern[0][(x & ((1 << bw_l2) - 1)) as usize])
    };
    let mut runs = Vec::new();
    let mut first_linear = 0;
    let mut first_tiled = column(0) as usize;
    for x in 1..m.width {
        let offset = column(x) as usize;
        let at = x as usize * n;
        if offset != first_tiled + (at - first_linear) {
            runs.push((first_tiled, first_linear, at - first_linear));
            first_tiled = offset;
            first_linear = at;
        }
    }
    runs.push((first_tiled, first_linear, bytes - first_linear));
    let slab = u64::from(m.pitch) * u64::from(m.rows) * u64::from(l.block[2]) * n as u64;
    for z in 0..depth {
        let (s, inner) = l.split(first + z);
        let base = if l.thick {
            m.offset + u64::from(s) * slab
        } else {
            u64::from(s) * l.slice_size + m.offset
        };
        for y in 0..m.height {
            let linear_row = z as usize * depth_pitch + y as usize * row_pitch;
            let tiled_row = (base + row(y, inner)) as usize;
            for &(tiled, linear, len) in &runs {
                copy_run::<DETILE>(src, dst, tiled_row + tiled, linear_row + linear, len);
            }
        }
    }
    Ok(())
}


/// Xorshift64: a seeded, reproducible source of test layouts.
pub(in crate::Codecs::Texture::Tests) struct Rng(pub(in crate::Codecs::Texture::Tests) u64);


impl Rng {
    pub(in crate::Codecs::Texture::Tests) fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    pub(in crate::Codecs::Texture::Tests) fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    pub(in crate::Codecs::Texture::Tests) fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        items[self.below(items.len() as u64) as usize]
    }
}


/// Mips in a full chain for the largest side.
pub(in crate::Codecs::Texture::Tests) fn full_chain(sides: &[u32]) -> u32 {
    32 - sides.iter().copied().max().unwrap_or(1).leading_zeros()
}

