#![allow(dead_code)]

use std::cell::Cell;

use crate::ShaderIr::Dxbc::{Container, FourCC};
use crate::ShaderIr::IrCore::Reg;
use crate::ShaderIr::{ResourceType, RootType, UsedResource};

#[path = "ByHashTables.rs"]
mod Tables;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rule {
    LocalWaves,
    LanePairs,
    WaveWide,
    WaveWideMade,
    ConsoleBranches,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Unread {
    pub join: usize,
    pub from: usize,
    pub regs: &'static [Reg],
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Rules {
    pub swizzle_exec: bool,
    pub unread: &'static [Unread],
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Lowering {
    pub alike: bool,
    pub batch: bool,
    pub chosen_samplers: bool,
    pub counted: bool,
    pub exchanged_adds: bool,
    pub halves: bool,
    pub ordered_views: bool,
    pub own_barriers: Option<u32>,
    pub bounded_scalar_reads: bool,
}

pub struct RulesGuard(Rules);
impl Drop for RulesGuard {
    fn drop(&mut self) {
        ACTIVE_RULES.set(self.0);
    }
}

pub struct HashGuard(u64);
impl Drop for HashGuard {
    fn drop(&mut self) {
        ACTIVE_HASH.set(self.0);
    }
}

pub struct LoweringGuard(Lowering);
impl Drop for LoweringGuard {
    fn drop(&mut self) {
        ACTIVE_LOWERING.set(self.0);
    }
}

thread_local! {
    static ACTIVE_RULES: Cell<Rules> = const {
        Cell::new(Rules {
            swizzle_exec: false,
            unread: &[],
        })
    };
    static ACTIVE_HASH: Cell<u64> = const { Cell::new(0) };
    static ACTIVE_LOWERING: Cell<Lowering> = const {
        Cell::new(Lowering {
            alike: false,
            batch: false,
            chosen_samplers: false,
            counted: false,
            exchanged_adds: false,
            halves: false,
            ordered_views: false,
            own_barriers: None,
            bounded_scalar_reads: false,
        })
    };
}

/*Container BLAKE3 prefix (first 8 bytes big-endian), matching shader cache and bundle IDs.*/
#[inline]
pub fn hash(c: &Container<'_>) -> u64 {
    let h = blake3::hash(c.raw);
    u64::from_be_bytes(h.as_bytes()[..8].try_into().expect("8 bytes"))
}

/*DXIL-part BLAKE3 prefix for container-independent code-level rules.*/
#[inline]
fn dxil_key(c: &Container<'_>) -> Option<u64> {
    let part = c.part(FourCC::DXIL)?.data;
    let h = blake3::hash(part);
    Some(u64::from_be_bytes(h.as_bytes()[..8].try_into().expect("8 bytes")))
}

pub fn rules(c: &Container<'_>) -> Rules {
    let Some(key) = dxil_key(c) else {
        return Rules::default();
    };
    Tables::RULES_TABLE
        .iter()
        .find(|row| row.0 == key)
        .map_or_else(Rules::default, |row| row.1)
}

#[inline]
pub fn rule(c: &Container<'_>) -> Option<Rule> {
    rule_of(hash(c))
}

#[inline]
fn rule_of(h: u64) -> Option<Rule> {
    Tables::WHOLE_RULES.iter().find(|e| e.0 == h).map(|e| e.1)
}

#[inline]
pub fn lowering(c: &Container<'_>) -> Lowering {
    lowering_of(hash(c))
}

#[inline]
fn lowering_of(h: u64) -> Lowering {
    Lowering {
        alike: Tables::ALIKE_PROGRAMS.contains(&h),
        batch: false,
        chosen_samplers: false,
        counted: false,
        exchanged_adds: false,
        halves: false,
        ordered_views: Tables::ORDERED_VIEWS.contains(&h),
        own_barriers: Tables::OWN_BARRIERS.iter().find(|e| e.0 == h).map(|e| e.1),
        bounded_scalar_reads: Tables::BOUNDED_SCALAR_READS.contains(&h),
    }
}

#[inline]
pub fn stripped_gone(c: &Container<'_>) -> bool {
    Tables::STRIPPED_GONE.contains(&hash(c))
}

#[inline]
pub fn loops_open(c: &Container<'_>) -> bool {
    Tables::LOOPS_OPEN.contains(&hash(c))
}

#[inline]
pub fn idle_lds_reads(c: &Container<'_>) -> bool {
    Tables::IDLE_LDS_READS.contains(&hash(c))
}

#[inline]
pub fn enter(rules: Rules) -> RulesGuard {
    RulesGuard(ACTIVE_RULES.replace(rules))
}

#[inline]
pub fn enter_hash(hash: u64) -> HashGuard {
    HashGuard(ACTIVE_HASH.replace(hash))
}

#[inline]
pub fn enter_lowering(lowering: Lowering) -> LoweringGuard {
    LoweringGuard(ACTIVE_LOWERING.replace(lowering))
}

#[inline(always)]
pub fn current() -> Rules {
    ACTIVE_RULES.get()
}

#[inline(always)]
pub fn current_hash() -> u64 {
    ACTIVE_HASH.get()
}

#[inline(always)]
pub fn current_lowering() -> Lowering {
    ACTIVE_LOWERING.get()
}

/*Water temporal resolve fallback ray-ID guard helpers.*/
pub const WATER_REJECT_BIT: u32 = 1 << 29;

#[inline]
pub fn water_ray_load(h: u64, place: Option<(u8, u32)>) -> bool {
    h == Tables::WATER_RESOLVE_HASH && place == Some(Tables::WATER_RAY_ID_SLOT)
}

#[inline]
pub fn water_fallback_load(h: u64, offset: usize) -> bool {
    h == Tables::WATER_RESOLVE_HASH && Tables::WATER_FALLBACK_OFFSETS.contains(&offset)
}

#[inline]
pub fn water_ray_view(
    radiance: Option<(u8, u32)>,
    user_data: u8,
    used: &[UsedResource],
) -> Option<(u8, u32)> {
    (radiance == Some(Tables::WATER_RADIANCE_SLOT)
        && used.iter().any(|u| {
            u.root == RootType::Table
                && u.kind == ResourceType::Srv
                && u.user_data == user_data
                && (u.slot, u.table_offset_dwords) == Tables::WATER_RAY_ID_SLOT
                && u.dwords == 8
        }))
    .then_some(Tables::WATER_RAY_ID_SLOT)
}

/*LDS allocation override in bytes for code patches that widen group shared memory.*/
#[inline]
fn lds_override(len: usize, fnv: u64) -> Option<u32> {
    Tables::LDS_BYTES
        .iter()
        .find(|e| e.0 == len && e.1 == fnv)
        .map(|e| e.2)
}

#[inline]
pub fn lds_bytes(code: &[u8], cs: &crate::ShaderIr::Native::ComputeIo) -> u32 {
    if !Tables::LDS_BYTES.iter().any(|e| e.0 == code.len()) {
        return cs.lds_bytes();
    }
    lds_override(code.len(), code_key(code)).unwrap_or_else(|| cs.lds_bytes())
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

/*Length-indexed view over CODE so non-matching shaders skip FNV-1a hashing.*/
struct CodeIndex {
    min_len: usize,
    max_len: usize,
    any_every_host: bool,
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

const LANE_PAIR_HASH: u64 = 0xceb5_eb68_cd99_cb07;

#[inline]
pub fn want_lane_pairs(c: &Container<'_>) -> bool {
    let h = hash(c);
    h == LANE_PAIR_HASH || rule_of(h) == Some(Rule::LanePairs)
}

/*Canonical digest of every active per-hash rule for shader cache keying.*/
pub fn rules_for(container: &[u8]) -> [u8; 32] {
    let Ok(parsed) = Container::parse(container) else {
        return [0u8; 32];
    };

    let h = hash(&parsed);
    let wave32 = super::host_uses_wave32();
    let index = code_index();
    let mut hasher = blake3::Hasher::new();
    let mut any = false;

    if let Some(dxil) = parsed.part(FourCC::DXIL)
        && let Ok(progs) = crate::ShaderIr::native_programs(dxil.data)
    {
        for native in &progs {
            let len = native.code.len();
            let mut cached_fnv: Option<u64> = None;
            if index.has_rules(wave32)
                && let Some((bucket, fnv)) = index.match_code(&native.code, wave32)
            {
                cached_fnv = Some(fnv);
                for &(_, idx) in bucket {
                    let rule = &CODE[idx];
                    if (rule.every_host || wave32) && rule.fnv == fnv {
                        hasher.update(&1u64.to_le_bytes());
                        hasher.update(&(rule.len as u64).to_le_bytes());
                        hasher.update(&rule.fnv.to_le_bytes());
                        hasher.update(&(rule.from as u64).to_le_bytes());
                        hasher.update(&(rule.to as u64).to_le_bytes());
                        for &w in rule.words {
                            hasher.update(&w.to_le_bytes());
                        }
                        hasher.update(&[u8::from(rule.every_host)]);
                        any = true;
                    }
                }
            }
            if Tables::LDS_BYTES.iter().any(|e| e.0 == len) {
                let fnv = cached_fnv.unwrap_or_else(|| code_key(&native.code));
                if let Some(bytes) = lds_override(len, fnv) {
                    hasher.update(&10u64.to_le_bytes());
                    hasher.update(&bytes.to_le_bytes());
                    any = true;
                }
            }
        }
    }

    let r = rules(&parsed);
    if r != Rules::default() {
        hasher.update(&2u64.to_le_bytes());
        hasher.update(&[u8::from(r.swizzle_exec)]);
        hasher.update(&(r.unread.len() as u64).to_le_bytes());
        for u in r.unread {
            hasher.update(&(u.join as u64).to_le_bytes());
            hasher.update(&(u.from as u64).to_le_bytes());
            for &reg in u.regs {
                match reg {
                    Reg::S(n) => hasher.update(&[0, n]),
                    Reg::Scc => hasher.update(&[1, 0]),
                    Reg::V(n) => hasher.update(&[2, n]),
                };
            }
        }
        any = true;
    }

    if let Some(rule) = rule_of(h) {
        hasher.update(&3u64.to_le_bytes());
        let tag: u8 = match rule {
            Rule::WaveWide => 0,
            Rule::LanePairs => 1,
            Rule::ConsoleBranches => 2,
            Rule::WaveWideMade => 3,
            Rule::LocalWaves => 4,
        };
        hasher.update(&[tag]);
        any = true;
    }

    let l = lowering_of(h);
    if l != Lowering::default() {
        hasher.update(&4u64.to_le_bytes());
        hasher.update(&[
            u8::from(l.alike),
            u8::from(l.ordered_views),
            u8::from(l.bounded_scalar_reads),
        ]);
        if let Some(dwords) = l.own_barriers {
            hasher.update(&[1]);
            hasher.update(&dwords.to_le_bytes());
        } else {
            hasher.update(&[0]);
        }
        any = true;
    }

    if Tables::IDLE_LDS_READS.contains(&h) {
        hasher.update(&5u64.to_le_bytes());
        any = true;
    }
    if Tables::STRIPPED_GONE.contains(&h) {
        hasher.update(&6u64.to_le_bytes());
        any = true;
    }
    if Tables::LOOPS_OPEN.contains(&h) {
        hasher.update(&7u64.to_le_bytes());
        any = true;
    }
    if h == Tables::WATER_RESOLVE_HASH {
        hasher.update(&11u64.to_le_bytes());
        hasher.update(&WATER_REJECT_BIT.to_le_bytes());
        any = true;
    }
    if h == LANE_PAIR_HASH {
        hasher.update(&12u64.to_le_bytes());
        any = true;
    }

    if any {
        *hasher.finalize().as_bytes()
    } else {
        [0u8; 32]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_program_rules_have_unique_keys() {
        let mut keys = std::collections::HashSet::new();
        for &(key, _) in Tables::WHOLE_RULES {
            assert!(keys.insert(key), "duplicate whole-program translation rule");
        }
    }

    #[test]
    fn unknown_synthetic_program_has_default_rules() {
        assert_eq!(rule_of(0), None);
        assert_eq!(lowering_of(0), Lowering::default());
        assert_eq!(rules_for(b"synthetic non-container fixture"), [0; 32]);
    }
}
