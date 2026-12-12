use super::{LOW, Lane, ModelTable, NONE, ROUND_BYTES, Tables};
use std::arch::x86_64::*;

#[cfg(test)]
pub(super) static COUNTS: [std::sync::atomic::AtomicU64; 3] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 3];

pub(super) fn usable() -> bool {
    std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("popcnt")
}

#[derive(Clone, Copy)]
struct V(__m256i, __m256i);

#[target_feature(enable = "avx2")]
#[inline]
fn load(a: &[u32; 16]) -> V {
    // SAFETY: `a` holds 16 contiguous `u32` values; unaligned 256-bit loads are in bounds.
    unsafe {
        V(
            _mm256_loadu_si256(a.as_ptr().cast()),
            _mm256_loadu_si256(a.as_ptr().add(8).cast()),
        )
    }
}

#[target_feature(enable = "avx2")]
#[inline]
fn store(a: &mut [u32; 16], v: V) {
    // SAFETY: `a` holds 16 contiguous `u32` values; unaligned 256-bit stores are in bounds.
    unsafe {
        _mm256_storeu_si256(a.as_mut_ptr().cast(), v.0);
        _mm256_storeu_si256(a.as_mut_ptr().add(8).cast(), v.1);
    }
}

macro_rules! each {
    ($f:expr, $($a:expr),*) => {
        V($f($($a.0),*), $f($($a.1),*))
    };
}

#[target_feature(enable = "avx2")]
#[inline]
fn splat(v: u32) -> V {
    let v = _mm256_set1_epi32(v as i32);
    V(v, v)
}

#[target_feature(enable = "avx2")]
#[inline]
fn mask(bits: u32) -> V {
    let lo = _mm256_setr_epi32(1, 2, 4, 8, 16, 32, 64, 128);
    let hi = _mm256_setr_epi32(256, 512, 1024, 2048, 4096, 8192, 16384, 32768);
    let b = _mm256_set1_epi32(bits as i32);
    V(
        _mm256_cmpeq_epi32(_mm256_and_si256(b, lo), lo),
        _mm256_cmpeq_epi32(_mm256_and_si256(b, hi), hi),
    )
}

#[target_feature(enable = "avx2")]
#[inline]
fn bits(v: V) -> u32 {
    let lo = _mm256_movemask_ps(_mm256_castsi256_ps(v.0)) as u32;
    let hi = _mm256_movemask_ps(_mm256_castsi256_ps(v.1)) as u32;
    lo | (hi << 8)
}

#[target_feature(enable = "avx2")]
#[inline]
fn select(a: V, b: V, m: V) -> V {
    V(
        _mm256_blendv_epi8(a.0, b.0, m.0),
        _mm256_blendv_epi8(a.1, b.1, m.1),
    )
}

static RANKS: [[u8; 8]; 256] = {
    let mut t = [[0x80u8; 8]; 256];
    let mut m = 0usize;
    while m < 256 {
        let mut j = 0usize;
        let mut rank = 0u8;
        while j < 8 {
            if ((m >> j) & 1) != 0 {
                t[m][j] = rank;
                rank += 1;
            }
            j += 1;
        }
        m += 1;
    }
    t
};

static LOWEST: [[u8; 256]; 9] = {
    let mut t = [[0u8; 256]; 9];
    let mut k = 0usize;
    while k <= 8 {
        let mut m = 0usize;
        while m < 256 {
            let mut j = 0usize;
            let mut kept = 0usize;
            let mut v = 0u8;
            while j < 8 {
                if ((m >> j) & 1) != 0 && kept < k {
                    v |= 1u8 << j;
                    kept += 1;
                }
                j += 1;
            }
            t[k][m] = v;
            m += 1;
        }
        k += 1;
    }
    t
};

#[inline(always)]
fn lowest(bits: u32, k: u32) -> u32 {
    let lo = bits & 0xff;
    let c = lo.count_ones();
    let in_lo = u32::from(LOWEST[k as usize][lo as usize]);
    let hi_idx = ((bits >> 8) & 0xff) as usize;
    let both = lo | (u32::from(LOWEST[k.saturating_sub(c) as usize][hi_idx]) << 8);
    if c >= k { in_lo } else { both }
}

#[target_feature(enable = "avx2")]
#[inline]
fn load16(a: &[u16; 16]) -> __m256i {
    // SAFETY: `a` holds 16 contiguous `u16` values (32 bytes); unaligned load is in bounds.
    unsafe { _mm256_loadu_si256(a.as_ptr().cast()) }
}

#[target_feature(enable = "avx2")]
#[inline]
fn widen(v: __m256i) -> V {
    V(
        _mm256_cvtepu16_epi32(_mm256_castsi256_si128(v)),
        _mm256_cvtepu16_epi32(_mm256_extracti128_si256::<1>(v)),
    )
}

#[target_feature(enable = "avx2")]
#[inline]
fn bytes(v: V) -> [u8; 16] {
    let packed = _mm256_permute4x64_epi64::<0b11_01_10_00>(_mm256_packus_epi32(v.0, v.1));
    let row = _mm_packus_epi16(
        _mm256_castsi256_si128(packed),
        _mm256_extracti128_si256::<1>(packed),
    );
    let mut out = [0u8; 16];
    // SAFETY: `out` is 16 bytes; unaligned 128-bit store is in bounds.
    unsafe { _mm_storeu_si128(out.as_mut_ptr().cast(), row) };
    out
}

struct LaneModels {
    bound: [[u16; 16]; 8],
    freq: [[u16; 16]; 8],
    start: [[u16; 16]; 8],
    base: [[u16; 16]; 8],
    freq0: [u16; 16],
    start0: [u16; 16],
    base0: [u16; 16],
}

impl LaneModels {
    fn new() -> Self {
        Self {
            bound: [[0x7fff; 16]; 8],
            freq: [[0; 16]; 8],
            start: [[0; 16]; 8],
            base: [[0; 16]; 8],
            freq0: [0; 16],
            start0: [0; 16],
            base0: [0; 16],
        }
    }

    fn set(&mut self, j: usize, m: &ModelTable) {
        let e = &m.buckets;
        self.freq0[j] = e[0].eff_freq;
        self.start0[j] = e[0].eff_start;
        self.base0[j] = u16::from(e[0].base_sym);
        for b in 0..8 {
            self.bound[b][j] = e[b].last_slot ^ 0x8000;
            self.freq[b][j] = e[b].eff_freq ^ e[b + 1].eff_freq;
            self.start[b][j] = e[b].eff_start ^ e[b + 1].eff_start;
            self.base[b][j] = u16::from(e[b].base_sym ^ e[b + 1].base_sym);
        }
    }
}

#[target_feature(enable = "avx2")]
#[inline]
fn fold(v: [__m256i; 8], first: __m256i) -> __m256i {
    let a = _mm256_xor_si256(_mm256_xor_si256(v[0], v[1]), _mm256_xor_si256(v[2], v[3]));
    let b = _mm256_xor_si256(_mm256_xor_si256(v[4], v[5]), _mm256_xor_si256(v[6], v[7]));
    _mm256_xor_si256(_mm256_xor_si256(a, b), first)
}

#[target_feature(enable = "avx2")]
#[inline]
fn rans(m: &LaneModels, x: V) -> (V, V) {
    let slot = each!(_mm256_and_si256, x, splat(0xffff));
    let flip = _mm256_set1_epi16(i16::MIN);
    let slot16 = _mm256_xor_si256(
        _mm256_permute4x64_epi64::<0b11_01_10_00>(_mm256_packus_epi32(slot.0, slot.1)),
        flip,
    );
    let zero = _mm256_setzero_si256();
    let mut freq = [zero; 8];
    let mut start = [zero; 8];
    let mut base = [zero; 8];
    for b in 0..8 {
        let passed = _mm256_cmpgt_epi16(slot16, load16(&m.bound[b]));
        freq[b] = _mm256_and_si256(passed, load16(&m.freq[b]));
        start[b] = _mm256_and_si256(passed, load16(&m.start[b]));
        base[b] = _mm256_and_si256(passed, load16(&m.base[b]));
    }
    let freq = widen(fold(freq, load16(&m.freq0)));
    let start = widen(fold(start, load16(&m.start0)));
    let base = widen(fold(base, load16(&m.base0)));
    let offset = each!(_mm256_sub_epi32, slot, start);
    let q = V(
        _mm256_cvttps_epi32(_mm256_div_ps(
            _mm256_cvtepi32_ps(offset.0),
            _mm256_cvtepi32_ps(freq.0),
        )),
        _mm256_cvttps_epi32(_mm256_div_ps(
            _mm256_cvtepi32_ps(offset.1),
            _mm256_cvtepi32_ps(freq.1),
        )),
    );
    let sym = each!(_mm256_add_epi32, base, q);
    let rem = each!(_mm256_sub_epi32, offset, each!(_mm256_mullo_epi16, q, freq));
    let upper = each!(_mm256_srli_epi32::<16>, x);
    let scaled = each!(
        _mm256_or_si256,
        each!(_mm256_mullo_epi16, upper, freq),
        each!(
            _mm256_slli_epi32::<16>,
            each!(_mm256_mulhi_epu16, upper, freq)
        )
    );
    (sym, each!(_mm256_add_epi32, scaled, rem))
}

#[cfg(test)]
#[target_feature(enable = "avx2")]
unsafe fn rans_all(t: &Tables, model: u8, xs: &[u32]) -> Vec<(u32, u32)> {
    let mut models = LaneModels::new();
    for j in 0..16 {
        models.set(j, &t.models[usize::from(model)]);
    }
    let mut decoded = Vec::with_capacity(xs.len());
    for chunk in xs.chunks_exact(16) {
        let arr: &[u32; 16] = chunk.try_into().unwrap();
        let (sym, next) = rans(&models, load(arr));
        let (mut a, mut b) = ([0u32; 16], [0u32; 16]);
        store(&mut a, sym);
        store(&mut b, next);
        decoded.extend(a.into_iter().zip(b));
    }
    decoded
}

#[target_feature(enable = "avx2,popcnt")]
#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn rounds<const LANES: usize, const PER: usize, const STRIDE: usize>(
    t: &Tables,
    lanes: &mut [Lane; LANES],
    src: &[u8],
    src_pos: &mut usize,
    records: &mut [[u8; STRIDE]],
    pos: &mut usize,
    slots: &mut u32,
    most: usize,
) -> bool {
    let positions = records.len() * PER;
    if LANES == 0 || LANES > 16 || PER == 0 || STRIDE != LANES * PER || *pos >= positions {
        return false;
    }
    let live = (1u32 << LANES) - 1;
    let mut xa = [0u32; 16];
    let mut la = [0u32; 16];
    let mut lt = [0u32; 16];
    let mut oa = [0u32; 16];
    let mut ra = [0u32; 16];
    let (mut latched, mut holding, mut payload) = (0u32, 0u32, 0u32);
    let mut models = LaneModels::new();
    for (j, lane) in lanes.iter().enumerate() {
        xa[j] = lane.x;
        la[j] = lane.left;
        if lane.phase == 3 {
            payload |= 1u32 << j;
        }
        if lane.latch >= 0 {
            lt[j] = lane.latch as u32;
            latched |= 1u32 << j;
        }
        if lane.out >= 0 {
            oa[j] = lane.out as u32;
            holding |= 1u32 << j;
        }
        models.set(j, &t.models[usize::from(lane.model)]);
    }

    {
        let rec = &records[*pos / PER];
        let sub = *pos % PER;
        for j in 0..LANES {
            ra[j] = u32::from(rec[j * PER + sub]);
        }
    }
    let zero = splat(0);
    let one = splat(1);
    let sign = splat(0x8000_0000);
    let low = splat(LOW ^ 0x8000_0000);
    let payload_v = mask(payload);
    let mut rem_rounds = most;
    let mut x = load(&xa);
    let mut left = load(&la);
    let mut latch = load(&lt);
    let mut out = load(&oa);
    let mut symbols = load(&ra);
    let mut decodes = zero;
    let mut done = *slots;
    let mut next = *src_pos;
    let mut ran = false;

    while rem_rounds > 0 && src.len().saturating_sub(next) >= 16 {
        let free = !(holding & done) & live;
        let asking = free & !latched & payload;
        let fetch = lowest(asking, ROUND_BYTES as u32);
        let active = free & !(asking & !fetch);
        let deliver = active & holding;
        if (fetch | deliver) == 0 {
            break;
        }
        let taken = fetch.count_ones() as usize;
        let latch1 = if fetch != 0 {
            // SAFETY: loop condition guarantees `src.len() - next >= 16`.
            let input = unsafe { _mm_loadu_si128(src.as_ptr().add(next).cast()) };
            let ranks_lo = u64::from_le_bytes(RANKS[(fetch & 0xff) as usize]);

            let lo_count = u64::from((fetch & 0xff).count_ones());
            let ranks_hi =
                u64::from_le_bytes(RANKS[(fetch >> 8) as usize]) + 0x0101_0101_0101_0101 * lo_count;
            let spread = _mm_shuffle_epi8(input, _mm_set_epi64x(ranks_hi as i64, ranks_lo as i64));
            let fresh = V(
                _mm256_cvtepu8_epi32(spread),
                _mm256_cvtepu8_epi32(_mm_srli_si128::<8>(spread)),
            );
            select(latch, fresh, mask(fetch))
        } else {
            latch
        };

        let active_v = mask(active);
        let below = each!(_mm256_cmpeq_epi32, each!(_mm256_srli_epi32::<24>, x), zero);
        let read_v = each!(
            _mm256_and_si256,
            below,
            each!(_mm256_and_si256, active_v, payload_v)
        );
        let read = bits(read_v);
        let x1 = select(
            x,
            each!(_mm256_or_si256, each!(_mm256_slli_epi32::<8>, x), latch1),
            read_v,
        );
        let above = bits(each!(
            _mm256_cmpgt_epi32,
            each!(_mm256_xor_si256, x1, sign),
            low
        ));
        let decoded_v = mask(active & above);
        let unused = each!(
            _mm256_and_si256,
            decoded_v,
            each!(_mm256_cmpeq_epi32, each!(_mm256_slli_epi32::<16>, x1), zero)
        );
        let last = bits(each!(_mm256_cmpeq_epi32, left, one));
        if bits(unused) != 0 || (read & last) != 0 || (active & !payload & !above) != 0 {
            break;
        }
        let (sym, next_x) = rans(&models, x1);

        latch = latch1;
        latched = (latched | fetch) & !read;
        next += taken;

        left = each!(_mm256_add_epi32, left, read_v);
        if deliver != 0 {
            symbols = select(symbols, out, mask(deliver));
            holding &= !deliver;
            done |= deliver;
        }
        x = select(x1, next_x, decoded_v);
        out = select(out, sym, decoded_v);
        holding |= bits(decoded_v);

        decodes = each!(_mm256_sub_epi32, decodes, decoded_v);
        rem_rounds -= 1;
        ran = true;

        if done == live {
            let row = bytes(symbols);
            let rec = &mut records[*pos / PER];
            let sub = *pos % PER;
            for j in 0..LANES {
                rec[j * PER + sub] = row[j];
            }
            done = 0;
            *pos += 1;
            if *pos == positions {
                break;
            }
        }
    }

    #[cfg(test)]
    {
        COUNTS[0].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        COUNTS[1].fetch_add(
            (most - rem_rounds) as u64,
            std::sync::atomic::Ordering::Relaxed,
        );
    }
    if !ran {
        return false;
    }
    if done != 0 {
        let row = bytes(symbols);
        let rec = &mut records[*pos / PER];
        let sub = *pos % PER;
        for j in 0..LANES {
            if ((done >> j) & 1) != 0 {
                rec[j * PER + sub] = row[j];
            }
        }
    }
    let mut da = [0u32; 16];
    store(&mut xa, x);
    store(&mut la, left);
    store(&mut lt, latch);
    store(&mut oa, out);
    store(&mut da, decodes);
    for (j, lane) in lanes.iter_mut().enumerate() {
        lane.x = xa[j];
        lane.left = la[j];
        lane.latch = if ((latched >> j) & 1) != 0 {
            lt[j] as i16
        } else {
            NONE
        };
        lane.out = if ((holding >> j) & 1) != 0 {
            oa[j] as i16
        } else {
            NONE
        };
        lane.remaining -= da[j] as usize;
    }
    *slots = done;
    *src_pos = next;
    true
}

#[cfg(test)]
mod Tests;
