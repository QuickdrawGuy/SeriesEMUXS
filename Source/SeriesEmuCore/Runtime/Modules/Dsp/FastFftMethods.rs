use super::*;

pub(in crate::Runtime::Modules::Dsp) const E_POINTER: HRESULT = 0x8000_4003_u32 as i32;

pub(in crate::Runtime::Modules::Dsp) const E_OUTOFMEMORY: HRESULT = 0x8007_000E_u32 as i32;

pub(in crate::Runtime::Modules::Dsp) const CONVOLUTION: u32 = 1;

pub(in crate::Runtime::Modules::Dsp) const STEREO_OPTIONS: u32 = 2 | 8;

pub(in crate::Runtime::Modules::Dsp) const NOT_FOR_CONVOLUTION: u32 = 4;

pub(in crate::Runtime::Modules::Dsp) const BLOCK_SIZE: usize = 1024;

pub(in crate::Runtime::Modules::Dsp) const FFT_SIZE: usize = 2048;

pub(in crate::Runtime::Modules::Dsp) const HALF_BINS: usize = 1024;

pub(in crate::Runtime::Modules::Dsp) const REAL_FFT_M: usize = FFT_SIZE / 2;

pub(in crate::Runtime::Modules::Dsp) const REAL_FFT_HALF: usize = REAL_FFT_M / 2;

pub(in crate::Runtime::Modules::Dsp) const IR_SENTINEL: u32 = 0xFFFF_ACE1;

pub(in crate::Runtime::Modules::Dsp) const IFFT_SCALE: f32 = 2.0 / (FFT_SIZE as f32);

pub(in crate::Runtime::Modules::Dsp) fn convolve_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let v = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            
            .ok();
        !matches!(v.as_deref().map(str::trim), Some("0"))
    })
}

pub(in crate::Runtime::Modules::Dsp) fn extra_gain() -> f32 {
    static GAIN: OnceLock<f32> = OnceLock::new();
    *GAIN.get_or_init(|| {
        Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            
            .ok()
            .and_then(|s| s.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite() && *v >= 0.0)
            .map(|g| g / 2.0)
            .unwrap_or(1.0)
    })
}

pub(in crate::Runtime::Modules::Dsp) struct FastFft {
    pub(in crate::Runtime::Modules::Dsp) rev: [u16; REAL_FFT_M],
    pub(in crate::Runtime::Modules::Dsp) stage_cos: Vec<f32>,
    pub(in crate::Runtime::Modules::Dsp) stage_sin_fwd: Vec<f32>,
    pub(in crate::Runtime::Modules::Dsp) stage_sin_inv: Vec<f32>,
    pub(in crate::Runtime::Modules::Dsp) stage_off: [usize; 10],
    pub(in crate::Runtime::Modules::Dsp) r_cos: [f32; REAL_FFT_HALF],
    pub(in crate::Runtime::Modules::Dsp) r_sin: [f32; REAL_FFT_HALF],
    #[cfg(target_arch = "x86_64")]
    pub(in crate::Runtime::Modules::Dsp) has_avx2_fma: bool,
}

pub(in crate::Runtime::Modules::Dsp) static FAST_FFT: OnceLock<FastFft> = OnceLock::new();

pub(in crate::Runtime::Modules::Dsp) fn fast_fft() -> &'static FastFft {
    FAST_FFT.get_or_init(|| {
        let bits = REAL_FFT_M.trailing_zeros();
        let mut rev = [0u16; REAL_FFT_M];
        for (i, slot) in rev.iter_mut().enumerate() {
            *slot = (i.reverse_bits() >> (usize::BITS - bits)) as u16;
        }
        let mut stage_cos = Vec::with_capacity(REAL_FFT_M);
        let mut stage_sin_fwd = Vec::with_capacity(REAL_FFT_M);
        let mut stage_sin_inv = Vec::with_capacity(REAL_FFT_M);
        let mut stage_off = [0usize; 10];
        for (s, off) in stage_off.iter_mut().enumerate() {
            *off = stage_cos.len();
            let len = 2usize << s;
            let half = len / 2;
            for k in 0..half {
                let a = -2.0 * std::f64::consts::PI * k as f64 / len as f64;
                let (s_val, c_val) = a.sin_cos();
                stage_cos.push(c_val as f32);
                stage_sin_fwd.push(s_val as f32);
                stage_sin_inv.push((-s_val) as f32);
            }
        }
        let mut r_cos = [0f32; REAL_FFT_HALF];
        let mut r_sin = [0f32; REAL_FFT_HALF];
        for k in 0..REAL_FFT_HALF {
            let a = -2.0 * std::f64::consts::PI * k as f64 / FFT_SIZE as f64;
            let (s_val, c_val) = a.sin_cos();
            r_cos[k] = c_val as f32;
            r_sin[k] = s_val as f32;
        }
        FastFft {
            rev,
            stage_cos,
            stage_sin_fwd,
            stage_sin_inv,
            stage_off,
            r_cos,
            r_sin,
            #[cfg(target_arch = "x86_64")]
            has_avx2_fma: std::arch::is_x86_feature_detected!("avx2")
                && std::arch::is_x86_feature_detected!("fma"),
        }
    })
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
pub(in crate::Runtime::Modules::Dsp) unsafe fn fft_stage_avx2(
    re: &mut [f32; REAL_FFT_M],
    im: &mut [f32; REAL_FFT_M],
    len: usize,
    w_cos: &[f32],
    w_sin: &[f32],
) {
    use std::arch::x86_64::*;
    let half = len / 2;
    debug_assert!(half >= 8 && half.is_multiple_of(8));
    let mut start = 0;
    while start < REAL_FFT_M {
        let mut k = 0;
        while k < half {
            // SAFETY: `start + k + half + 8 <= REAL_FFT_M` and `k + 8 <= half`.
            unsafe {
                let wr = _mm256_loadu_ps(w_cos.as_ptr().add(k));
                let wi = _mm256_loadu_ps(w_sin.as_ptr().add(k));
                let a = start + k;
                let b = a + half;
                let ar = _mm256_loadu_ps(re.as_ptr().add(a));
                let ai = _mm256_loadu_ps(im.as_ptr().add(a));
                let br = _mm256_loadu_ps(re.as_ptr().add(b));
                let bi = _mm256_loadu_ps(im.as_ptr().add(b));
                let tr = _mm256_fmsub_ps(br, wr, _mm256_mul_ps(bi, wi));
                let ti = _mm256_fmadd_ps(br, wi, _mm256_mul_ps(bi, wr));
                _mm256_storeu_ps(re.as_mut_ptr().add(a), _mm256_add_ps(ar, tr));
                _mm256_storeu_ps(im.as_mut_ptr().add(a), _mm256_add_ps(ai, ti));
                _mm256_storeu_ps(re.as_mut_ptr().add(b), _mm256_sub_ps(ar, tr));
                _mm256_storeu_ps(im.as_mut_ptr().add(b), _mm256_sub_ps(ai, ti));
            }
            k += 8;
        }
        start += len;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
pub(in crate::Runtime::Modules::Dsp) unsafe fn mac_bins_avx2(
    yr: &mut [f32; HALF_BINS],
    yi: &mut [f32; HALF_BINS],
    xr: &[f32],
    xi: &[f32],
    hr: &[f32],
    hi: &[f32],
) {
    use std::arch::x86_64::*;
    debug_assert!(
        xr.len() == HALF_BINS
            && xi.len() == HALF_BINS
            && hr.len() == HALF_BINS
            && hi.len() == HALF_BINS
    );
    let mut bin = 0;
    while bin < HALF_BINS {
        // SAFETY: all slices have exact length `HALF_BINS = 1024`, a multiple of 8.
        unsafe {
            let xrv = _mm256_loadu_ps(xr.as_ptr().add(bin));
            let xiv = _mm256_loadu_ps(xi.as_ptr().add(bin));
            let hrv = _mm256_loadu_ps(hr.as_ptr().add(bin));
            let hiv = _mm256_loadu_ps(hi.as_ptr().add(bin));
            let mut yrv = _mm256_loadu_ps(yr.as_ptr().add(bin));
            let mut yiv = _mm256_loadu_ps(yi.as_ptr().add(bin));
            yrv = _mm256_fmadd_ps(xrv, hrv, yrv);
            yrv = _mm256_fnmadd_ps(xiv, hiv, yrv);
            yiv = _mm256_fmadd_ps(xrv, hiv, yiv);
            yiv = _mm256_fmadd_ps(xiv, hrv, yiv);
            _mm256_storeu_ps(yr.as_mut_ptr().add(bin), yrv);
            _mm256_storeu_ps(yi.as_mut_ptr().add(bin), yiv);
        }
        bin += 8;
    }
}

impl FastFft {
    pub(in crate::Runtime::Modules::Dsp) fn run_1024(&self, re: &mut [f32; REAL_FFT_M], im: &mut [f32; REAL_FFT_M], inverse: bool) {
        for i in 0..REAL_FFT_M {
            let j = self.rev[i] as usize;
            if i < j {
                re.swap(i, j);
                im.swap(i, j);
            }
        }

        for start in (0..REAL_FFT_M).step_by(2) {
            let (a, b) = (start, start + 1);
            let (ar, ai, br, bi) = (re[a], im[a], re[b], im[b]);
            re[a] = ar + br;
            im[a] = ai + bi;
            re[b] = ar - br;
            im[b] = ai - bi;
        }

        if inverse {
            for start in (0..REAL_FFT_M).step_by(4) {
                let (r0, i0, r2, i2) = (re[start], im[start], re[start + 2], im[start + 2]);
                re[start] = r0 + r2;
                im[start] = i0 + i2;
                re[start + 2] = r0 - r2;
                im[start + 2] = i0 - i2;

                let (r1, i1, r3, i3) = (re[start + 1], im[start + 1], re[start + 3], im[start + 3]);
                re[start + 1] = r1 - i3;
                im[start + 1] = i1 + r3;
                re[start + 3] = r1 + i3;
                im[start + 3] = i1 - r3;
            }
        } else {
            for start in (0..REAL_FFT_M).step_by(4) {
                let (r0, i0, r2, i2) = (re[start], im[start], re[start + 2], im[start + 2]);
                re[start] = r0 + r2;
                im[start] = i0 + i2;
                re[start + 2] = r0 - r2;
                im[start + 2] = i0 - i2;

                let (r1, i1, r3, i3) = (re[start + 1], im[start + 1], re[start + 3], im[start + 3]);
                re[start + 1] = r1 + i3;
                im[start + 1] = i1 - r3;
                re[start + 3] = r1 - i3;
                im[start + 3] = i1 + r3;
            }
        }
        let stage_sin = if inverse {
            &self.stage_sin_inv
        } else {
            &self.stage_sin_fwd
        };

        {
            let off = self.stage_off[2];
            let wc = &self.stage_cos[off..off + 4];
            let ws = &stage_sin[off..off + 4];
            for start in (0..REAL_FFT_M).step_by(8) {
                for k in 0..4 {
                    let (wr, wi) = (wc[k], ws[k]);
                    let (a, b) = (start + k, start + k + 4);
                    let (br, bi) = (re[b] * wr - im[b] * wi, re[b] * wi + im[b] * wr);
                    re[b] = re[a] - br;
                    im[b] = im[a] - bi;
                    re[a] += br;
                    im[a] += bi;
                }
            }
        }

        for s in 3..10 {
            let len = 2usize << s;
            let half = len / 2;
            let off = self.stage_off[s];
            let wc = &self.stage_cos[off..off + half];
            let ws = &stage_sin[off..off + half];
            #[cfg(target_arch = "x86_64")]
            if self.has_avx2_fma {
                // SAFETY: `has_avx2_fma` checked via `is_x86_feature_detected!`.
                unsafe { fft_stage_avx2(re, im, len, wc, ws) };
                continue;
            }
            for start in (0..REAL_FFT_M).step_by(len) {
                for k in 0..half {
                    let (wr, wi) = (wc[k], ws[k]);
                    let (a, b) = (start + k, start + k + half);
                    let (br, bi) = (re[b] * wr - im[b] * wi, re[b] * wi + im[b] * wr);
                    re[b] = re[a] - br;
                    im[b] = im[a] - bi;
                    re[a] += br;
                    im[a] += bi;
                }
            }
        }
    }

    pub(in crate::Runtime::Modules::Dsp) fn real_forward_2048(
        &self,
        input: &[f32],
        re: &mut [f32; REAL_FFT_M],
        im: &mut [f32; REAL_FFT_M],
        out_re: &mut [f32],
        out_im: &mut [f32],
    ) {
        for k in 0..REAL_FFT_HALF {
            let even = input[2 * k];
            let odd = input[2 * k + 1];
            re[k] = if even.is_finite() { even } else { 0.0 };
            im[k] = if odd.is_finite() { odd } else { 0.0 };
        }
        re[REAL_FFT_HALF..].fill(0.0);
        im[REAL_FFT_HALF..].fill(0.0);
        self.run_1024(re, im, false);
        out_re[0] = re[0] + im[0];
        out_im[0] = 0.0;
        out_re[REAL_FFT_HALF] = re[REAL_FFT_HALF];
        out_im[REAL_FFT_HALF] = -im[REAL_FFT_HALF];
        for k in 1..REAL_FFT_HALF {
            let j = REAL_FFT_M - k;
            let (rk, ik, rj, ij) = (re[k], im[k], re[j], im[j]);
            let er = 0.5 * (rk + rj);
            let ei = 0.5 * (ik - ij);
            let or = 0.5 * (ik + ij);
            let oi = 0.5 * (rj - rk);
            let (wr, wi) = (self.r_cos[k], self.r_sin[k]);
            let tr = or * wr - oi * wi;
            let ti = or * wi + oi * wr;
            out_re[k] = er + tr;
            out_im[k] = ei + ti;
            out_re[j] = er - tr;
            out_im[j] = ti - ei;
        }
    }

    pub(in crate::Runtime::Modules::Dsp) fn real_inverse_2048_second_half(
        &self,
        yr: &[f32; HALF_BINS],
        yi: &[f32; HALF_BINS],
        z_re: &mut [f32; REAL_FFT_M],
        z_im: &mut [f32; REAL_FFT_M],
        output: &mut [f32],
        gains: [f32; 2],
        scale_mul: f32,
    ) {
        z_re[0] = 0.5 * yr[0];
        z_im[0] = 0.5 * yr[0];
        z_re[REAL_FFT_HALF] = yr[REAL_FFT_HALF];
        z_im[REAL_FFT_HALF] = -yi[REAL_FFT_HALF];
        for k in 1..REAL_FFT_HALF {
            let j = REAL_FFT_M - k;
            let (rk, ik, rj, ij) = (yr[k], yi[k], yr[j], yi[j]);
            let er = 0.5 * (rk + rj);
            let ei = 0.5 * (ik - ij);
            let dr = 0.5 * (rk - rj);
            let di = 0.5 * (ik + ij);
            let (wr, wi) = (self.r_cos[k], self.r_sin[k]);
            let or = dr * wr + di * wi;
            let oi = di * wr - dr * wi;
            z_re[k] = er - oi;
            z_im[k] = ei + or;
            z_re[j] = er + oi;
            z_im[j] = or - ei;
        }
        self.run_1024(z_re, z_im, true);

        let base_scale = 2.0 * IFFT_SCALE * scale_mul;
        let gain_start = gains[0];
        let gain_step = (gains[1] - gains[0]) / (BLOCK_SIZE as f32);
        for i in 0..REAL_FFT_HALF {
            let idx = 2 * i;
            let g0 = gain_start + gain_step * (idx as f32);
            let g1 = gain_start + gain_step * ((idx + 1) as f32);
            output[idx] = z_re[REAL_FFT_HALF + i] * base_scale * g0;
            output[idx + 1] = z_im[REAL_FFT_HALF + i] * base_scale * g1;
        }
    }
}

pub(in crate::Runtime::Modules::Dsp) struct Scratch {
    pub(in crate::Runtime::Modules::Dsp) re: [f32; REAL_FFT_M],
    pub(in crate::Runtime::Modules::Dsp) im: [f32; REAL_FFT_M],
    pub(in crate::Runtime::Modules::Dsp) yr: [f32; HALF_BINS],
    pub(in crate::Runtime::Modules::Dsp) yi: [f32; HALF_BINS],
}

pub(in crate::Runtime::Modules::Dsp) struct ConvolutionState {
    pub(in crate::Runtime::Modules::Dsp) h_re: Vec<f32>,
    pub(in crate::Runtime::Modules::Dsp) h_im: Vec<f32>,
    pub(in crate::Runtime::Modules::Dsp) h_nonzero: Vec<bool>,
    pub(in crate::Runtime::Modules::Dsp) num_partitions: usize,
    pub(in crate::Runtime::Modules::Dsp) x_re: Vec<f32>,
    pub(in crate::Runtime::Modules::Dsp) x_im: Vec<f32>,
    pub(in crate::Runtime::Modules::Dsp) x_nonzero: Vec<bool>,
    pub(in crate::Runtime::Modules::Dsp) ring_head: usize,
    pub(in crate::Runtime::Modules::Dsp) quiet: usize,
    pub(in crate::Runtime::Modules::Dsp) scratch: Box<Scratch>,
}

impl ConvolutionState {
    pub(in crate::Runtime::Modules::Dsp) fn from_desc(desc: &StreamDesc) -> Option<Self> {
        let (kind, frames, channels, ir_floats, ir) = (
            desc.kind,
            desc.frames,
            desc.channels,
            desc.ir_floats,
            desc.ir,
        );
        if kind != CONVOLUTION || channels != 1 || frames != BLOCK_SIZE as u32 || ir.is_null() {
            return None;
        }
        let mut num_partitions = (ir_floats as usize) / FFT_SIZE;
        if num_partitions == 0 {
            return None;
        }
        // SAFETY: `ir` is non-null and the title provides at least `ir_floats` f32 values.
        let ir_slice = unsafe { std::slice::from_raw_parts(ir, num_partitions * FFT_SIZE) };
        if ir_slice[(num_partitions - 1) * FFT_SIZE].to_bits() == IR_SENTINEL {
            num_partitions -= 1;
        }
        if num_partitions == 0 {
            return None;
        }
        let mut h_re = vec![0.0f32; num_partitions * HALF_BINS];
        let mut h_im = vec![0.0f32; num_partitions * HALF_BINS];
        let mut h_nonzero = vec![false; num_partitions];
        for p in 0..num_partitions {
            let part = &ir_slice[p * FFT_SIZE..(p + 1) * FFT_SIZE];
            let base = p * HALF_BINS;
            let mut nz = false;
            for b in 0..HALF_BINS {
                let r = part[2 * b];
                let i = part[2 * b + 1];
                let r = if r.is_finite() { r } else { 0.0 };
                let i = if i.is_finite() { i } else { 0.0 };
                h_re[base + b] = r;
                h_im[base + b] = i;
                nz |= r != 0.0 || i != 0.0;
            }
            h_nonzero[p] = nz;
        }
        Some(Self {
            h_re,
            h_im,
            h_nonzero,
            num_partitions,
            x_re: vec![0.0f32; num_partitions * HALF_BINS],
            x_im: vec![0.0f32; num_partitions * HALF_BINS],
            x_nonzero: vec![false; num_partitions],
            ring_head: 0,
            quiet: usize::MAX,
            scratch: Box::new(Scratch {
                re: [0.0; REAL_FFT_M],
                im: [0.0; REAL_FFT_M],
                yr: [0.0; HALF_BINS],
                yi: [0.0; HALF_BINS],
            }),
        })
    }

    pub(in crate::Runtime::Modules::Dsp) fn process(&mut self, input: &[f32], output: &mut [f32], gains: [f32; 2]) {
        let silent = input.iter().all(|&v| v.abs() < 1e-15 || !v.is_finite());
        self.quiet = if silent {
            self.quiet.saturating_add(1)
        } else {
            0
        };
        let head = self.ring_head;
        let head_offset = head * HALF_BINS;
        let fft = fast_fft();
        if silent {
            if self.x_nonzero[head] {
                self.x_re[head_offset..head_offset + HALF_BINS].fill(0.0);
                self.x_im[head_offset..head_offset + HALF_BINS].fill(0.0);
                self.x_nonzero[head] = false;
            }
            if self.quiet >= self.num_partitions {
                self.ring_head = (head + 1) % self.num_partitions;
                output.fill(0.0);
                return;
            }
        } else {
            fft.real_forward_2048(
                input,
                &mut self.scratch.re,
                &mut self.scratch.im,
                &mut self.x_re[head_offset..head_offset + HALF_BINS],
                &mut self.x_im[head_offset..head_offset + HALF_BINS],
            );
            self.x_nonzero[head] = true;
        }

        self.scratch.yr.fill(0.0);
        self.scratch.yi.fill(0.0);
        let mut any_term = false;
        for k in 0..self.num_partitions {
            if !self.h_nonzero[k] {
                continue;
            }
            let slot = (head + self.num_partitions - k) % self.num_partitions;
            if !self.x_nonzero[slot] {
                continue;
            }
            any_term = true;
            let x_off = slot * HALF_BINS;
            let h_off = k * HALF_BINS;
            let xr = &self.x_re[x_off..x_off + HALF_BINS];
            let xi = &self.x_im[x_off..x_off + HALF_BINS];
            let hr = &self.h_re[h_off..h_off + HALF_BINS];
            let hi = &self.h_im[h_off..h_off + HALF_BINS];
            #[cfg(target_arch = "x86_64")]
            if fft.has_avx2_fma {
                // SAFETY: `has_avx2_fma` checked via `is_x86_feature_detected!`.
                unsafe {
                    mac_bins_avx2(&mut self.scratch.yr, &mut self.scratch.yi, xr, xi, hr, hi);
                }
                continue;
            }
            for b in 0..HALF_BINS {
                self.scratch.yr[b] += xr[b] * hr[b] - xi[b] * hi[b];
                self.scratch.yi[b] += xr[b] * hi[b] + xi[b] * hr[b];
            }
        }

        self.ring_head = (head + 1) % self.num_partitions;
        if !any_term {
            output.fill(0.0);
            return;
        }
        fft.real_inverse_2048_second_half(
            &self.scratch.yr,
            &self.scratch.yi,
            &mut self.scratch.re,
            &mut self.scratch.im,
            output,
            gains,
            extra_gain(),
        );
    }
}

pub struct Dsp {
    pub(in crate::Runtime::Modules::Dsp) max_streams: u32,
    pub(in crate::Runtime::Modules::Dsp) active: AtomicU32,
}

#[repr(C, packed)]
pub struct StreamDesc {
    pub(in crate::Runtime::Modules::Dsp) kind: u32,
    pub(in crate::Runtime::Modules::Dsp) options: u32,
    pub(in crate::Runtime::Modules::Dsp) frames: u32,
    pub(in crate::Runtime::Modules::Dsp) channels: u32,
    pub(in crate::Runtime::Modules::Dsp) ir_floats: u32,
    pub(in crate::Runtime::Modules::Dsp) ir: *const f32,
}

#[repr(C)]
pub struct Status {
    pub(in crate::Runtime::Modules::Dsp) submitted: u32,
    pub(in crate::Runtime::Modules::Dsp) completed: u32,
    pub(in crate::Runtime::Modules::Dsp) reserved: u32,
    pub(in crate::Runtime::Modules::Dsp) result: HRESULT,
}

pub struct Stream {
    pub(in crate::Runtime::Modules::Dsp) dsp: *mut Dsp,
    pub(in crate::Runtime::Modules::Dsp) frames: u32,
    pub(in crate::Runtime::Modules::Dsp) channels: u32,
    pub(in crate::Runtime::Modules::Dsp) status: Box<Status>,
    pub(in crate::Runtime::Modules::Dsp) convolution: Option<ConvolutionState>,
}
