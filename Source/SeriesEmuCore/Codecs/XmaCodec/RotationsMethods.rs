use super::*;

impl Rotations {
    pub(in crate::Codecs::XmaCodec) fn new(n: usize) -> Rotations {
        let m = n / 2;
        let (pre_re, pre_im) = (0..m)
            .map(|k| {
                let (s, c) = (-std::f64::consts::PI * k as f64 / n as f64).sin_cos();
                (c, s)
            })
            .unzip();
        let (post_re, post_im) = (0..m)
            .map(|k| {
                let (s, c) =
                    (-std::f64::consts::PI * (4 * k + 1) as f64 / (4 * n) as f64).sin_cos();
                (c, s)
            })
            .unzip();

        let mut reversed: Vec<u16> = (0..m as u16).collect();
        let mut j = 0;
        for i in 1..m {
            let mut bit = m >> 1;
            while j & bit != 0 {
                j ^= bit;
                bit >>= 1;
            }
            j |= bit;
            if i < j {
                reversed.swap(i, j);
            }
        }
        let mut twiddle_re = Vec::with_capacity(m.saturating_sub(1));
        let mut twiddle_im = Vec::with_capacity(m.saturating_sub(1));
        let mut len = 2;
        while len <= m {
            let (ws, wc) = (-2.0 * std::f64::consts::PI / len as f64).sin_cos();
            let (mut cr, mut ci) = (1.0, 0.0);
            for _ in 0..len / 2 {
                twiddle_re.push(cr);
                twiddle_im.push(ci);
                (cr, ci) = (cr * wc - ci * ws, cr * ws + ci * wc);
            }
            len <<= 1;
        }
        Rotations {
            pre_re,
            pre_im,
            post_re,
            post_im,
            reversed,
            twiddle_re,
            twiddle_im,
        }
    }

    pub(in crate::Codecs::XmaCodec) fn butterflies(&self, re: &mut [f64], im: &mut [f64]) {
        let m = re.len().min(im.len());
        let mut len = 2;
        while len <= m {
            let half = len / 2;
            let wr = &self.twiddle_re[half - 1..][..half];
            let wi = &self.twiddle_im[half - 1..][..half];
            let blocks = re[..m]
                .chunks_exact_mut(len)
                .zip(im[..m].chunks_exact_mut(len));
            for (re, im) in blocks {
                let (are, bre) = re.split_at_mut(half);
                let (aim, bim) = im.split_at_mut(half);
                butterfly_block(are, aim, bre, bim, wr, wi);
            }
            len <<= 1;
        }
    }
}

#[inline(always)]
pub(in crate::Codecs::XmaCodec) fn butterfly_block(
    are: &mut [f64],
    aim: &mut [f64],
    bre: &mut [f64],
    bim: &mut [f64],
    wr: &[f64],
    wi: &[f64],
) {
    let lanes = are
        .iter_mut()
        .zip(aim)
        .zip(bre.iter_mut().zip(bim))
        .zip(wr.iter().zip(wi));
    for (((ar, ai), (br, bi)), (&cr, &ci)) in lanes {
        let (tr, ti) = (*br * cr - *bi * ci, *br * ci + *bi * cr);
        (*br, *bi) = (*ar - tr, *ai - ti);
        (*ar, *ai) = (*ar + tr, *ai + ti);
    }
}

pub(in crate::Codecs::XmaCodec) fn rotations() -> &'static [Rotations; 3] {
    static ROTATIONS: OnceLock<[Rotations; 3]> = OnceLock::new();
    ROTATIONS.get_or_init(|| {
        [
            Rotations::new(128),
            Rotations::new(256),
            Rotations::new(512),
        ]
    })
}

pub(in crate::Codecs::XmaCodec) const QUANT_MIN: i32 = -64;

pub(in crate::Codecs::XmaCodec) const QUANT_LEN: usize = 320;

pub(in crate::Codecs::XmaCodec) fn quant_table() -> &'static [f32; QUANT_LEN] {
    static QUANT: OnceLock<[f32; QUANT_LEN]> = OnceLock::new();
    QUANT.get_or_init(|| std::array::from_fn(|i| 10f32.powf((i as i32 + QUANT_MIN) as f32 / 20.0)))
}

pub(in crate::Codecs::XmaCodec) fn sine_window(n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| ((i as f64 + 0.5) * std::f64::consts::PI / (2.0 * n as f64)).sin() as f32)
        .collect()
}

#[derive(Clone)]
pub(in crate::Codecs::XmaCodec) struct Channel {
    pub(in crate::Codecs::XmaCodec) prev_block_len: usize,
    pub(in crate::Codecs::XmaCodec) transmit_coefs: bool,
    pub(in crate::Codecs::XmaCodec) num_subframes: usize,
    pub(in crate::Codecs::XmaCodec) subframe_len: [usize; MAX_SUBFRAMES],
    pub(in crate::Codecs::XmaCodec) cur_subframe: usize,
    pub(in crate::Codecs::XmaCodec) decoded_samples: usize,
    pub(in crate::Codecs::XmaCodec) quant_step: i32,
    pub(in crate::Codecs::XmaCodec) reuse_sf: bool,
    pub(in crate::Codecs::XmaCodec) scale_factor_step: i32,
    pub(in crate::Codecs::XmaCodec) max_scale_factor: i32,
    pub(in crate::Codecs::XmaCodec) saved_scale_factors: [[i32; MAX_BANDS]; 2],
    pub(in crate::Codecs::XmaCodec) scale_factor_idx: usize,

    pub(in crate::Codecs::XmaCodec) scale_factors: usize,
    pub(in crate::Codecs::XmaCodec) table_idx: usize,
    pub(in crate::Codecs::XmaCodec) num_vec_coeffs: usize,
    pub(in crate::Codecs::XmaCodec) coeffs: [f32; FRAME_SAMPLES],

    pub(in crate::Codecs::XmaCodec) out: [f32; FRAME_SAMPLES + FRAME_SAMPLES / 2],
}

impl Channel {
    pub(in crate::Codecs::XmaCodec) fn new() -> Self {
        Channel {
            prev_block_len: FRAME_SAMPLES,
            transmit_coefs: false,
            num_subframes: 0,
            subframe_len: [0; MAX_SUBFRAMES],
            cur_subframe: 0,
            decoded_samples: 0,
            quant_step: 0,
            reuse_sf: false,
            scale_factor_step: 1,
            max_scale_factor: 0,
            saved_scale_factors: [[0; MAX_BANDS]; 2],
            scale_factor_idx: 0,
            scale_factors: 0,
            table_idx: 0,
            num_vec_coeffs: 0,
            coeffs: [0.0; FRAME_SAMPLES],
            out: [0.0; FRAME_SAMPLES + FRAME_SAMPLES / 2],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Carry {
    pub block_len: [u16; 2],

    pub samples: Vec<i16>,
}

#[derive(Clone)]
pub struct Decoder {
    pub(in crate::Codecs::XmaCodec) channels: usize,
    pub(in crate::Codecs::XmaCodec) num_sfb: [usize; BLOCK_SIZES],
    pub(in crate::Codecs::XmaCodec) sfb_offsets: [[usize; MAX_BANDS + 1]; BLOCK_SIZES],
    pub(in crate::Codecs::XmaCodec) sf_offsets: [[[usize; MAX_BANDS]; BLOCK_SIZES]; BLOCK_SIZES],
    pub(in crate::Codecs::XmaCodec) ch: [Channel; 2],

    pub(in crate::Codecs::XmaCodec) subframe_len: usize,
    pub(in crate::Codecs::XmaCodec) channels_for_cur_subframe: usize,
    pub(in crate::Codecs::XmaCodec) channel_indexes: [usize; 2],
    pub(in crate::Codecs::XmaCodec) num_bands: usize,
    pub(in crate::Codecs::XmaCodec) table_idx: usize,
    pub(in crate::Codecs::XmaCodec) esc_len: u32,
    pub(in crate::Codecs::XmaCodec) transmit_num_vec_coeffs: bool,
    pub(in crate::Codecs::XmaCodec) transform: bool,
    pub(in crate::Codecs::XmaCodec) transform_band: [bool; MAX_BANDS],
    pub(in crate::Codecs::XmaCodec) parsed_all_subframes: bool,
}
