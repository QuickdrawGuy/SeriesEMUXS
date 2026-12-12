#![allow(dead_code)]

use crate::ShaderIr::Dxbc::Container;
use crate::ShaderIr::IrCore::Reg;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rule {
    LocalWaves,
    LanePairs,
    WaveWide,
    WaveWideMade,
    ConsoleBranches,
}

#[derive(Clone, Copy, Debug)]
pub struct Unread {
    pub join: usize,
    pub from: usize,
    pub regs: &'static [Reg],
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Rules {
    pub swizzle_exec: bool,
    pub unread: &'static [Unread],
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Lowering {
    pub alike: bool,
    pub batch: bool,
    pub chosen_samplers: bool,
    pub counted: bool,
    pub exchanged_adds: bool,
    pub halves: bool,
    pub ordered_views: bool,
    pub own_barriers: Option<u32>,
}

pub struct Guard;

pub fn hash(c: &Container<'_>) -> u64 {
    let d = c.digest;
    u64::from_le_bytes([d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]])
}

pub fn rules(_c: &Container<'_>) -> Rules {
    Rules::default()
}

pub fn rule(_c: &Container<'_>) -> Option<Rule> {
    None
}

pub fn lowering(_c: &Container<'_>) -> Lowering {
    Lowering::default()
}

pub fn stripped_gone(_c: &Container<'_>) -> bool {
    false
}

pub fn idle_lds_reads(_c: &Container<'_>) -> bool {
    false
}

pub fn enter(_rules: Rules) -> Guard {
    Guard
}

const ROUNDED_POINT_SAMPLES: &[u64] = &[0x52a8_6f2c_41d1_882b];

thread_local! {
    static ROUNDED_POINTS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[inline]
pub fn enter_hash(hash: u64) -> Guard {
    ROUNDED_POINTS.with(|flag| flag.set(ROUNDED_POINT_SAMPLES.contains(&hash)));
    Guard
}

/// Reports whether the shader currently being translated requires rounded point sampling.
#[inline(always)]
pub fn rounded_points() -> bool {
    ROUNDED_POINTS.with(std::cell::Cell::get)
}

#[inline(always)]
pub fn enter_lowering(_lowering: Lowering) -> Guard {
    Guard
}

#[inline(always)]
pub fn current() -> Rules {
    Rules::default()
}

#[inline(always)]
pub fn current_hash() -> u64 {
    0
}

#[inline(always)]
pub fn current_lowering() -> Lowering {
    Lowering::default()
}

const S_NOP: u32 = 0xBF80_0000;

struct Code {
    len: usize,
    fnv: u64,
    from: usize,
    to: usize,
    every_host: bool,
    words: &'static [u32],
}

const DEFRAG_SCAN: &[u32] = include!("ByHashDefragScan.rs");
const CODE: &[Code] = include!("ByHashCode.rs");

/// Length-indexed view over `CODE` so non-matching shaders skip FNV-1a hashing completely.
struct CodeIndex {
    min_len: usize,
    max_len: usize,
    any_every_host: bool,
    /// `(rule.len, original_index)` sorted lexicographically to preserve `CODE` order.
    by_len: Box<[(usize, usize)]>,
}

impl CodeIndex {
    #[cold]
    #[inline(never)]
    fn build() -> Self {
        if CODE.is_empty() {
            return Self {
                min_len: usize::MAX,
                max_len: 0,
                any_every_host: false,
                by_len: Box::new([]),
            };
        }
        let mut any_every_host = false;
        let mut by_len: Vec<(usize, usize)> = Vec::with_capacity(CODE.len());
        for (idx, rule) in CODE.iter().enumerate() {
            any_every_host |= rule.every_host;
            by_len.push((rule.len, idx));
        }
        by_len.sort_unstable();
        let min_len = by_len[0].0;
        let max_len = by_len[by_len.len() - 1].0;
        Self {
            min_len,
            max_len,
            any_every_host,
            by_len: by_len.into_boxed_slice(),
        }
    }

    #[inline(always)]
    fn has_rules(&self, wave32: bool) -> bool {
        if wave32 {
            !self.by_len.is_empty()
        } else {
            self.any_every_host
        }
    }

    #[inline]
    fn match_code(&self, code: &[u8], wave32: bool) -> Option<(&[(usize, usize)], u64)> {
        let len = code.len();
        if len < self.min_len || len > self.max_len {
            return None;
        }
        let start = self.by_len.partition_point(|&(rule_len, _)| rule_len < len);
        let tail = &self.by_len[start..];
        let count = tail.iter().take_while(|&&(rule_len, _)| rule_len == len).count();
        if count == 0 {
            return None;
        }
        let bucket = &tail[..count];
        if !wave32 && !bucket.iter().any(|&(_, idx)| CODE[idx].every_host) {
            return None;
        }
        Some((bucket, code_key(code)))
    }
}

#[inline(always)]
fn code_index() -> &'static CodeIndex {
    static INDEX: std::sync::OnceLock<CodeIndex> = std::sync::OnceLock::new();
    INDEX.get_or_init(CodeIndex::build)
}

pub fn replace_code(code: &mut [u8]) {
    let wave32 = super::host_uses_wave32();
    let index = code_index();
    if !index.has_rules(wave32) {
        return;
    }
    let Some((bucket, fnv)) = index.match_code(code, wave32) else {
        return;
    };

    let nop_bytes = S_NOP.to_le_bytes();
    for &(_, idx) in bucket {
        let rule = &CODE[idx];
        if (rule.every_host || wave32) && rule.fnv == fnv && rule.to <= code.len() {
            let span = rule.to.saturating_sub(rule.from);
            if span == 0 {
                continue;
            }
            if (span & 3) == 0 {
                let mut chunks = code[rule.from..rule.to].chunks_exact_mut(4);
                for (&word, dst) in rule.words.iter().zip(&mut chunks) {
                    dst.copy_from_slice(&word.to_le_bytes());
                }
                for dst in chunks {
                    dst.copy_from_slice(&nop_bytes);
                }
            } else {
                let mut words = rule.words.iter().copied();
                for at in (rule.from..rule.to).step_by(4) {
                    let word = words.next().unwrap_or(S_NOP);
                    code[at..at + 4].copy_from_slice(&word.to_le_bytes());
                }
            }
        }
    }
}

#[inline]
pub fn code_key(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Console hashes of wave-cooperative programs translated in lane pairs first.
const LANE_PAIR_PROGRAMS: &str = "ceb5eb68cd99cb07";

/// Precomputed 64-bit hashes of [`LANE_PAIR_PROGRAMS`] in both byte orders.
const LANE_PAIR_HASHES: [u64; 2] = [0xceb5_eb68_cd99_cb07, 0x07cb_99cd_68eb_b5ce];

#[inline]
pub fn want_lane_pairs(c: &Container<'_>) -> bool {
    let h = hash(c);
    h == LANE_PAIR_HASHES[0] || h == LANE_PAIR_HASHES[1]
}

/// Cached BLAKE3 digest for the lane-pair list, matching the historical cache-key format.
#[inline]
fn lane_pairs_digest() -> [u8; 32] {
    static DIGEST: std::sync::OnceLock<[u8; 32]> = std::sync::OnceLock::new();
    *DIGEST.get_or_init(|| {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"semu-lane-pairs-asked-v1\0");
        for word in
            LANE_PAIR_PROGRAMS.split(|ch: char| ch == ',' || ch == ';' || ch.is_whitespace())
        {
            hasher.update(word.as_bytes());
            hasher.update(b"\0");
        }
        *hasher.finalize().as_bytes()
    })
}

pub fn rules_for(container: &[u8]) -> [u8; 32] {
    let Ok(parsed) = Container::parse(container) else {
        return [0u8; 32];
    };

    let wave32 = super::host_uses_wave32();
    let index = code_index();
    if index.has_rules(wave32)
        && let Some(dxil) = parsed.part(crate::ShaderIr::Dxbc::FourCC::DXIL)
        && let Ok(progs) = crate::ShaderIr::native_programs(dxil.data)
    {
        let mut hasher: Option<blake3::Hasher> = None;
        for native in &progs {
            let Some((bucket, fnv)) = index.match_code(&native.code, wave32) else {
                continue;
            };
            for &(_, idx) in bucket {
                let rule = &CODE[idx];
                if (rule.every_host || wave32) && rule.fnv == fnv {
                    let h = hasher.get_or_insert_with(|| {
                        let mut h = blake3::Hasher::new();
                        h.update(b"semu-by-hash-code-v1\0");
                        h
                    });
                    let mut bounds = [0u8; 16];
                    bounds[..8].copy_from_slice(&(rule.from as u64).to_le_bytes());
                    bounds[8..].copy_from_slice(&(rule.to as u64).to_le_bytes());
                    h.update(&bounds);

                    let mut word_buf = [0u8; 64];
                    for chunk in rule.words.chunks(16) {
                        for (dst, &w) in word_buf.chunks_exact_mut(4).zip(chunk) {
                            dst.copy_from_slice(&w.to_le_bytes());
                        }
                        h.update(&word_buf[..chunk.len() * 4]);
                    }
                }
            }
        }
        if let Some(h) = hasher {
            return *h.finalize().as_bytes();
        }
    }

    if want_lane_pairs(&parsed) {
        return lane_pairs_digest();
    }

    [0u8; 32]
}