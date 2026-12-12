use super::*;

/// Any description, valid or not: `Layout::new` sorts them out.
pub(in crate::Codecs::Texture::Tests) fn random_desc(rng: &mut Rng) -> Desc {
    let dimension = rng.pick(&[Dimension::Tex1d, Dimension::Tex2d, Dimension::Tex3d]);
    let width = 1 + rng.below(300) as u32;
    let height = match dimension {
        Dimension::Tex1d => 1,
        _ => 1 + rng.below(300) as u32,
    };
    let depth = match dimension {
        Dimension::Tex3d => 1 + rng.below(40) as u32,
        _ => 1 + rng.below(4) as u32,
    };
    let sides: &[u32] = match dimension {
        Dimension::Tex3d => &[width, height, depth],
        _ => &[width, height],
    };
    let mips = 1 + rng.below(u64::from(full_chain(sides))) as u32;
    let samples = if rng.below(16) == 0 {
        rng.pick(&[2, 4])
    } else {
        1
    };
    Desc {
        samples,
        ..desc(
            dimension,
            [width, height, depth],
            mips,
            rng.pick(&[1, 2, 4, 8, 16]),
            rng.pick(&[1, 4]),
            Swizzle(rng.below(30) as u32),
        )
    }
}


/// The first byte where two buffers differ, for a readable failure.
pub(in crate::Codecs::Texture::Tests) fn assert_same_bytes(got: &[u8], want: &[u8], what: &str) {
    assert_eq!(got.len(), want.len(), "{what}: length");
    if got == want {
        return;
    }
    if let Some(at) = got.iter().zip(want).position(|(a, b)| a != b) {
        panic!(
            "{what}: first difference at byte {at}: got {:#04x}, want {:#04x}",
            got[at], want[at]
        );
    }
}


/// Detiles and tiles every mip (and one past the last) of `l` with the
/// macro-tile walk and the reference, over random pitches, buffer lengths
/// (exact, one short, whole texture) and slices (one past the last
/// included), and compares the results and the whole buffers: bytes
/// outside the subresource and in row padding must stay untouched.
pub(in crate::Codecs::Texture::Tests) fn check_against_reference(l: &Layout, rng: &mut Rng) {
    let n = l.desc.element_bytes as usize;
    let slices = if l.desc.dimension == Dimension::Tex3d {
        1
    } else {
        l.slices
    };
    let mut tiled_full = vec![0u8; l.size as usize];
    fill_pattern(&mut tiled_full, rng.next());
    for mip in 0..=l.desc.mips {
        let (width, height, depth) = l
            .mips
            .get(mip as usize)
            .map_or((1, 1, 1), |m| (m.width, m.height, m.depth));
        let bytes = width as usize * n;
        let from = l.bytes_from(mip) as usize;
        for trial in 0..2 {
            let row_pitch = bytes + rng.pick(&[0, 3, 256]);
            let depth_pitch = row_pitch * height as usize + rng.pick(&[0, 5]);
            let need =
                (depth as usize - 1) * depth_pitch + (height as usize - 1) * row_pitch + bytes;
            // Trial 0 fits; trial 1 may be short or name a missing slice.
            let (linear_len, tiled_len, slice) = if trial == 0 {
                let slice = rng.below(u64::from(slices)) as u32;
                (need, rng.pick(&[from, l.size as usize]), slice)
            } else {
                let slice = rng.below(u64::from(slices) + 1) as u32;
                let tiled_len = rng.pick(&[from.saturating_sub(1), from, l.size as usize]);
                (need - rng.pick(&[0, 1]), tiled_len, slice)
            };
            let ctx = format!(
                "{:?} mip={mip} slice={slice} row_pitch={row_pitch} \
                     depth_pitch={depth_pitch} linear_len={linear_len} tiled_len={tiled_len}",
                l.desc
            );
            let tiled = &tiled_full[..tiled_len];

            let mut want = vec![0xAAu8; linear_len];
            let mut got = want.clone();
            let want_result =
                reference_walk::<true>(l, tiled, &mut want, mip, slice, row_pitch, depth_pitch);
            let got_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                l.detile(tiled, mip, slice, &mut got, row_pitch, depth_pitch)
            }))
            .unwrap_or_else(|_| panic!("detile panicked: {ctx}"));
            assert_eq!(got_result, want_result, "detile result: {ctx}");
            assert_same_bytes(&got, &want, &format!("detile bytes: {ctx}"));

            let mut linear = vec![0u8; linear_len];
            fill_pattern(&mut linear, rng.next());
            let mut want = tiled.to_vec();
            let mut got = want.clone();
            let want_result = reference_walk::<false>(
                l,
                &linear,
                &mut want,
                mip,
                slice,
                row_pitch,
                depth_pitch,
            );
            let got_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                l.tile(&mut got, mip, slice, &linear, row_pitch, depth_pitch)
            }))
            .unwrap_or_else(|_| panic!("tile panicked: {ctx}"));
            assert_eq!(got_result, want_result, "tile result: {ctx}");
            assert_same_bytes(&got, &want, &format!("tile bytes: {ctx}"));
        }
    }
}


#[test]
pub(in crate::Codecs::Texture::Tests) fn detile_and_tile_match_reference_walk() {
    const SHAPES_2D: [[u32; 2]; 10] = [
        [1, 1],
        [2, 3],
        [15, 17],
        [16, 16],
        [17, 4],
        [255, 257],
        [256, 256],
        [257, 129],
        [1024, 4],
        [4, 1024],
    ];
    const SHAPES_3D: [[u32; 3]; 4] = [[1, 1, 1], [8, 8, 8], [33, 17, 9], [64, 32, 33]];
    let mut rng = Rng(0x1716_5eed_d00d_f00d);
    let check = |d: Desc, rng: &mut Rng| match Layout::new(&d) {
        Ok(l) => {
            check_against_reference(&l, rng);
            1
        }
        Err(_) => 0,
    };
    let mut checked = 0;
    for swizzle in [0, 1, 2, 5, 6, 9, 10].map(Swizzle) {
        for element_bytes in [1, 2, 4, 8, 16] {
            for block in [1, 4] {
                for [w, h] in SHAPES_2D {
                    for mips in [1, full_chain(&[w, h])] {
                        let d = desc(
                            Dimension::Tex2d,
                            [w, h, 1],
                            mips,
                            element_bytes,
                            block,
                            swizzle,
                        );
                        checked += check(d, &mut rng);
                    }
                }
                for shape in SHAPES_3D {
                    for mips in [1, full_chain(&shape)] {
                        let d =
                            desc(Dimension::Tex3d, shape, mips, element_bytes, block, swizzle);
                        checked += check(d, &mut rng);
                    }
                }
            }
        }
    }
    // 7 swizzles x 5 sizes x 2 blocks x 10 shapes x 2 chains, plus the
    // 3D shapes of the 3 swizzles 3D textures can use.
    assert_eq!(checked, 7 * 5 * 2 * 10 * 2 + 3 * 5 * 2 * 4 * 2);
    checked = 0;
    for _ in 0..500 {
        let d = random_desc(&mut rng);
        checked += check(d, &mut rng);
    }
    assert!(
        checked > 100,
        "only {checked} random descriptions were valid"
    );
}
