use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Error(pub &'static str);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "BCPack: {}", self.0)
    }
}

impl std::error::Error for Error {}

pub(in crate::Codecs::BcPack) const MODELS: usize = 128;

pub(in crate::Codecs::BcPack) const BUCKETS: usize = 9;

pub(in crate::Codecs::BcPack) const HISTORY: usize = 256;

pub(in crate::Codecs::BcPack) const DICTIONARY: usize = 255;

pub(in crate::Codecs::BcPack) const LOW: u32 = 1 << 24;

pub(in crate::Codecs::BcPack) const ROUND_BYTES: usize = 8;

pub(in crate::Codecs::BcPack) const BUILTIN: &[u8] = include_bytes!("../BcPackTables.bin");

pub const IDENTITY: [&[u8]; 13] = [include_bytes!("../BcPack.rs"), include_bytes!("Bc6.rs"), include_bytes!("Fast.rs"), include_bytes!("Fast/Avx2.rs"), include_bytes!("Fast/Avx2/Tests.rs"), include_bytes!("Fast/Bc2Tables.rs"), include_bytes!("Fast/LanesStrip.rs"), include_bytes!("Fast/ReconstructBc6Strip.rs"), include_bytes!("Fast/ReconstructBc7Strip.rs"), include_bytes!("Fast/RunStripPipeline.rs"), include_bytes!("Fast/TablesMethods.rs"), include_bytes!("TablesMethods.rs"), BUILTIN];

pub const TABLES_SIZE: usize = MODELS * BUCKETS * 2
    + 256
    + 64
    + 256
    + 64
    + 64
    + 512 * 2
    + DICTIONARY * (6 + 16 + 8 + 32 + 2 + 16 + 4 + 32 + 25 + 33 + 50 + 66);

#[derive(Clone, Copy, Default)]
pub(in crate::Codecs::BcPack) struct Plain {
    pub(in crate::Codecs::BcPack) ep: [u8; 8],
    pub(in crate::Codecs::BcPack) ix: [u8; 32],
}

#[derive(Clone, Copy, Default)]
pub(in crate::Codecs::BcPack) struct Bc6Ep {
    pub(in crate::Codecs::BcPack) e: [[u16; 3]; 4],
}

#[derive(Clone, Copy, Default)]
pub(in crate::Codecs::BcPack) struct Bc6Ix {
    pub(in crate::Codecs::BcPack) mode: u8,
    pub(in crate::Codecs::BcPack) ix: [i16; 16],
}

#[derive(Clone, Copy, Default)]
pub(in crate::Codecs::BcPack) struct Bc7Ep {
    pub(in crate::Codecs::BcPack) ctrl: u16,

    pub(in crate::Codecs::BcPack) rows: [[u16; 8]; 3],
}

#[derive(Clone, Copy, Default)]
pub(in crate::Codecs::BcPack) struct Bc7Ix {
    pub(in crate::Codecs::BcPack) bits: [u8; 2],
    pub(in crate::Codecs::BcPack) ix: [[i16; 16]; 2],
}

pub struct Tables {
    pub(in crate::Codecs::BcPack) freq: [[u32; BUCKETS]; MODELS],

    pub(in crate::Codecs::BcPack) start: [[u32; BUCKETS + 1]; MODELS],

    pub(in crate::Codecs::BcPack) bucket: Box<[[u8; 256]; MODELS]>,

    pub(in crate::Codecs::BcPack) recip: [[u64; BUCKETS]; MODELS],
    pub(in crate::Codecs::BcPack) rank1: [u8; 256],
    pub(in crate::Codecs::BcPack) rank3a: [u8; 64],
    pub(in crate::Codecs::BcPack) rank3c: [u8; 256],
    pub(in crate::Codecs::BcPack) rank4: [u8; 64],
    pub(in crate::Codecs::BcPack) rank5: [u8; 64],
    pub(in crate::Codecs::BcPack) ctrl7: [u16; 512],
    pub(in crate::Codecs::BcPack) bc1: Vec<Plain>,
    pub(in crate::Codecs::BcPack) bc3: Vec<Plain>,
    pub(in crate::Codecs::BcPack) bc4: Vec<Plain>,
    pub(in crate::Codecs::BcPack) bc5: Vec<Plain>,
    pub(in crate::Codecs::BcPack) bc6: Vec<(Bc6Ep, Bc6Ix)>,
    pub(in crate::Codecs::BcPack) bc7: Vec<(Bc7Ep, Bc7Ix)>,
}

pub(in crate::Codecs::BcPack) struct Reader<'a>(pub(in crate::Codecs::BcPack) &'a [u8]);

impl Reader<'_> {
    pub(in crate::Codecs::BcPack) fn bytes<const N: usize>(&mut self) -> [u8; N] {
        let (head, rest) = self.0.split_at(N);
        self.0 = rest;
        head.try_into().unwrap_or([0; N])
    }
    pub(in crate::Codecs::BcPack) fn u8(&mut self) -> u8 {
        self.bytes::<1>()[0]
    }
    pub(in crate::Codecs::BcPack) fn u16(&mut self) -> u16 {
        u16::from_le_bytes(self.bytes())
    }
}

impl Tables {
    pub fn builtin() -> Result<Tables, Error> {
        Tables::parse(BUILTIN)
    }

    pub fn parse(bytes: &[u8]) -> Result<Tables, Error> {
        if bytes.len() != TABLES_SIZE {
            return Err(Error("table file has the wrong size"));
        }
        let mut r = Reader(bytes);
        let mut freq = [[0u32; BUCKETS]; MODELS];
        let mut start = [[0u32; BUCKETS + 1]; MODELS];
        let mut bucket = Box::new([[0u8; 256]; MODELS]);
        let mut recip = [[0u64; BUCKETS]; MODELS];
        for m in 0..MODELS {
            for f in &mut freq[m] {
                *f = u32::from(r.u16());
            }

            let used = m / 16 + 2;
            let mut at = 0u32;
            for b in 0..used {
                if freq[m][b] == 0 {
                    return Err(Error("a model has an empty bucket"));
                }
                start[m][b] = at;
                recip[m][b] = (1u64 << 32).div_ceil(u64::from(freq[m][b]));
                at += freq[m][b] << b.saturating_sub(1);
            }
            if at != 1 << 16 {
                return Err(Error("a model does not tile 65536"));
            }
            start[m][used..].fill(1 << 16);
            for (window, b) in bucket[m].iter_mut().enumerate() {
                let first = (window as u32) << 8;
                *b = start[m][1..].iter().filter(|&&s| s <= first).count() as u8;
            }
        }
        let rank1 = r.bytes();
        let rank3a = r.bytes();
        let rank3c = r.bytes();
        let rank4 = r.bytes();
        let rank5 = r.bytes();
        let mut ctrl7 = [0u16; 512];
        for c in &mut ctrl7 {
            *c = r.u16();
        }
        let mut plain = |ep: usize, ix: usize| {
            (0..DICTIONARY)
                .map(|_| {
                    let mut p = Plain::default();
                    for v in &mut p.ep[..ep] {
                        *v = r.u8();
                    }
                    for v in &mut p.ix[..ix] {
                        *v = r.u8();
                    }
                    p
                })
                .collect::<Vec<_>>()
        };
        let bc1 = plain(6, 16);
        let bc3 = plain(8, 32);
        let bc4 = plain(2, 16);
        let bc5 = plain(4, 32);
        let bc6 = (0..DICTIONARY)
            .map(|_| {
                r.u8();
                let mut ep = Bc6Ep::default();
                for v in ep.e.as_flattened_mut() {
                    *v = r.u16();
                }
                let mut ix = Bc6Ix {
                    mode: r.u8(),
                    ..Default::default()
                };
                for v in &mut ix.ix {
                    *v = r.u16() as i16;
                }
                (ep, ix)
            })
            .collect();
        let bc7 = (0..DICTIONARY)
            .map(|_| {
                let mut ep = Bc7Ep {
                    ctrl: r.u16(),
                    ..Default::default()
                };
                for v in ep.rows.as_flattened_mut() {
                    *v = r.u16();
                }
                let mut ix = Bc7Ix {
                    bits: [r.u8(), r.u8()],
                    ..Default::default()
                };

                for v in ix.ix.as_flattened_mut() {
                    *v = r.u16() as i16;
                }
                (ep, ix)
            })
            .collect();
        Ok(Tables {
            freq,
            start,
            bucket,
            recip,
            rank1,
            rank3a,
            rank3c,
            rank4,
            rank5,
            ctrl7,
            bc1,
            bc3,
            bc4,
            bc5,
            bc6,
            bc7,
        })
    }
}

pub fn decode(bc: u8, src: &[u8], dst: &mut [u8], tables: &Tables) -> Result<(), Error> {
    let block = match bc {
        1 | 4 => 8,
        3 | 5 | 6 | 7 => 16,
        _ => return Err(Error("unsupported BC format")),
    };
    if dst.is_empty() || !dst.len().is_multiple_of(block) {
        return Err(Error("destination is not a whole number of blocks"));
    }
    let blocks = dst.len() / block;
    let (widths, per): (&[u8], usize) = match bc {
        1 => (&[7, 7, 4, 5, 4, 4, 5, 4, 7, 7, 7, 7], 1),
        3 => (&[3, 3, 7, 5, 5, 5, 5, 4, 5, 4, 7, 7], 2),
        4 => (&[7, 7, 7, 7, 5, 5, 5, 5, 5, 5, 5, 5], 1),
        5 => (&[3, 3, 7, 7, 5, 5, 5, 5, 5, 5, 5, 5], 2),
        6 => (&[3, 3, 7, 7, 7, 4, 4, 4, 5, 5, 5, 7, 7, 7, 7, 4], 2),
        _ => (&[3, 3, 7, 7, 7, 7, 7, 6, 6, 4, 5, 7, 7, 7, 7, 4], 2),
    };
    let stride = widths.len() * per;
    let mut records = vec![0u8; blocks * stride];
    let mut next = src.iter().copied();
    lanes(tables, widths, per, blocks, |_| next.next(), &mut records)?;
    let records = records.chunks_exact(stride);
    let out = dst.chunks_exact_mut(block);
    let t = tables;
    match bc {
        1 => plain(records, out, &t.bc1, &BC1, |s| bc1_residual(t, s), bc1_pack),
        3 => plain(records, out, &t.bc3, &BC3, |s| bc3_residual(t, s), bc3_pack),
        4 => plain(records, out, &t.bc4, &BC4, |s| bc4_residual(t, s), bc4_pack),
        5 => plain(records, out, &t.bc5, &BC5, |s| bc5_residual(t, s), bc5_pack),
        6 => bc6(records, out, &t.bc6),
        _ => bc7(records, out, t),
    }
}

#[derive(Clone, Copy, Default)]
pub(in crate::Codecs::BcPack) struct Lane {
    pub(in crate::Codecs::BcPack) width: u8,

    pub(in crate::Codecs::BcPack) phase: u8,
    pub(in crate::Codecs::BcPack) long: bool,
    pub(in crate::Codecs::BcPack) reset: bool,
    pub(in crate::Codecs::BcPack) model: u8,
    pub(in crate::Codecs::BcPack) need: bool,
    pub(in crate::Codecs::BcPack) latch: Option<u8>,
    pub(in crate::Codecs::BcPack) out: Option<u8>,
    pub(in crate::Codecs::BcPack) stalled: bool,
    pub(in crate::Codecs::BcPack) x: u32,
    pub(in crate::Codecs::BcPack) left: u32,
}

impl Lane {
    pub(in crate::Codecs::BcPack) fn step(&mut self, t: &Tables) -> Result<(), Error> {
        if self.phase != 3 {
            let Some(b) = self.latch.take() else {
                return Ok(());
            };
            self.need = true;
            match self.phase {
                0 => {
                    let group = self.width - (b >> 6);
                    self.model = group * 16 + (b & 15);
                    self.reset = b & 0x10 != 0;
                    self.long = b & 0x20 != 0;
                    self.left = 0;
                    self.phase = 1;
                }
                1 if self.long => {
                    self.left = b.into();
                    self.phase = 2;
                }
                1 => {
                    self.left = u32::from(b) + 1;
                    self.phase = 3;
                }
                _ => {
                    self.left = (u32::from(b) << 8 | self.left) + 257;
                    self.phase = 3;
                }
            }
            return Ok(());
        }
        let mut x = self.x;
        if x < LOW
            && let Some(b) = self.latch.take()
        {
            self.left = self.left.wrapping_sub(1);
            x = x << 8 | u32::from(b);
        }
        self.need = self.left != 0 && self.latch.is_none();
        if x > LOW {
            let freq = &t.freq[usize::from(self.model)];
            let start = &t.start[usize::from(self.model)];
            let slot = x & 0xffff;

            let b = bucket_of(t, self.model, slot);

            let (sym, f, rem) = if b == 0 {
                (0, freq[0] - 1, slot.wrapping_sub(1))
            } else {
                let offset = slot - start[b];
                let q = ((u64::from(offset) * t.recip[usize::from(self.model)][b]) >> 32) as u32;
                ((1u32 << (b - 1)) + q, freq[b], offset - q * freq[b])
            };
            self.x = (x >> 16).wrapping_mul(f).wrapping_add(rem);
            self.out = Some(sym as u8);
        } else if self.left != 0 {
            self.x = x;
        } else {
            self.phase = 0;
            self.need = self.latch.is_none();
            if self.reset {
                self.x = 0;
            }
        }
        Ok(())
    }
}

#[inline]
pub(in crate::Codecs::BcPack) fn bucket_of(t: &Tables, model: u8, slot: u32) -> usize {
    let start = &t.start[usize::from(model)];
    let mut b = usize::from(t.bucket[usize::from(model)][(slot >> 8) as usize]);
    while start[b + 1] <= slot {
        b += 1;
    }
    b
}

pub(in crate::Codecs::BcPack) fn lanes(
    t: &Tables,
    widths: &[u8],
    per: usize,
    blocks: usize,
    mut fetch: impl FnMut(usize) -> Option<u8>,
    records: &mut [u8],
) -> Result<(), Error> {
    let mut lanes = [Lane::default(); 16];
    let lanes = &mut lanes[..widths.len()];
    for (lane, &width) in lanes.iter_mut().zip(widths) {
        lane.width = width;
        lane.need = true;
    }
    let stride = widths.len() * per;
    let full = (1u32 << widths.len()) - 1;
    let (mut pos, mut done, mut idle) = (0, 0u32, 0);

    let mut at = 0;
    while pos < blocks * per {
        let (mut taken, mut moved) = (0, false);
        for (j, lane) in lanes.iter_mut().enumerate() {
            let bit = 1 << j;
            let before = taken;
            if !lane.stalled {
                lane.step(t)?;
            }
            let waiting = lane.out.is_some() && done & bit != 0;
            if lane.need && !waiting && taken < ROUND_BYTES {
                if let Some(b) = fetch(j) {
                    lane.latch = Some(b);
                    taken += 1;
                }
            }
            lane.stalled = (lane.need && before >= ROUND_BYTES) || waiting;
            if !lane.stalled
                && let Some(sym) = lane.out.take()
            {
                records[at + j * per] = sym;
                done |= bit;
                moved = true;
            }
        }
        if done == full {
            pos += 1;
            at += if pos.is_multiple_of(per) {
                stride - per + 1
            } else {
                1
            };
            done = 0;
            moved = true;
        }

        idle = if taken > 0 || moved { 0 } else { idle + 1 };
        if idle > 3 {
            return Err(Error("the stream ends early or is corrupt"));
        }
    }
    Ok(())
}

pub(in crate::Codecs::BcPack) fn references(s: &[u8], paired: bool) -> (usize, usize) {
    let (d, ix) = if paired {
        (interleave(s[0], s[1]), interleave(s[2], s[3]))
    } else {
        (s[0], s[1])
    };
    let delta = (d >> 1) ^ (d & 1).wrapping_neg();
    (usize::from(ix.wrapping_add(delta)), usize::from(ix))
}

pub(in crate::Codecs::BcPack) fn interleave(a: u8, b: u8) -> u8 {
    let spread = |v: u8| (0..4).fold(0, |acc, k| acc | (v >> k & 1) << (2 * k));
    spread(a) | spread(b) << 1
}

pub(in crate::Codecs::BcPack) fn pick<'a, T>(i: usize, r: usize, history: &'a [T], dictionary: &'a [T], zero: &'a T) -> &'a T {
    match r {
        0 => zero,
        r if r <= i => &history[(i - r) % HISTORY],
        r => &dictionary[r - i - 1],
    }
}

pub(in crate::Codecs::BcPack) fn zz(v: u8, bits: u32) -> u8 {
    let mask = ((1u32 << bits) - 1) as u8;
    ((v >> 1) ^ if v & 1 != 0 { mask } else { 0 }) & mask
}

pub(in crate::Codecs::BcPack) struct Widths {
    pub(in crate::Codecs::BcPack) ep: [u8; 8],
    pub(in crate::Codecs::BcPack) ix: [u8; 32],
    pub(in crate::Codecs::BcPack) paired: bool,
}

pub(in crate::Codecs::BcPack) const fn widths(ep: [u8; 8], ix3: usize, ix2: usize, paired: bool) -> Widths {
    let mut ix = [0; 32];
    let mut k = 0;
    while k < ix3 + ix2 {
        ix[k] = if k < ix3 { 3 } else { 2 };
        k += 1;
    }
    Widths { ep, ix, paired }
}

pub(in crate::Codecs::BcPack) const BC1: Widths = widths([5, 6, 5, 5, 6, 5, 0, 0], 0, 16, false);

pub(in crate::Codecs::BcPack) const BC3: Widths = widths([5, 6, 5, 5, 6, 5, 8, 8], 16, 16, true);

pub(in crate::Codecs::BcPack) const BC4: Widths = widths([8, 8, 0, 0, 0, 0, 0, 0], 16, 0, false);

pub(in crate::Codecs::BcPack) const BC5: Widths = widths([8, 8, 8, 8, 0, 0, 0, 0], 32, 0, true);

pub(in crate::Codecs::BcPack) fn plain<'a>(
    records: impl Iterator<Item = &'a [u8]>,
    out: impl Iterator<Item = &'a mut [u8]>,
    dictionary: &[Plain],
    w: &Widths,
    residual: impl Fn(&[u8]) -> Plain,
    pack: fn(&Plain, &mut [u8]),
) -> Result<(), Error> {
    let mut history = vec![Plain::default(); HISTORY];
    let zero = Plain::default();
    for (i, (s, block)) in records.zip(out).enumerate() {
        let (ep_ref, ix_ref) = references(s, w.paired);
        let ep_ref = &pick(i, ep_ref, &history, dictionary, &zero).ep;
        let ix_ref = &pick(i, ix_ref, &history, dictionary, &zero).ix;
        let mut v = residual(s);
        for ((v, r), bits) in v.ep.iter_mut().zip(ep_ref).zip(w.ep) {
            *v = v.wrapping_add(*r) & ((1u16 << bits) - 1) as u8;
        }
        for ((v, r), bits) in v.ix.iter_mut().zip(ix_ref).zip(w.ix) {
            *v = v.wrapping_add(*r) & ((1u8 << bits) - 1);
        }
        history[i % HISTORY] = v;
        pack(&v, block);
    }
    Ok(())
}

pub(in crate::Codecs::BcPack) fn quads(rank: &[u8; 256], s: &[u8], ix: &mut [u8]) {
    for (q, &sym) in s.iter().enumerate() {
        let v = rank[usize::from(sym)];
        let base = (q >> 1) * 8 + (q & 1) * 2;
        for (k, p) in [0, 1, 4, 5].into_iter().enumerate() {
            ix[base + p] = v >> (2 * k) & 3;
        }
    }
}

pub(in crate::Codecs::BcPack) fn pairs(rank: &[u8; 64], s: &[u8], ix: &mut [u8]) {
    for (k, &sym) in s.iter().enumerate() {
        let v = rank[usize::from(sym & 63)];
        ix[2 * k] = v & 7;
        ix[2 * k + 1] = v >> 4 & 7;
    }
}

pub(in crate::Codecs::BcPack) fn bc1_residual(t: &Tables, s: &[u8]) -> Plain {
    let mut v = Plain::default();
    for (k, bits) in [5, 6, 5, 5, 6, 5].into_iter().enumerate() {
        v.ep[k] = zz(s[2 + k], bits);
    }
    quads(&t.rank1, &s[8..12], &mut v.ix);
    v
}

pub(in crate::Codecs::BcPack) fn bc3_residual(t: &Tables, s: &[u8]) -> Plain {
    let mut v = Plain {
        ep: [
            zz(s[14], 5),
            zz(s[16], 6),
            zz(s[18], 5),
            zz(s[15], 5),
            zz(s[17], 6),
            zz(s[19], 5),
            zz(s[4], 8),
            zz(s[5], 8),
        ],
        ..Default::default()
    };
    pairs(&t.rank3a, &s[6..14], &mut v.ix[..16]);
    quads(&t.rank3c, &s[20..24], &mut v.ix[16..]);
    v
}

pub(in crate::Codecs::BcPack) fn bc4_residual(t: &Tables, s: &[u8]) -> Plain {
    let mut v = Plain::default();
    v.ep[..2].copy_from_slice(&[zz(s[2], 8), zz(s[3], 8)]);
    pairs(&t.rank4, &s[4..12], &mut v.ix[..16]);
    v
}
