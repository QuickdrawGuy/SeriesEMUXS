#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StaticSampler {
    pub filter: u32,

    pub address: [u32; 3],
    pub mip_lod_bias: f32,
    pub max_anisotropy: u32,
    pub comparison: u32,
    pub border: u32,
    pub min_lod: f32,
    pub max_lod: f32,
}

impl Eq for StaticSampler {}

impl StaticSampler {
    pub fn from_words(w: [u32; 4]) -> Self {
        let bits = |word: u32, at: u32, n: u32| word >> at & ((1 << n) - 1);

        let address = |m: u32| [1, 2, 3, 5, 3, 5, 4, 5][m as usize];
        let (mag, min, mip) = (bits(w[2], 20, 2), bits(w[2], 22, 2), bits(w[2], 26, 2));
        let reduction = match bits(w[0], 29, 2) {
            1 => 2,
            2 => 3,
            _ => 0,
        };
        let filter = if mag >= 2 || min >= 2 {
            (0x54 | u32::from(mip == 2)) | reduction << 7
        } else {
            (min & 1) << 4 | (mag & 1) << 2 | u32::from(mip == 2) | reduction << 7
        };
        let lod = |v: u32| v as f32 / 256.0;

        let min_lod = lod(bits(w[1], 0, 12));
        let (min_lod, max_lod) = if mip == 0 {
            (min_lod, min_lod)
        } else {
            (min_lod, lod(bits(w[1], 12, 12)))
        };
        StaticSampler {
            filter,
            address: [0, 3, 6].map(|at| address(bits(w[0], at, 3))),
            mip_lod_bias: ((bits(w[2], 0, 14) << 18) as i32 >> 18) as f32 / 256.0,
            max_anisotropy: 1 << bits(w[0], 9, 3).min(4),
            comparison: bits(w[0], 12, 3) + 1,

            border: bits(w[3], 30, 2) % 3,
            min_lod,
            max_lod,
        }
    }
}

#[cfg(test)]
mod Tests {
    use super::StaticSampler;

    #[test]
    fn mip_none_clamps_to_min_lod_not_zero() {
        let w = [0, 896 | (3072 << 12), 0, 0];
        let s = StaticSampler::from_words(w);
        assert_eq!(s.min_lod, 3.5);
        assert_eq!(s.max_lod, 3.5);

        for mip in [1u32, 2] {
            let s = StaticSampler::from_words([0, 896 | (3072 << 12), mip << 26, 0]);
            assert_eq!(s.min_lod, 3.5);
            assert_eq!(s.max_lod, 12.0);
        }
    }

    #[test]
    fn anisotropic_filter_emits_mip_point_and_mip_linear() {
        for mip in [0u32, 1] {
            let s = StaticSampler::from_words([0, 0, (2 << 20) | (mip << 26), 0]);
            assert_eq!(s.filter, 0x54);
        }

        let s = StaticSampler::from_words([0, 0, (3 << 22) | (2 << 26), 0]);
        assert_eq!(s.filter, 0x55);

        let s = StaticSampler::from_words([1 << 29, 0, (2 << 20) | (1 << 26), 0]);
        assert_eq!(s.filter, 0x154);

        let s = StaticSampler::from_words([2 << 29, 0, (2 << 20) | (2 << 26), 0]);
        assert_eq!(s.filter, 0x1D5);
    }
}
