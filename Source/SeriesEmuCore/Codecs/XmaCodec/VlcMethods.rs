use super::*;

pub const PACKET_BYTES: usize = 2048;

pub(in crate::Codecs::XmaCodec) const PACKET_BITS: usize = PACKET_BYTES * 8;

pub(in crate::Codecs::XmaCodec) const HEADER_BITS: usize = 32;

pub const FRAME_SAMPLES: usize = 512;

pub const SUBFRAME_SAMPLES: usize = 128;

pub(in crate::Codecs::XmaCodec) const LENGTH_BITS: u32 = 15;

pub(in crate::Codecs::XmaCodec) const MIN_SUBFRAME: usize = SUBFRAME_SAMPLES;

pub(in crate::Codecs::XmaCodec) const BLOCK_SIZES: usize = 3;

pub(in crate::Codecs::XmaCodec) const MAX_BANDS: usize = 29;

pub(in crate::Codecs::XmaCodec) const MAX_SUBFRAMES: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Error(pub &'static str);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "XMA: {}", self.0)
    }
}

impl std::error::Error for Error {}

#[derive(Debug, Clone, Copy)]
pub struct Packet {
    pub frames: u32,
    pub first_frame_bit: u32,
    pub skip: u32,
}

pub fn packet(data: &[u8], index: usize) -> Option<Packet> {
    let start = index.checked_mul(PACKET_BYTES)?;
    let b = data.get(start..)?.get(..4)?;
    let h = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    Some(Packet {
        frames: h >> 26,
        first_frame_bit: (h >> 11) & 0x7fff,
        skip: h & 0xff,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameMeta {
    pub bits: usize,

    pub start: usize,
    pub next: Option<usize>,
}

#[derive(Debug, Clone)]
pub struct Frame {
    pub data: Vec<u8>,
    pub bits: usize,

    pub start: usize,
    pub next: Option<usize>,
}

pub(in crate::Codecs::XmaCodec) struct Cursor<'a> {
    pub(in crate::Codecs::XmaCodec) data: &'a [u8],
    pub(in crate::Codecs::XmaCodec) pos: usize,
}

impl Cursor<'_> {
    pub(in crate::Codecs::XmaCodec) fn bit(&mut self) -> Option<u32> {
        if self.pos.is_multiple_of(PACKET_BITS) {
            let previous = self.pos / PACKET_BITS;
            if previous > 0 {
                let skip = packet(self.data, previous - 1)?.skip as usize;
                self.pos = (previous + skip) * PACKET_BITS;
            }
            self.pos += HEADER_BITS;
        }
        let byte = *self.data.get(self.pos / 8)?;
        let bit = (byte >> (7 - self.pos % 8)) & 1;
        self.pos += 1;
        Some(bit as u32)
    }

    #[inline(always)]
    pub(in crate::Codecs::XmaCodec) fn bits(&mut self, n: u32) -> Option<u32> {
        if n == 0 {
            return Some(0);
        }
        let in_packet = self.pos % PACKET_BITS;
        if n <= 24
            && in_packet > 0
            && in_packet + (n as usize) <= PACKET_BITS
            && let Some(chunk) = self.data.get((self.pos >> 3)..(self.pos >> 3) + 4)
        {
            let shift = self.pos & 7;
            let raw = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
            self.pos += n as usize;
            return Some((raw << shift) >> (32 - n));
        }
        (0..n).try_fold(0, |v, _| Some(v << 1 | self.bit()?))
    }

    #[cfg(test)]
    pub(in crate::Codecs::XmaCodec) fn byte(&mut self) -> Option<u8> {
        let in_packet = self.pos % PACKET_BITS;
        if in_packet == 0 || in_packet > PACKET_BITS - 8 {
            return self.bits(8).map(|v| v as u8);
        }
        let at = self.pos / 8;
        let shift = self.pos % 8;
        let first = *self.data.get(at)?;
        let byte = if shift == 0 {
            first
        } else {
            (first << shift) | (self.data.get(at + 1)? >> (8 - shift))
        };
        self.pos += 8;
        Some(byte)
    }
}

pub fn read_frame_into(data: &[u8], start: usize, out: &mut Vec<u8>) -> Option<FrameMeta> {
    out.clear();
    let mut cursor = Cursor { data, pos: start };
    let bits = cursor.bits(LENGTH_BITS)? as usize;
    if bits <= LENGTH_BITS as usize || bits == 0x7fff {
        return None;
    }
    let need = bits.div_ceil(8);
    out.reserve(need);
    let mut cursor = Cursor { data, pos: start };
    let mut rem_bytes = bits / 8;
    while rem_bytes > 0 {
        let in_packet = cursor.pos % PACKET_BITS;
        if in_packet == 0 {
            let previous = cursor.pos / PACKET_BITS;
            if previous > 0 {
                let skip = packet(data, previous - 1)?.skip as usize;
                cursor.pos = (previous + skip) * PACKET_BITS;
            }
            cursor.pos += HEADER_BITS;
        }
        let in_packet = cursor.pos % PACKET_BITS;
        let avail_bytes = (PACKET_BITS - in_packet) / 8;
        if avail_bytes == 0 {
            out.push(cursor.bits(8)? as u8);
            rem_bytes -= 1;
            continue;
        }
        let n = rem_bytes.min(avail_bytes);
        let at = cursor.pos / 8;
        let shift = cursor.pos & 7;
        if shift == 0 {
            out.extend_from_slice(data.get(at..at + n)?);
        } else {
            let src = data.get(at..at + n + 1)?;
            let rshift = 8 - shift;
            out.extend(
                src.windows(2)
                    .map(|pair| (pair[0] << shift) | (pair[1] >> rshift)),
            );
        }
        cursor.pos += n * 8;
        rem_bytes -= n;
    }
    let tail = (bits % 8) as u32;
    if tail != 0 {
        out.push((cursor.bits(tail)? << (8 - tail)) as u8);
    }
    let end = cursor.pos;
    let next = next_frame(data, start, end);
    Some(FrameMeta { bits, start, next })
}

pub fn read_frame(data: &[u8], start: usize) -> Option<Frame> {
    let mut out = Vec::new();
    let meta = read_frame_into(data, start, &mut out)?;
    Some(Frame {
        data: out,
        bits: meta.bits,
        start: meta.start,
        next: meta.next,
    })
}

pub(in crate::Codecs::XmaCodec) fn next_frame(data: &[u8], start: usize, end: usize) -> Option<usize> {
    let index = start / PACKET_BITS;
    let header = packet(data, index)?;
    let mut at = index * PACKET_BITS + HEADER_BITS + header.first_frame_bit as usize;
    let mut number = 0;
    let packet_end = (index + 1) * PACKET_BITS;
    while at < start {
        let bits = if at + LENGTH_BITS as usize <= packet_end
            && let Some(chunk) = data.get((at >> 3)..(at >> 3) + 4)
        {
            let raw = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
            ((raw << (at & 7)) >> (32 - LENGTH_BITS)) as usize
        } else {
            let mut cursor = Cursor { data, pos: at };
            cursor.bits(LENGTH_BITS)? as usize
        };

        if bits <= LENGTH_BITS as usize {
            return None;
        }
        at += bits;
        number += 1;
    }
    let last = number + 1 >= header.frames;
    let mut end = end;
    let end_packet = end / PACKET_BITS;

    if end.is_multiple_of(PACKET_BITS) || (last && end_packet == index) {
        let last_packet = (end - 1) / PACKET_BITS;
        let skip = if last_packet == index {
            header.skip
        } else {
            packet(data, last_packet)?.skip
        } as usize;
        let next = last_packet + 1 + skip;
        let header = packet(data, next)?;
        end = next * PACKET_BITS + HEADER_BITS + header.first_frame_bit as usize;
    }
    (end / 8 < data.len()).then_some(end)
}

pub(in crate::Codecs::XmaCodec) struct Bits<'a> {
    pub(in crate::Codecs::XmaCodec) data: &'a [u8],
    pub(in crate::Codecs::XmaCodec) pos: usize,
    pub(in crate::Codecs::XmaCodec) end: usize,
}

impl Bits<'_> {
    #[inline(always)]
    pub(in crate::Codecs::XmaCodec) fn peek32(&self) -> u32 {
        let byte = self.pos >> 3;
        let shift = self.pos & 7;
        if let Some(chunk) = self.data.get(byte..byte + 8) {
            let raw = u64::from_be_bytes(chunk.try_into().unwrap());
            ((raw << shift) >> 32) as u32
        } else {
            self.peek32_tail(byte, shift)
        }
    }

    #[cold]
    #[inline(never)]
    pub(in crate::Codecs::XmaCodec) fn peek32_tail(&self, byte: usize, shift: usize) -> u32 {
        let mut buf = [0u8; 8];
        if let Some(tail) = self.data.get(byte..) {
            let n = tail.len().min(8);
            buf[..n].copy_from_slice(&tail[..n]);
        }
        let raw = u64::from_be_bytes(buf);
        ((raw << shift) >> 32) as u32
    }

    #[inline(always)]
    pub(in crate::Codecs::XmaCodec) fn read(&mut self, n: u32) -> u32 {
        if n == 0 {
            return 0;
        }
        let v = self.peek32() >> (32 - n);
        self.pos += n as usize;
        v
    }

    #[inline(always)]
    pub(in crate::Codecs::XmaCodec) fn bit(&mut self) -> bool {
        self.read(1) != 0
    }

    #[inline(always)]
    pub(in crate::Codecs::XmaCodec) fn signed(&mut self, n: u32) -> i32 {
        ((self.read(n) << (32 - n)) as i32) >> (32 - n)
    }

    pub(in crate::Codecs::XmaCodec) fn consumed(&self) -> usize {
        self.pos
    }

    pub(in crate::Codecs::XmaCodec) fn overread(&self) -> bool {
        self.pos > self.end
    }
}

pub(in crate::Codecs::XmaCodec) const VLC_PRIMARY_BITS: usize = 11;

pub(in crate::Codecs::XmaCodec) const VLC_SUBTABLE_FLAG: u32 = 0x8000_0000;

pub(in crate::Codecs::XmaCodec) const VLC_SYM_BIAS: i32 = 128;

pub(in crate::Codecs::XmaCodec) struct Vlc {
    pub(in crate::Codecs::XmaCodec) primary: [u32; 1 << VLC_PRIMARY_BITS],
    pub(in crate::Codecs::XmaCodec) sub: Vec<u32>,
    #[cfg(test)]
    pub(in crate::Codecs::XmaCodec) codes: Vec<(u32, u8, i32)>,
}

impl Vlc {
    pub(in crate::Codecs::XmaCodec) fn new(entries: impl Iterator<Item = (i32, u8)>) -> Vlc {
        let mut code = 0u64;
        let mut codes = Vec::new();
        for (symbol, len) in entries {
            codes.push((code as u32, len, symbol));
            code += 1 << (32 - len);
        }
        let mut primary = [0u32; 1 << VLC_PRIMARY_BITS];
        let mut sub = Vec::new();
        let pack_leaf = |sym: i32, len: u8| -> u32 {
            debug_assert!(len > 0 && len < 64);
            let biased = sym + VLC_SYM_BIAS;
            debug_assert!((0..0x0100_0000).contains(&biased));
            (u32::from(len) << 24) | (biased as u32)
        };
        let n = codes.len();
        let bucket_shift = 32 - VLC_PRIMARY_BITS;
        let mut idx = 0usize;
        for (p, slot) in primary.iter_mut().enumerate() {
            let lo = (p as u64) << bucket_shift;
            let hi = ((p + 1) as u64) << bucket_shift;
            while idx + 1 < n && u64::from(codes[idx + 1].0) <= lo {
                idx += 1;
            }
            let next_start = if idx + 1 < n {
                u64::from(codes[idx + 1].0)
            } else {
                1u64 << 32
            };
            if next_start >= hi {
                *slot = pack_leaf(codes[idx].2, codes[idx].1);
                continue;
            }
            let mut j = idx;
            let mut max_len = 0u8;
            while j < n && u64::from(codes[j].0) < hi {
                max_len = max_len.max(codes[j].1);
                j += 1;
            }
            let sub_bits = usize::from(max_len) - VLC_PRIMARY_BITS;
            let sub_len = 1usize << sub_bits;
            let base = sub.len();
            sub.resize(base + sub_len, 0);
            let sub_shift = 32 - usize::from(max_len);
            let mut k = idx;
            while k < j {
                let start = u64::from(codes[k].0).max(lo);
                let end = if k + 1 < n {
                    u64::from(codes[k + 1].0)
                } else {
                    1u64 << 32
                }
                .min(hi);
                let a = ((start - lo) >> sub_shift) as usize;
                let b = ((end - lo) >> sub_shift) as usize;
                let entry = pack_leaf(codes[k].2, codes[k].1);
                sub[base + a..base + b].fill(entry);
                k += 1;
            }
            *slot = VLC_SUBTABLE_FLAG | ((sub_bits as u32) << 24) | (base as u32);
        }
        Vlc {
            primary,
            sub,
            #[cfg(test)]
            codes,
        }
    }

    #[inline(always)]
    pub(in crate::Codecs::XmaCodec) fn read(&self, bits: &mut Bits) -> i32 {
        let v = bits.peek32();
        let p = (v >> (32 - VLC_PRIMARY_BITS)) as usize;
        let mut e = self.primary[p];
        if e & VLC_SUBTABLE_FLAG != 0 {
            let sub_bits = (e >> 24) & 0x7f;
            let base = (e & 0x00ff_ffff) as usize;
            let idx = ((v << VLC_PRIMARY_BITS) >> (32 - sub_bits)) as usize;
            e = self.sub[base + idx];
        }
        bits.pos += (e >> 24) as usize;
        (e & 0x00ff_ffff) as i32 - VLC_SYM_BIAS
    }
}

pub(in crate::Codecs::XmaCodec) struct Codes {
    pub(in crate::Codecs::XmaCodec) scale: Vlc,
    pub(in crate::Codecs::XmaCodec) scale_rl: Vlc,
    pub(in crate::Codecs::XmaCodec) coef: [Vlc; 2],
    pub(in crate::Codecs::XmaCodec) vec4: Vlc,
    pub(in crate::Codecs::XmaCodec) vec2: Vlc,
    pub(in crate::Codecs::XmaCodec) vec1: Vlc,
}

pub(in crate::Codecs::XmaCodec) fn codes() -> &'static Codes {
    static CODES: OnceLock<Codes> = OnceLock::new();
    CODES.get_or_init(|| {
        let pairs = |t: &'static [(u16, u8)], offset: i32| {
            Vlc::new(t.iter().map(move |&(s, l)| (s as i32 + offset, l)))
        };
        Codes {
            scale: pairs(&SCALE, -60),
            scale_rl: pairs(&SCALE_RL, 0),
            coef: [
                Vlc::new(
                    COEF0_SYMS
                        .iter()
                        .zip(COEF0_LENS)
                        .map(|(&s, l)| (s as i32, l)),
                ),
                pairs(&COEF1, 0),
            ],
            vec4: Vlc::new(
                VEC4_SYMS
                    .iter()
                    .zip(VEC4_LENS)
                    .map(|(&s, l)| (s as i32 - 1, l)),
            ),
            vec2: pairs(&VEC2, -1),
            vec1: pairs(&VEC1, 0),
        }
    })
}

pub(in crate::Codecs::XmaCodec) fn large_value(bits: &mut Bits) -> u32 {
    let mut n = 8;
    if bits.bit() {
        n += 8;
        if bits.bit() {
            n += 8;
            if bits.bit() {
                n += 7;
            }
        }
    }
    bits.read(n)
}

pub(in crate::Codecs::XmaCodec) fn log2(v: usize) -> u32 {
    usize::BITS - 1 - v.max(1).leading_zeros()
}

#[inline]
pub(in crate::Codecs::XmaCodec) fn imdct_half_inner(
    input: &[f32],
    out: &mut [f32],
    scale: f32,
    rotations: &Rotations,
    re: &mut [f64],
    im: &mut [f64],
) {
    let n = input.len();

    let pre = rotations
        .pre_re
        .iter()
        .zip(&rotations.pre_im)
        .zip(&rotations.reversed);
    for (k, ((&c, &s), &to)) in pre.enumerate() {
        let (a, b) = (input[2 * k] as f64, input[n - 1 - 2 * k] as f64);
        re[to as usize] = a * c - b * s;
        im[to as usize] = a * s + b * c;
    }
    rotations.butterflies(re, im);
    let post = rotations.post_re.iter().zip(&rotations.post_im);
    for (k, ((&re, &im), (&c, &s))) in re.iter().zip(im.iter()).zip(post).enumerate() {
        let (wr, wi) = (re * c - im * s, re * s + im * c);

        out[n - 1 - 2 * k] = (wr as f32) * scale;
        out[2 * k] = -(wi as f32) * scale;
    }
}

#[cold]
#[inline(never)]
pub(in crate::Codecs::XmaCodec) fn imdct_half_large(input: &[f32], out: &mut [f32], scale: f32) {
    let n = input.len();
    let m = n / 2;
    let built = Rotations::new(n);
    if m <= 1024 {
        let mut re = [0f64; 1024];
        let mut im = [0f64; 1024];
        imdct_half_inner(input, out, scale, &built, &mut re[..m], &mut im[..m]);
    } else {
        let mut re = vec![0f64; m];
        let mut im = vec![0f64; m];
        imdct_half_inner(input, out, scale, &built, &mut re, &mut im);
    }
}

pub(in crate::Codecs::XmaCodec) fn imdct_half(input: &[f32], out: &mut [f32], scale: f32) {
    let n = input.len();
    let m = n / 2;
    if m > FRAME_SAMPLES / 2 {
        imdct_half_large(input, out, scale);
        return;
    }
    let mut re = [0f64; FRAME_SAMPLES / 2];
    let mut im = [0f64; FRAME_SAMPLES / 2];
    match rotations().get(log2(n).wrapping_sub(7) as usize) {
        Some(r) if r.pre_re.len() == m => {
            imdct_half_inner(input, out, scale, r, &mut re[..m], &mut im[..m]);
        }
        _ => {
            let built = Rotations::new(n);
            imdct_half_inner(input, out, scale, &built, &mut re[..m], &mut im[..m]);
        }
    }
}

pub(in crate::Codecs::XmaCodec) struct Rotations {
    pub(in crate::Codecs::XmaCodec) pre_re: Vec<f64>,
    pub(in crate::Codecs::XmaCodec) pre_im: Vec<f64>,
    pub(in crate::Codecs::XmaCodec) post_re: Vec<f64>,
    pub(in crate::Codecs::XmaCodec) post_im: Vec<f64>,

    pub(in crate::Codecs::XmaCodec) reversed: Vec<u16>,

    pub(in crate::Codecs::XmaCodec) twiddle_re: Vec<f64>,
    pub(in crate::Codecs::XmaCodec) twiddle_im: Vec<f64>,
}
