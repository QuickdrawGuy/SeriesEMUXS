mod FieldLayouts;
mod Opcodes;
mod Sp3;

pub use FieldLayouts::{Cache, Dpp, Fields, NULL, Operand, Sdwa, Valu};

use crate::ShaderIr::ShaderError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Encoding {
    Sop2,
    Sopk,
    Sop1,
    Sopc,
    Sopp,
    Smem,
    Vop2,
    Vop1,
    Vopc,
    Vop3,
    Vop3p,
    Vintrp,
    Ds,
    Mubuf,
    Mtbuf,
    Mimg,
    Exp,
    Flat,
    Global,
    Scratch,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Words {
    data: [u32; 5],
    len: u8,
}

impl Words {
    #[inline]
    pub const fn one(w: u32) -> Self {
        Self {
            data: [w, 0, 0, 0, 0],
            len: 1,
        }
    }

    #[inline]
    pub fn as_slice(&self) -> &[u32] {
        &self.data[..usize::from(self.len)]
    }
}

impl std::ops::Deref for Words {
    type Target = [u32];
    #[inline]
    fn deref(&self) -> &[u32] {
        self.as_slice()
    }
}

impl AsRef<[u32]> for Words {
    #[inline]
    fn as_ref(&self) -> &[u32] {
        self.as_slice()
    }
}

impl std::fmt::Debug for Words {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.as_slice().fmt(f)
    }
}

impl PartialEq<[u32]> for Words {
    fn eq(&self, other: &[u32]) -> bool {
        self.as_slice() == other
    }
}

impl PartialEq<&[u32]> for Words {
    fn eq(&self, other: &&[u32]) -> bool {
        self.as_slice() == *other
    }
}

impl PartialEq<Vec<u32>> for Words {
    fn eq(&self, other: &Vec<u32>) -> bool {
        self.as_slice() == other.as_slice()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instruction {
    pub offset: usize,
    pub encoding: Encoding,
    pub opcode: u16,

    pub words: Words,
}

impl Instruction {
    #[inline]
    pub fn name(&self) -> Option<&'static str> {
        name(self.encoding, self.opcode)
    }
}

pub fn decode(code: &[u8]) -> Result<Vec<Instruction>, ShaderError> {
    if !code.len().is_multiple_of(4) {
        return Err(isa(code.len(), "code size is not a multiple of 4"));
    }
    let slots = code.len() / 4;
    let mut found: Vec<Option<Instruction>> = vec![None; slots];
    let mut pending = vec![0usize];
    while let Some(mut offset) = pending.pop() {
        while found.get(offset >> 2).is_none_or(Option::is_none) {
            let inst = instruction(code, offset)?;
            let next = offset + 4 * inst.words.len();
            let flow = control(&inst, code.len(), |at| {
                found[..(at >> 2).min(slots)]
                    .iter()
                    .rev()
                    .find_map(Option::as_ref)
            })?;
            found[offset >> 2] = Some(inst);
            match flow {
                Flow::Next => offset = next,
                Flow::Stop => break,
                Flow::Jump(target) => offset = target,
                Flow::Branch(target) => {
                    pending.push(target);
                    offset = next;
                }
            }
        }
    }
    let list: Vec<Instruction> = found.into_iter().flatten().collect();
    if let Some(w) = list
        .windows(2)
        .find(|w| w[0].offset + 4 * w[0].words.len() > w[1].offset)
    {
        return Err(isa(w[1].offset, "a branch lands inside an instruction"));
    }
    Ok(list)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flow {
    Next,

    Stop,
    Jump(usize),

    Branch(usize),
}

pub(crate) fn control<'a>(
    inst: &Instruction,
    len: usize,
    before: impl Fn(usize) -> Option<&'a Instruction>,
) -> Result<Flow, ShaderError> {
    Ok(match flow(inst, inst.offset + 4 * inst.words.len(), len)? {
        Flow::Stop if inst.name() == Some("s_setpc_b64") => {
            far_jump(before, inst, len)?.map_or(Flow::Stop, Flow::Jump)
        }
        flow => flow,
    })
}

fn flow(inst: &Instruction, next: usize, len: usize) -> Result<Flow, ShaderError> {
    let target = || {
        let delta = 4 * i64::from(inst.words[0] as u16 as i16);
        usize::try_from(next as i64 + delta)
            .ok()
            .filter(|&t| t < len)
            .ok_or(isa(inst.offset, "branch target outside the code"))
    };
    Ok(match (inst.encoding, inst.name().unwrap_or("")) {
        (
            Encoding::Sopp,
            "s_endpgm" | "s_endpgm_saved" | "s_endpgm_ordered_ps_done" | "s_code_end",
        ) => Flow::Stop,
        (Encoding::Sopp, "s_branch") => Flow::Jump(target()?),
        (Encoding::Sopp, name) if name.starts_with("s_cbranch_") => Flow::Branch(target()?),
        (Encoding::Sopk, "s_call_b64") => Flow::Branch(target()?),

        (Encoding::Sop1, "s_setpc_b64") => Flow::Stop,
        _ => Flow::Next,
    })
}

fn far_jump<'a>(
    before: impl Fn(usize) -> Option<&'a Instruction>,
    setpc: &Instruction,
    len: usize,
) -> Result<Option<usize>, ShaderError> {
    let n = setpc.words[0] & 0xFF;
    let mut delta = None;
    let mut at = setpc.offset;
    for _ in 0..4 {
        let Some(prev) = before(at) else {
            break;
        };
        if prev.offset + 4 * prev.words.len() != at {
            break;
        }
        let w = prev.words[0];
        let (sdst, ssrc0, ssrc1) = ((w >> 16) & 0x7F, w & 0xFF, (w >> 8) & 0xFF);
        match (prev.encoding, prev.name()) {
            (Encoding::Sop2, Some(op @ ("s_add_u32" | "s_sub_u32")))
                if sdst == n && ssrc0 == n && ssrc1 == 0xFF && delta.is_none() =>
            {
                let literal = i64::from(prev.words[1] as i32);
                delta = Some(if op == "s_add_u32" { literal } else { -literal });
            }
            (Encoding::Sop1, Some("s_getpc_b64")) if sdst == n => {
                let Some(delta) = delta else { break };

                return usize::try_from(prev.offset as i64 + 4 + delta)
                    .ok()
                    .filter(|&t| t < len)
                    .map(Some)
                    .ok_or(isa(setpc.offset, "far jump target outside the code"));
            }
            _ => {}
        }
        at = prev.offset;
    }
    Ok(None)
}

fn instruction(code: &[u8], offset: usize) -> Result<Instruction, ShaderError> {
    let word = |i: usize| {
        code.get(offset + 4 * i..offset + 4 * i + 4)
            .map(|b| u32::from_le_bytes(b.try_into().expect("4 bytes")))
            .ok_or(isa(offset, "instruction runs past the end of the code"))
    };
    let w = word(0)?;
    let (encoding, opcode, len) = if w >> 31 == 0 {
        let src0 = w & 0x1FF;

        let extra = usize::from(matches!(src0, 0xFF | 0xF9 | 0xFA | 0xE9 | 0xEA));
        match w >> 25 {
            0x3F => (Encoding::Vop1, (w >> 9) & 0xFF, 1 + extra),
            0x3E => (Encoding::Vopc, (w >> 17) & 0xFF, 1 + extra),
            op => {
                let mk_ak = name(Encoding::Vop2, op as u16).is_some_and(|n| {
                    matches!(
                        n,
                        "v_madmk_f32"
                            | "v_madak_f32"
                            | "v_fmamk_f32"
                            | "v_fmaak_f32"
                            | "v_madmk_f16"
                            | "v_madak_f16"
                            | "v_fmamk_f16"
                            | "v_fmaak_f16"
                    )
                });
                (Encoding::Vop2, op, 1 + extra.max(usize::from(mk_ak)))
            }
        }
    } else if w >> 30 == 0b10 {
        let literal = |srcs: &[u32]| 1 + usize::from(srcs.contains(&0xFF));
        match w >> 23 {
            0x17D => (Encoding::Sop1, (w >> 8) & 0xFF, literal(&[w & 0xFF])),
            0x17E => (
                Encoding::Sopc,
                (w >> 16) & 0x7F,
                literal(&[w & 0xFF, (w >> 8) & 0xFF]),
            ),
            0x17F => (Encoding::Sopp, (w >> 16) & 0x7F, 1),
            _ if w >> 28 == 0b1011 => {
                let op = (w >> 23) & 0x1F;
                let imm32 = name(Encoding::Sopk, op as u16) == Some("s_setreg_imm32_b32");
                (Encoding::Sopk, op, 1 + usize::from(imm32))
            }
            _ => (
                Encoding::Sop2,
                (w >> 23) & 0x7F,
                literal(&[w & 0xFF, (w >> 8) & 0xFF]),
            ),
        }
    } else {
        let vop3 =
            |w1: u32| 2 + usize::from([w1, w1 >> 9, w1 >> 18].iter().any(|s| s & 0x1FF == 0xFF));
        match w >> 26 {
            0x32 => (Encoding::Vintrp, (w >> 16) & 0x3, 1),
            0x33 => (Encoding::Vop3p, (w >> 16) & 0x7F, vop3(word(1)?)),
            0x35 => (Encoding::Vop3, (w >> 16) & 0x3FF, vop3(word(1)?)),
            0x36 => (Encoding::Ds, (w >> 18) & 0xFF, 2),
            0x37 => {
                let encoding = match (w >> 14) & 3 {
                    0 => Encoding::Flat,
                    1 => Encoding::Scratch,
                    2 => Encoding::Global,
                    _ => return Err(isa(offset, "reserved FLAT segment")),
                };
                (encoding, (w >> 18) & 0x7F, 2)
            }
            0x38 => (Encoding::Mubuf, (w >> 18) & 0x7F | (w >> 25 & 1) << 7, 2),
            0x3A => (
                Encoding::Mtbuf,
                (w >> 16) & 0x7 | (word(1)? >> 21 & 1) << 3,
                2,
            ),

            0x3C => (
                Encoding::Mimg,
                (w >> 18) & 0x7F | (w & 1) << 7,
                2 + (w as usize >> 1 & 3),
            ),
            0x3D => (Encoding::Smem, (w >> 18) & 0xFF, 2),
            0x3E => (Encoding::Exp, 0, 2),
            _ => return Err(isa(offset, "unknown encoding")),
        }
    };
    let mut data = [0u32; 5];
    data[0] = w;
    for (i, slot) in data.iter_mut().enumerate().take(len).skip(1) {
        *slot = word(i)?;
    }
    Ok(Instruction {
        offset,
        encoding,
        opcode: opcode as u16,
        words: Words {
            data,
            len: len as u8,
        },
    })
}

const fn make_table<const N: usize>(pairs: &[(u16, &'static str)]) -> [Option<&'static str>; N] {
    let mut out = [None; N];
    let mut i = 0;
    while i < pairs.len() {
        let (op, s) = pairs[i];
        out[op as usize] = Some(s);
        i += 1;
    }
    out
}

const SOP2_LUT: [Option<&'static str>; 0x40] = make_table(Opcodes::SOP2);
const SOPK_LUT: [Option<&'static str>; 0x20] = make_table(Opcodes::SOPK);
const SOP1_LUT: [Option<&'static str>; 0x50] = make_table(Opcodes::SOP1);
const SOPC_LUT: [Option<&'static str>; 0x20] = make_table(Opcodes::SOPC);
const SOPP_LUT: [Option<&'static str>; 0x30] = make_table(Opcodes::SOPP);
const SMEM_LUT: [Option<&'static str>; 0xB0] = make_table(Opcodes::SMEM);
const VOP2_LUT: [Option<&'static str>; 0x40] = make_table(Opcodes::VOP2);
const VOP1_LUT: [Option<&'static str>; 0x70] = make_table(Opcodes::VOP1);
const VOPC_LUT: [Option<&'static str>; 0x100] = make_table(Opcodes::VOPC);
const VOP3_LUT: [Option<&'static str>; 0x380] = make_table(Opcodes::VOP3);
const VOP3P_LUT: [Option<&'static str>; 0x30] = make_table(Opcodes::VOP3P);
const VINTRP_LUT: [Option<&'static str>; 4] = make_table(Opcodes::VINTRP);
const DS_LUT: [Option<&'static str>; 0x100] = make_table(Opcodes::DS);
const MUBUF_LUT: [Option<&'static str>; 0x90] = make_table(Opcodes::MUBUF);
const MTBUF_LUT: [Option<&'static str>; 0x10] = make_table(Opcodes::MTBUF);
const MIMG_LUT: [Option<&'static str>; 0xF0] = make_table(Opcodes::MIMG);
const FLAT_LUT: [Option<&'static str>; 0x68] = make_table(Opcodes::FLAT);
const GLOBAL_LUT: [Option<&'static str>; 0x68] = make_table(Opcodes::GLOBAL);
const SCRATCH_LUT: [Option<&'static str>; 0x30] = make_table(Opcodes::SCRATCH);

#[inline]
fn name(encoding: Encoding, opcode: u16) -> Option<&'static str> {
    let (table, op): (&[Option<&'static str>], usize) = match encoding {
        Encoding::Sop2 => (&SOP2_LUT, usize::from(opcode)),
        Encoding::Sopk => (&SOPK_LUT, usize::from(opcode)),
        Encoding::Sop1 => (&SOP1_LUT, usize::from(opcode)),
        Encoding::Sopc => (&SOPC_LUT, usize::from(opcode)),
        Encoding::Sopp => (&SOPP_LUT, usize::from(opcode)),
        Encoding::Smem => (&SMEM_LUT, usize::from(opcode)),
        Encoding::Vop2 => (&VOP2_LUT, usize::from(opcode)),
        Encoding::Vop1 => (&VOP1_LUT, usize::from(opcode)),
        Encoding::Vopc => (&VOPC_LUT, usize::from(opcode)),

        Encoding::Vop3 => match opcode {
            0x000..0x100 => (&VOPC_LUT, usize::from(opcode)),
            0x100..0x140 => (&VOP2_LUT, usize::from(opcode - 0x100)),
            0x180..0x200 => (&VOP1_LUT, usize::from(opcode - 0x180)),
            _ => (&VOP3_LUT, usize::from(opcode)),
        },
        Encoding::Vop3p => (&VOP3P_LUT, usize::from(opcode)),
        Encoding::Vintrp => (&VINTRP_LUT, usize::from(opcode)),
        Encoding::Ds => (&DS_LUT, usize::from(opcode)),
        Encoding::Mubuf => (&MUBUF_LUT, usize::from(opcode)),
        Encoding::Mtbuf => (&MTBUF_LUT, usize::from(opcode)),
        Encoding::Mimg => (&MIMG_LUT, usize::from(opcode)),
        Encoding::Exp => return Some("exp"),
        Encoding::Flat => (&FLAT_LUT, usize::from(opcode)),
        Encoding::Global => (&GLOBAL_LUT, usize::from(opcode)),
        Encoding::Scratch => (&SCRATCH_LUT, usize::from(opcode)),
    };
    table.get(op).copied().flatten()
}

fn isa(offset: usize, reason: &'static str) -> ShaderError {
    ShaderError::Isa { offset, reason }
}
