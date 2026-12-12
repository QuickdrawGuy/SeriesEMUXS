#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operand {
    Scalar { code: u8, dwords: u8 },
    Vector { reg: u8, dwords: u8 },

    Const(u8),

    Literal(u32),

    Attr { index: u8, chan: u8, high: bool },
}


pub const NULL: u8 = 125;

pub(in crate::ShaderIr::Gfx10::FieldLayouts) const VCC: u8 = 106;

pub(in crate::ShaderIr::Gfx10::FieldLayouts) const EXEC: u8 = 126;


#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cache {
    pub glc: bool,
    pub slc: bool,
    pub dlc: bool,
}


#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fields {
    Sop {
        dst: Option<Operand>,
        src: Vec<Operand>,
        imm: Option<u16>,
    },

    Sopp {
        imm: u16,
    },
    Smem {
        data: Option<Operand>,
        base: Operand,

        offset: i32,
        soffset: Operand,
        cache: Cache,
    },
    Valu(Valu),
    Vintrp {
        dst: Operand,

        src: Operand,
        attr: Operand,
    },
    Ds {
        dst: Option<Operand>,
        addr: Option<Operand>,
        data: Vec<Operand>,
        offset0: u8,
        offset1: u8,
        gds: bool,
    },

    Buffer {
        data: Option<Operand>,
        addr: Operand,
        rsrc: Operand,
        soffset: Operand,
        offset: u16,
        offen: bool,
        idxen: bool,
        format: Option<u8>,
        lds: bool,
        tfe: bool,
        cache: Cache,
    },
    Image {
        data: Operand,

        addr: Vec<Operand>,
        rsrc: Operand,
        sampler: Option<Operand>,
        dmask: u8,
        dim: u8,
        unorm: bool,
        r128: bool,
        a16: bool,
        d16: bool,
        tfe: bool,
        lwe: bool,
        cache: Cache,
    },

    Flat {
        dst: Option<Operand>,
        addr: Option<Operand>,
        data: Option<Operand>,
        saddr: Option<Operand>,
        offset: i16,
        lds: bool,
        cache: Cache,
    },
    Exp {
        target: u8,

        src: [Option<Operand>; 4],
        compr: bool,
        done: bool,
        vm: bool,
    },
}


#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Valu {
    pub dst: Option<Operand>,

    pub carry: Option<Operand>,

    pub src: Vec<Operand>,

    pub neg: u8,
    pub abs: u8,

    pub neg_hi: u8,

    pub opsel: u8,
    pub opsel_hi: u8,
    pub clamp: bool,

    pub omod: u8,
    pub sdwa: Option<Sdwa>,
    pub dpp: Option<Dpp>,
}


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sdwa {
    pub dst_sel: u8,

    pub dst_unused: u8,
    pub src_sel: [u8; 2],

    pub sext: u8,
}


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dpp {
    Row {
        ctrl: u16,
        row_mask: u8,
        bank_mask: u8,
        bound_ctrl: bool,
        fi: bool,
    },

    Lanes {
        sel: u32,
        fi: bool,
    },
}

