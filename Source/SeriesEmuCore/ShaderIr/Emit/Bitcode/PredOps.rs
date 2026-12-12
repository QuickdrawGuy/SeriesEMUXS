use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Ty(pub(in crate::ShaderIr::Emit::Bitcode) u32);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(in crate::ShaderIr::Emit::Bitcode) enum TypeDef {
    Void,
    Int(u32),
    Float,
    Double,

    Ptr(Ty, u32),
    Struct(Option<String>, Vec<Ty>),
    Array(u32, Ty),
    Func(Ty, Vec<Ty>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum V {
    Global(u32),
    Func(u32),
    Const(u32),
    Inst(u32),
}

pub(in crate::ShaderIr::Emit::Bitcode) struct Global {
    pub(in crate::ShaderIr::Emit::Bitcode) name: String,
    pub(in crate::ShaderIr::Emit::Bitcode) ty: Ty,

    pub(in crate::ShaderIr::Emit::Bitcode) ptr: Ty,
    pub(in crate::ShaderIr::Emit::Bitcode) space: u32,

    pub(in crate::ShaderIr::Emit::Bitcode) init: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(in crate::ShaderIr::Emit::Bitcode) enum Const {
    Int(i64),
    Float(u32),
    Undef,
    Aggregate(Vec<u32>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Bin {
    Add = 0,
    Sub = 1,
    Mul = 2,
    UDiv = 3,
    SDiv = 4,
    URem = 5,
    Shl = 7,
    LShr = 8,
    AShr = 9,
    And = 10,
    Or = 11,
    Xor = 12,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rmw {
    Xchg = 0,
    Add = 1,
    Sub = 2,
    And = 3,
    Or = 5,
    Xor = 6,
    Max = 7,
    Min = 8,
    UMax = 9,
    UMin = 10,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cast {
    Trunc = 0,
    ZExt = 1,
    SExt = 2,
    FpToUi = 3,
    FpToSi = 4,
    UiToFp = 5,
    SiToFp = 6,
    Bitcast = 11,
}

pub(crate) mod Pred {

    #[allow(dead_code)]
    pub const FALSE: u8 = 0;
    pub const OEQ: u8 = 1;
    pub const OGT: u8 = 2;
    pub const OGE: u8 = 3;
    pub const OLT: u8 = 4;
    pub const OLE: u8 = 5;

    #[allow(dead_code)]
    pub const ONE: u8 = 6;
    pub const ORD: u8 = 7;
    pub const UNO: u8 = 8;
    pub const UEQ: u8 = 9;
    pub const UGT: u8 = 10;
    pub const UGE: u8 = 11;
    pub const ULT: u8 = 12;
    pub const ULE: u8 = 13;
    pub const UNE: u8 = 14;
    #[allow(dead_code)]
    pub const TRUE: u8 = 15;
    pub const EQ: u8 = 32;
    pub const NE: u8 = 33;
    pub const IUGT: u8 = 34;
    pub const IUGE: u8 = 35;
    pub const IULT: u8 = 36;
    pub const IULE: u8 = 37;
    pub const SGT: u8 = 38;
    pub const SGE: u8 = 39;
    pub const SLT: u8 = 40;
    pub const SLE: u8 = 41;
}

#[derive(Debug, Clone)]
pub(in crate::ShaderIr::Emit::Bitcode) enum Op {
    Bin(Bin, V, V),
    Cast(Cast, V),
    Cmp(u8, V, V),
    Select(V, V, V),
    Extract(V, u32),
    Call(u32, Vec<V>),

    Phi(Vec<(V, usize)>),

    Gep(Ty, V, Vec<V>),
    Load(V),

    Store(V, V),
    AtomicRmw(Rmw, V, V),

    CmpXchg(V, V, V),
}

#[derive(Debug, Clone)]
pub(in crate::ShaderIr::Emit::Bitcode) struct Inst {
    pub(in crate::ShaderIr::Emit::Bitcode) ty: Ty,
    pub(in crate::ShaderIr::Emit::Bitcode) op: Op,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Term {
    Br(usize),
    CondBr(V, usize, usize),
    Ret,
}

#[derive(Debug, Clone, Default)]
pub(in crate::ShaderIr::Emit::Bitcode) struct Block {
    pub(in crate::ShaderIr::Emit::Bitcode) phis: Vec<u32>,
    pub(in crate::ShaderIr::Emit::Bitcode) body: Vec<u32>,
    pub(in crate::ShaderIr::Emit::Bitcode) term: Option<Term>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Attr {
    ReadNone = 1,
    NoUnwind = 2,
    ReadOnly = 3,

    NoDuplicate = 4,
}

pub(in crate::ShaderIr::Emit::Bitcode) struct Func {
    pub(in crate::ShaderIr::Emit::Bitcode) name: String,
    pub(in crate::ShaderIr::Emit::Bitcode) ty: Ty,
    pub(in crate::ShaderIr::Emit::Bitcode) ptr_ty: Ty,
    pub(in crate::ShaderIr::Emit::Bitcode) attr: Option<Attr>,
    pub(in crate::ShaderIr::Emit::Bitcode) body: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Md(pub(in crate::ShaderIr::Emit::Bitcode) u32);

pub(in crate::ShaderIr::Emit::Bitcode) enum MdDef {
    Str(String),
    Value(Ty, V),
    Node(Vec<Option<Md>>),
}

#[derive(Default)]
pub(crate) struct Module {
    pub(in crate::ShaderIr::Emit::Bitcode) types: Vec<TypeDef>,
    pub(in crate::ShaderIr::Emit::Bitcode) type_ids: FxMap<TypeDef, u32>,
    pub(in crate::ShaderIr::Emit::Bitcode) ty_void: Option<Ty>,
    pub(in crate::ShaderIr::Emit::Bitcode) ty_i1: Option<Ty>,
    pub(in crate::ShaderIr::Emit::Bitcode) ty_i8: Option<Ty>,
    pub(in crate::ShaderIr::Emit::Bitcode) ty_i16: Option<Ty>,
    pub(in crate::ShaderIr::Emit::Bitcode) ty_i32: Option<Ty>,
    pub(in crate::ShaderIr::Emit::Bitcode) ty_i64: Option<Ty>,
    pub(in crate::ShaderIr::Emit::Bitcode) ty_f32: Option<Ty>,
    pub(in crate::ShaderIr::Emit::Bitcode) ty_f64: Option<Ty>,
    pub(in crate::ShaderIr::Emit::Bitcode) consts: Vec<(Ty, Const)>,
    pub(in crate::ShaderIr::Emit::Bitcode) const_ids: FxMap<(Ty, Const), u32>,
    pub(in crate::ShaderIr::Emit::Bitcode) globals: Vec<Global>,
    pub(in crate::ShaderIr::Emit::Bitcode) funcs: Vec<Func>,
    pub(in crate::ShaderIr::Emit::Bitcode) func_ids: FxMap<String, u32>,
    pub(in crate::ShaderIr::Emit::Bitcode) insts: Vec<Inst>,
    pub(in crate::ShaderIr::Emit::Bitcode) blocks: Vec<Block>,
    pub(in crate::ShaderIr::Emit::Bitcode) mds: Vec<MdDef>,
    pub(in crate::ShaderIr::Emit::Bitcode) named: Vec<(String, Vec<Md>)>,
}
