#![cfg(windows)]

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, EXCEPTION_CONTINUE_EXECUTION};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READWRITE, PAGE_EXECUTE_WRITECOPY,
    PAGE_GUARD, PAGE_NOACCESS, PAGE_READWRITE, PAGE_WRITECOPY, VirtualQuery,
};
use windows_sys::Win32::System::Threading::GetCurrentProcessorNumber;

const MAX_FETCH_BYTES: usize = 24;

const MAX_STEP_BYTES: usize = 16 * 1024 * 1024;
const MAX_STEP_LINES: usize = MAX_STEP_BYTES / 64;

const CACHE_HIT_BUDGET: u32 = 4096;

const STATUS_FLAGS_MASK: u32 = 0x08D5;

const DEC_FLAGS_MASK: u32 = 0x08D4;

static EMULATED_COUNT: AtomicU64 = AtomicU64::new(0);
static VIRTUAL_QUERY_COUNT: AtomicU64 = AtomicU64::new(0);
static ZEROED_BYTES: AtomicU64 = AtomicU64::new(0);

#[allow(dead_code)]
pub fn emulated_count() -> u64 {
    EMULATED_COUNT.load(Relaxed)
}

#[allow(dead_code)]
pub fn virtual_query_count() -> u64 {
    VIRTUAL_QUERY_COUNT.load(Relaxed)
}

#[allow(dead_code)]
pub fn zeroed_bytes() -> u64 {
    ZEROED_BYTES.load(Relaxed)
}

fn cache_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        None::<std::ffi::OsString>.is_none_or(|v| v != "1")
            && None::<std::ffi::OsString>.is_none_or(|v| v != "1")
    })
}

#[derive(Clone, Copy)]
struct WritableSpan {
    start: usize,
    end: usize,
}

#[derive(Clone, Copy)]
struct WritableCache {
    spans: [WritableSpan; 8],
    hits: u32,
}

impl WritableCache {
    const fn empty() -> Self {
        Self {
            spans: [WritableSpan { start: 0, end: 0 }; 8],
            hits: 0,
        }
    }

    fn lookup(&mut self, addr: usize, end: usize) -> Option<usize> {
        if self.hits >= CACHE_HIT_BUDGET {
            *self = Self::empty();
            return None;
        }
        for i in 0..self.spans.len() {
            let s = self.spans[i];
            if addr >= s.start && end <= s.end {
                self.hits += 1;
                if i != 0 {
                    self.spans[..=i].rotate_right(1);
                }
                return Some(s.end);
            }
        }
        None
    }

    fn insert(&mut self, start: usize, end: usize) {
        self.spans.rotate_right(1);
        self.spans[0] = WritableSpan { start, end };
    }
}

thread_local! {
    static WRITABLE_CACHE: Cell<WritableCache> = const { Cell::new(WritableCache::empty()) };
}

fn writable_span_end(addr: usize, len: usize) -> Option<usize> {
    let end = addr.checked_add(len)?;
    if cache_enabled() {
        let cached = WRITABLE_CACHE.with(|cell| {
            let mut cache = cell.get();
            let hit = cache.lookup(addr, end);
            cell.set(cache);
            hit
        });
        if let Some(span_end) = cached {
            return Some(span_end);
        }
    }

    let mut mbi = MEMORY_BASIC_INFORMATION::default();
    VIRTUAL_QUERY_COUNT.fetch_add(1, Relaxed);
    // SAFETY: `mbi` is valid writable storage for `VirtualQuery`.
    let got = unsafe {
        VirtualQuery(
            addr as *const _,
            &mut mbi,
            size_of::<MEMORY_BASIC_INFORMATION>(),
        )
    };
    if got == 0 || mbi.State != MEM_COMMIT {
        return None;
    }
    let prot = mbi.Protect;
    if (prot & (PAGE_GUARD | PAGE_NOACCESS)) != 0 {
        return None;
    }
    let base = prot & 0xFF;
    let writable = matches!(
        base,
        PAGE_READWRITE | PAGE_WRITECOPY | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY
    );
    if !writable {
        return None;
    }
    let span_start = mbi.BaseAddress as usize;
    let span_end = span_start.saturating_add(mbi.RegionSize);
    if end > span_end {
        return None;
    }
    if cache_enabled() {
        WRITABLE_CACHE.with(|cell| {
            let mut cache = cell.get();
            cache.insert(span_start, span_end);
            cell.set(cache);
        });
    }
    Some(span_end)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CmpKind {
    Below,

    BelowOrEqual,

    NotEqual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ClzeroLoopKind {
    PointerCmp {
        end_reg: u8,
        kind: CmpKind,

        reversed_cmp: bool,
    },
    Counted {
        count_reg: u8,

        is_dec: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ClzeroLoop {
    kind: ClzeroLoopKind,

    len: usize,
}

fn match_clzero_loop(code: &[u8], clzero_len: usize) -> Option<ClzeroLoop> {
    let after_add = clzero_len + 4;
    if code.get(clzero_len..after_add)? != [0x48, 0x83, 0xC0, 0x40] {
        return None;
    }

    if let Some(&[rex, op, modrm, jcc, rel8]) = code.get(after_add..after_add + 5)
        && (rex & 0xFA) == 0x48
        && matches!(op, 0x39 | 0x3B)
        && (modrm >> 6) == 3
    {
        let loop_len = after_add + 5;
        if i32::from(rel8 as i8) == -(loop_len as i32) {
            let reg_field = ((modrm >> 3) & 7) | (((rex >> 2) & 1) << 3);
            let rm_field = (modrm & 7) | ((rex & 1) << 3);

            let (lhs, rhs) = if op == 0x39 {
                (rm_field, reg_field)
            } else {
                (reg_field, rm_field)
            };
            if lhs == 0 && rhs != 0 {
                let cmp_kind = match jcc {
                    0x72 => Some(CmpKind::Below),
                    0x76 => Some(CmpKind::BelowOrEqual),
                    0x75 => Some(CmpKind::NotEqual),
                    _ => None,
                };
                if let Some(kind) = cmp_kind {
                    return Some(ClzeroLoop {
                        kind: ClzeroLoopKind::PointerCmp {
                            end_reg: rhs,
                            kind,
                            reversed_cmp: false,
                        },
                        len: loop_len,
                    });
                }
            } else if rhs == 0 && lhs != 0 {
                let cmp_kind = match jcc {
                    0x77 => Some(CmpKind::Below),
                    0x73 => Some(CmpKind::BelowOrEqual),
                    0x75 => Some(CmpKind::NotEqual),
                    _ => None,
                };
                if let Some(kind) = cmp_kind {
                    return Some(ClzeroLoop {
                        kind: ClzeroLoopKind::PointerCmp {
                            end_reg: lhs,
                            kind,
                            reversed_cmp: true,
                        },
                        len: loop_len,
                    });
                }
            }
        }
    }

    if let Some(&[rex, 0x83, modrm, 0x01, 0x75, rel8]) = code.get(after_add..after_add + 6)
        && matches!(rex, 0x48 | 0x49)
        && (modrm & 0xF8) == 0xE8
    {
        let loop_len = after_add + 6;
        let count_reg = (modrm & 7) | ((rex & 1) << 3);
        if count_reg != 0 && i32::from(rel8 as i8) == -(loop_len as i32) {
            return Some(ClzeroLoop {
                kind: ClzeroLoopKind::Counted {
                    count_reg,
                    is_dec: false,
                },
                len: loop_len,
            });
        }
    }

    if let Some(&[rex, 0xFF, modrm, 0x75, rel8]) = code.get(after_add..after_add + 5)
        && matches!(rex, 0x48 | 0x49)
        && (modrm & 0xF8) == 0xC8
    {
        let loop_len = after_add + 5;
        let count_reg = (modrm & 7) | ((rex & 1) << 3);
        if count_reg != 0 && i32::from(rel8 as i8) == -(loop_len as i32) {
            return Some(ClzeroLoop {
                kind: ClzeroLoopKind::Counted {
                    count_reg,
                    is_dec: true,
                },
                len: loop_len,
            });
        }
    }

    None
}

fn gpr_mut(ctx: &mut CONTEXT, reg: u8) -> &mut u64 {
    match reg & 15 {
        0 => &mut ctx.Rax,
        1 => &mut ctx.Rcx,
        2 => &mut ctx.Rdx,
        3 => &mut ctx.Rbx,
        4 => &mut ctx.Rsp,
        5 => &mut ctx.Rbp,
        6 => &mut ctx.Rsi,
        7 => &mut ctx.Rdi,
        8 => &mut ctx.R8,
        9 => &mut ctx.R9,
        10 => &mut ctx.R10,
        11 => &mut ctx.R11,
        12 => &mut ctx.R12,
        13 => &mut ctx.R13,
        14 => &mut ctx.R14,
        _ => &mut ctx.R15,
    }
}

fn sub_flags(a: u64, b: u64) -> u32 {
    let r = a.wrapping_sub(b);
    let cf = u32::from(a < b);
    let pf = u32::from((r as u8).count_ones().is_multiple_of(2)) << 2;
    let af = (((a ^ b ^ r) >> 4) as u32 & 1) << 4;
    let zf = u32::from(r == 0) << 6;
    let sf = ((r >> 63) as u32) << 7;
    let of = ((((a ^ b) & (a ^ r)) >> 63) as u32) << 11;
    cf | pf | af | zf | sf | of
}

fn try_step_clzero_loop(ctx: &mut CONTEXT, lp: ClzeroLoop) -> bool {
    let cur = ctx.Rax;
    let line0 = (cur as usize) & !63usize;
    let Some(span_end) = writable_span_end(line0, 64) else {
        return false;
    };
    let max_iters_in_span = span_end.saturating_sub(line0) / 64;
    if max_iters_in_span == 0 {
        return false;
    }

    let total_iters: u64 = match lp.kind {
        ClzeroLoopKind::PointerCmp { end_reg, kind, .. } => {
            let end = *gpr_mut(ctx, end_reg);
            match kind {
                CmpKind::Below => {
                    if cur >= end {
                        return false;
                    }
                    let diff = end - cur;
                    let iters = diff.div_ceil(64);

                    if cur.checked_add(iters.saturating_mul(64)).is_none() {
                        return false;
                    }
                    iters
                }
                CmpKind::BelowOrEqual => {
                    if cur > end {
                        return false;
                    }
                    let diff = end - cur;
                    let iters = (diff / 64).saturating_add(1);
                    if cur.checked_add(iters.saturating_mul(64)).is_none() {
                        return false;
                    }
                    iters
                }
                CmpKind::NotEqual => {
                    if cur >= end || !(end - cur).is_multiple_of(64) {
                        return false;
                    }
                    (end - cur) / 64
                }
            }
        }
        ClzeroLoopKind::Counted { count_reg, .. } => {
            let cnt = *gpr_mut(ctx, count_reg);
            if cnt == 0 || cur.checked_add(cnt.saturating_mul(64)).is_none() {
                return false;
            }
            cnt
        }
    };

    if total_iters == 0 {
        return false;
    }

    let step_cap = max_iters_in_span.min(MAX_STEP_LINES) as u64;
    if total_iters <= step_cap {
        let bytes = (total_iters as usize) * 64;
        // SAFETY: `[line0, line0 + bytes)` lies strictly inside `[line0, span_end)`,

        unsafe { std::ptr::write_bytes(line0 as *mut u8, 0, bytes) };
        let final_rax = cur + bytes as u64;
        ctx.Rax = final_rax;
        match lp.kind {
            ClzeroLoopKind::PointerCmp {
                end_reg,
                reversed_cmp,
                ..
            } => {
                let end = *gpr_mut(ctx, end_reg);
                let flags = if reversed_cmp {
                    sub_flags(end, final_rax)
                } else {
                    sub_flags(final_rax, end)
                };
                ctx.EFlags = (ctx.EFlags & !STATUS_FLAGS_MASK) | flags;
            }
            ClzeroLoopKind::Counted { count_reg, is_dec } => {
                *gpr_mut(ctx, count_reg) = 0;

                let flags = sub_flags(1, 1);
                let mask = if is_dec {
                    DEC_FLAGS_MASK
                } else {
                    STATUS_FLAGS_MASK
                };
                ctx.EFlags = (ctx.EFlags & !mask) | (flags & mask);
            }
        }
        ctx.Rip += lp.len as u64;
        EMULATED_COUNT.fetch_add(1, Relaxed);
        ZEROED_BYTES.fetch_add(bytes as u64, Relaxed);
        return true;
    }

    let chunk = step_cap.min(total_iters - 1);
    if chunk < 2 {
        return false;
    }
    let bytes = (chunk as usize) * 64;
    // SAFETY: `[line0, line0 + bytes)` lies strictly inside `[line0, span_end)`.
    unsafe { std::ptr::write_bytes(line0 as *mut u8, 0, bytes) };
    ctx.Rax = cur + bytes as u64;
    if let ClzeroLoopKind::Counted { count_reg, .. } = lp.kind {
        *gpr_mut(ctx, count_reg) -= chunk;
    }
    EMULATED_COUNT.fetch_add(1, Relaxed);
    ZEROED_BYTES.fetch_add(bytes as u64, Relaxed);
    true
}

pub unsafe fn emulate(ctx: &mut CONTEXT) -> i32 {
    let rip = ctx.Rip as usize;
    if rip < 0x10000 {
        return 0;
    }

    let avail = (0x1000 - (rip & 0xFFF)).min(MAX_FETCH_BYTES);
    if avail < 3 {
        return 0;
    }
    let mut code = [0u8; MAX_FETCH_BYTES];
    // SAFETY: caller guarantees `Rip` lies on a readable code page.
    unsafe {
        std::ptr::copy_nonoverlapping(rip as *const u8, code.as_mut_ptr(), avail);
    }

    let mut i = 0usize;
    let mut has_66 = false;
    let mut has_67 = false;
    let mut has_f3 = false;
    let mut rex: u8 = 0;
    while i < avail {
        match code[i] {
            0x66 => {
                has_66 = true;
                i += 1;
            }
            0x67 => {
                has_67 = true;
                i += 1;
            }
            0xF3 => {
                has_f3 = true;
                i += 1;
            }
            b @ 0x40..=0x4F => {
                rex = b;
                i += 1;
                break;
            }
            _ => break,
        }
    }

    if i + 3 <= avail && code[i] == 0x0F && code[i + 1] == 0x01 {
        let insn_len = i + 3;
        match code[i + 2] {
            0xFC => {
                if !has_67 && !has_66 && !has_f3 {
                    if let Some(lp) = match_clzero_loop(&code[..avail], insn_len)
                        && try_step_clzero_loop(ctx, lp)
                    {
                        return EXCEPTION_CONTINUE_EXECUTION;
                    }
                }
                let raw_addr = if has_67 {
                    (ctx.Rax as u32) as usize
                } else {
                    ctx.Rax as usize
                };
                let line = raw_addr & !63usize;
                if writable_span_end(line, 64).is_none() {
                    return 0;
                }
                // SAFETY: verified writable committed 64-byte aligned line.
                unsafe { std::ptr::write_bytes(line as *mut u8, 0, 64) };
                ctx.Rip += insn_len as u64;
                EMULATED_COUNT.fetch_add(1, Relaxed);
                ZEROED_BYTES.fetch_add(64, Relaxed);
                return EXCEPTION_CONTINUE_EXECUTION;
            }

            0xFA => {
                ctx.Rip += insn_len as u64;
                EMULATED_COUNT.fetch_add(1, Relaxed);
                return EXCEPTION_CONTINUE_EXECUTION;
            }

            0xFB => {
                std::hint::spin_loop();
                ctx.Rip += insn_len as u64;
                EMULATED_COUNT.fetch_add(1, Relaxed);
                return EXCEPTION_CONTINUE_EXECUTION;
            }

            0xFD => {
                ctx.Rax = 0;
                ctx.Rdx = 0;
                ctx.Rip += insn_len as u64;
                EMULATED_COUNT.fetch_add(1, Relaxed);
                return EXCEPTION_CONTINUE_EXECUTION;
            }
            _ => {}
        }
    }

    if has_66 && !has_f3 && i + 3 <= avail && code[i] == 0x0F && code[i + 1] == 0xAE {
        let modrm = code[i + 2];
        let reg = (modrm >> 3) & 7;
        let mod_bits = (modrm >> 6) & 3;
        if reg == 6 && mod_bits != 3 {
            let rm = modrm & 7;
            let mut len = i + 3;
            let has_sib = rm == 4;
            if has_sib {
                if len >= avail {
                    return 0;
                }
                let sib = code[len];
                len += 1;
                if mod_bits == 0 && (sib & 7) == 5 {
                    len += 4;
                }
            }
            len += match mod_bits {
                0 if rm == 5 => 4,
                1 => 1,
                2 => 4,
                _ => 0,
            };
            if len <= avail {
                ctx.Rip += len as u64;
                EMULATED_COUNT.fetch_add(1, Relaxed);
                return EXCEPTION_CONTINUE_EXECUTION;
            }
        }
    }

    if has_f3 && !has_66 && i + 3 <= avail && code[i] == 0x0F && code[i + 1] == 0xC7 {
        let modrm = code[i + 2];
        if (modrm & 0xF8) == 0xF8 {
            let dst = (modrm & 7) | ((rex & 1) << 3);
            // SAFETY: plain query of current logical processor index.
            let cpu = unsafe { GetCurrentProcessorNumber() };
            *gpr_mut(ctx, dst) = u64::from(cpu);
            ctx.Rip += (i + 3) as u64;
            EMULATED_COUNT.fetch_add(1, Relaxed);
            return EXCEPTION_CONTINUE_EXECUTION;
        }
    }

    0
}

#[cfg(test)]
mod Tests;
