use super::*;

pub const USER_DATA_SPACE: u32 = 0;

pub const SAMPLER_SPACE: u32 = 0;

pub const ROOT_CBV_SPACE: u32 = 1;

pub const SLOT_STRIDES: u8 = 255;

pub const SLOT_STRIDES_COUNT: u32 = 1 << 21;

pub const SLOT_SHIFTS: u8 = 253;

pub const SLOT_TABLES: u8 = 252;

pub const CONSTANTS_IN_HEAP: u32 = 1 << 31;

pub const BYTES_IN_HEAP: u32 = CONSTANTS_IN_HEAP;

pub const CONSTANTS_REACH: u64 = 0x7fff_0000;

pub fn heap_view_slot() -> u32 {
    view_title_limit() + 1
}

pub const LOOP_REPORT_ENTRIES: u32 = 1 << 16;

pub fn loop_report_slot() -> u32 {
    heap_view_slot() + 1
}

pub fn loop_report_entry(hash: u64, offset: u32) -> (u32, [u32; 4]) {
    let (hi, lo) = ((hash >> 32) as u32, hash as u32);
    let entry = (lo ^ offset.wrapping_mul(0x9e37_79b1)) & (LOOP_REPORT_ENTRIES - 1);
    (entry, [hi, lo, offset, hi ^ lo ^ offset ^ LOOP_REPORT_MARK])
}

pub(in crate::ShaderIr::Emit::Shader) const LOOP_REPORT_MARK: u32 = 0x4c4f_4f50;

pub fn loop_report_read(d: [u32; 4]) -> Option<(u64, u32)> {
    (d[3] == d[0] ^ d[1] ^ d[2] ^ LOOP_REPORT_MARK)
        .then(|| (u64::from(d[0]) << 32 | u64::from(d[1]), d[2]))
}

pub const SLOT_MEMORY: u8 = 254;

pub const SLOT_FAULTS: u8 = 253;

pub const MEMORY_PAGES: u32 = 1 << 21;

pub const MEMORY_FAULTS: u32 = 4096;

pub const USER_MEMORY_BASE: u32 = 0x100;

pub const USER_VIEW_ADDRESS: u32 = 0x101;

pub const USER_VIEW_BIAS: u32 = 0x103;

pub const USER_GROUP_BASE: u32 = 0x104;

pub const USER_QUAD_MASK: u32 = 0x109;

pub(crate) mod Flags {
    pub const RAW_BUFFERS: u64 = 1 << 4;
    pub const DOUBLES: u64 = 1 << 2;

    pub const EARLY_DEPTH: u64 = 1 << 3;
    pub const STENCIL_REF: u64 = 1 << 11;
    pub const TYPED_UAV_LOADS: u64 = 1 << 13;
    pub const WAVE_OPS: u64 = 1 << 19;
    pub const BARYCENTRICS: u64 = 1 << 22;
    pub const INT64: u64 = 1 << 20;
    pub const ATOMIC_TYPED64: u64 = 1 << 27;
    pub const ATOMIC_HEAP64: u64 = 1 << 32;

    pub const RAYTRACING_TIER_1_1: u64 = 1 << 25;

    pub const ROVS: u64 = 1 << 18;
    pub const RESOURCE_HEAP: u64 = 1 << 30;
    pub const SAMPLER_HEAP: u64 = 1 << 31;
}

#[allow(dead_code)]
pub(crate) mod RqOp {
    pub const ALLOCATE: u32 = 178;
    pub const TRACE_INLINE: u32 = 179;
    pub const PROCEED: u32 = 180;
    pub const ABORT: u32 = 181;
    pub const COMMIT_NON_OPAQUE_TRIANGLE: u32 = 182;
    pub const COMMITTED_STATUS: u32 = 184;
    pub const CANDIDATE_TYPE: u32 = 185;
    pub const CANDIDATE_OBJ_TO_WORLD_3X4: u32 = 186;
    pub const CANDIDATE_WORLD_TO_OBJ_3X4: u32 = 187;
    pub const COMMITTED_OBJ_TO_WORLD_3X4: u32 = 188;
    pub const COMMITTED_WORLD_TO_OBJ_3X4: u32 = 189;
    pub const CANDIDATE_TRIANGLE_FRONT_FACE: u32 = 191;
    pub const COMMITTED_TRIANGLE_FRONT_FACE: u32 = 192;
    pub const CANDIDATE_TRIANGLE_BARYCENTRICS: u32 = 193;
    pub const COMMITTED_TRIANGLE_BARYCENTRICS: u32 = 194;
    pub const RAY_FLAGS: u32 = 195;
    pub const WORLD_RAY_ORIGIN: u32 = 196;
    pub const WORLD_RAY_DIR: u32 = 197;
    pub const RAY_T_MIN: u32 = 198;
    pub const CANDIDATE_TRIANGLE_RAY_T: u32 = 199;
    pub const COMMITTED_RAY_T: u32 = 200;
    pub const CANDIDATE_INSTANCE_INDEX: u32 = 201;
    pub const CANDIDATE_INSTANCE_ID: u32 = 202;
    pub const CANDIDATE_GEOMETRY_INDEX: u32 = 203;
    pub const CANDIDATE_PRIMITIVE_INDEX: u32 = 204;
    pub const CANDIDATE_OBJECT_RAY_ORIGIN: u32 = 205;
    pub const CANDIDATE_OBJECT_RAY_DIR: u32 = 206;
    pub const COMMITTED_INSTANCE_INDEX: u32 = 207;
    pub const COMMITTED_INSTANCE_ID: u32 = 208;
    pub const COMMITTED_GEOMETRY_INDEX: u32 = 209;
    pub const COMMITTED_PRIMITIVE_INDEX: u32 = 210;
    pub const COMMITTED_OBJECT_RAY_ORIGIN: u32 = 211;
    pub const COMMITTED_OBJECT_RAY_DIR: u32 = 212;
    pub const CANDIDATE_INSTANCE_CONTRIBUTION: u32 = 214;
    pub const COMMITTED_INSTANCE_CONTRIBUTION: u32 = 215;
}

pub(crate) struct Types {
    pub void: Ty,
    pub i1: Ty,
    pub i32: Ty,
    pub f32: Ty,
    pub handle: Ty,
    pub props: Ty,
    pub bind: Ty,
    pub cbuf_ret: Ty,
    pub res_ret: Ty,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Mesh {
    pub max_vertices: u32,
    pub max_primitives: u32,

    pub topology: u8,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Geometry {
    pub max_vertices: u32,
}

pub(in crate::ShaderIr::Emit::Shader) static VIEW_LIMIT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub fn set_view_heap_limit(null_slot: u32) {
    VIEW_LIMIT.store(null_slot, std::sync::atomic::Ordering::Relaxed);
}

pub fn view_heap_limit() -> u32 {
    VIEW_LIMIT.load(std::sync::atomic::Ordering::Relaxed)
}

pub(in crate::ShaderIr::Emit::Shader) static TITLE_LIMIT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub fn set_view_title_limit(null_slot: u32) {
    TITLE_LIMIT.store(null_slot, std::sync::atomic::Ordering::Relaxed);
}

pub fn view_title_limit() -> u32 {
    TITLE_LIMIT.load(std::sync::atomic::Ordering::Relaxed)
}

pub(crate) struct Shader {
    pub m: Module,
    pub t: Types,
    pub pixel: bool,
    pub inputs: Vec<SigElement>,
    pub outputs: Vec<SigElement>,

    pub prims: Vec<SigElement>,

    pub mesh: Option<Mesh>,

    pub geometry: Option<Geometry>,

    pub user_data: u32,

    pub samplers: u32,

    pub cmp_samplers: u64,

    pub root_cbvs: Vec<(u8, V)>,

    pub root_srvs: Vec<(u8, V)>,

    pub root_uavs: Vec<(u8, V)>,
    pub flags: u64,

    pub ordered_views: bool,

    pub threads: Option<[u32; 3]>,

    pub wave_size: Option<u32>,

    pub lds_dwords: u32,
    pub(in crate::ShaderIr::Emit::Shader) lds: Option<V>,
    pub(in crate::ShaderIr::Emit::Shader) main: V,
    pub entry: usize,
}
