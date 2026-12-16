use super::*;

pub const DEFAULT_LOOP_LIMIT: u32 = Lower::LOOP_LIMIT;

#[inline(always)]
pub const fn loop_limit() -> u32
{
    Lower::LOOP_LIMIT
}

#[inline(always)]
pub const fn loop_report() -> bool
{
    false
}

#[inline(always)]
pub const fn shader_opt() -> u32
{
    Bitcode::Opt::ALL
}

#[inline]
pub(crate) fn env_var_os(
    option: Option<crate::System::LaunchOptions::LaunchOption>,
) -> Option<std::ffi::OsString>
{
    option.and_then(crate::System::LaunchOptions::VarOs)
}

pub fn with_hw_rt_lift<R>(on: bool, f: impl FnOnce() -> R) -> R
{
    struct Guard(Option<bool>);
    impl Drop for Guard
    {
        fn drop(&mut self)
        {
            HW_RT_LIFT_OVERRIDE.set(self.0);
        }
    }
    let _guard = Guard(HW_RT_LIFT_OVERRIDE.replace(Some(on)));
    f()
}

#[inline]
pub fn hw_rt() -> bool
{
    #[cfg(test)]
    if let Some(on) = TEST_HW_RT.get()
    {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        env_var_os(Some(
            crate::System::LaunchOptions::LaunchOption::HardwareRayTracing,
        ))
        .is_some_and(|v| v == "1")
    })
}

#[inline]
pub fn hw_rt_lift() -> bool
{
    if let Some(on) = HW_RT_LIFT_OVERRIDE.get()
    {
        return on;
    }
    #[cfg(test)]
    if let Some(on) = TEST_HW_RT_LIFT.get()
    {
        return on;
    }
    true
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn hwrt_min_t_for(
    primary: Option<&std::ffi::OsStr>,
    fallback: Option<&std::ffi::OsStr>,
) -> bool
{
    !primary
        .or(fallback)
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.trim() == "0")
}

#[inline(always)]
pub const fn hwrt_min_t() -> bool
{
    true
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn nan_scrub_for(
    primary: Option<&std::ffi::OsStr>,
    fallback: Option<&std::ffi::OsStr>,
) -> bool
{
    !primary
        .or(fallback)
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.trim() == "0")
}

#[inline(always)]
pub fn nan_scrub() -> bool
{
    #[cfg(test)]
    if let Some(on) = TEST_NAN_SCRUB.get()
    {
        return on;
    }
    true
}

#[inline(always)]
pub fn bvh_miss() -> bool
{
    Lower::Intersect::bvh_miss()
}

#[inline(always)]
pub fn bvh_miss_shade() -> bool
{
    Lower::Intersect::bvh_miss_shade()
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RayQueries
{
    pub tlas_srvs: Vec<(u8, u8, u32)>,
    pub found: [u16; 2],
    pub lifted: [u16; 2],
    pub why: Option<String>,
}

impl RayQueries
{
    #[inline(always)]
    pub fn found(&self) -> u32
    {
        u32::from(self.found[0]) + u32::from(self.found[1])
    }

    #[inline(always)]
    pub fn lifted(&self) -> u32
    {
        u32::from(self.lifted[0]) + u32::from(self.lifted[1])
    }
}

#[inline]
pub fn container_digest(container: &[u8]) -> [u8; 16]
{
    ContainerFormat::hash(container.get(20..).unwrap_or_default())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostShader
{
    pub stage: HwStage,
    pub dxil: Vec<u8>,
    pub user_data: Vec<UserData>,
    pub samplers: Vec<[u32; 4]>,
    pub static_samplers: Vec<StaticSampler>,
    pub root_cbvs: Vec<u8>,
    pub root_srvs: Vec<u8>,
    pub root_uavs: Vec<u8>,
    pub root_indexed_views: Vec<crate::ShaderIr::Resource::RootIndexedView>,
    pub half_views: Vec<(u8, u32)>,
    pub half_accesses: u32,
    pub lds_meetings: [u32; 2],
    pub constant_reads: Vec<(u8, u32, u32, u32)>,
    pub slot_views: Vec<(u8, u32)>,
}

pub const EVERY_ENTRY: u32 = u32::MAX;

impl HostShader
{
    #[inline]
    pub fn user_data_dwords(&self) -> u32
    {
        let n = self
            .user_data
            .iter()
            .map(|u| u.index + 1)
            .max()
            .unwrap_or(0);
        n.next_multiple_of(4)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UserData
{
    pub index: u32,
    pub slot: u8,
    pub root: RootType,
    pub dword: u32,
}

pub fn translate(container: &[u8]) -> Result<HostShader, ShaderError>
{
    let _zone = crate::Profiling::zone!("shader: translate");
    let c = Container::parse(container)?;
    let native = translated_program(&c)?;
    let p = crate::ShaderIr::Spill::build(&native)?;

    if let Some(q) = Sites::substituted(&c, &native, &p)
    {
        match translate_built(&c, &native, &q)
        {
            Ok(shader) => return Ok(shader),
            Err(e) => Sites::note(ByHash::hash(&c), &format!("translated with its walks: {e}")),
        }
    }
    translate_built(&c, &native, &p)
}

pub fn translate_quad_masked(container: &[u8]) -> Result<HostShader, ShaderError>
{
    Lower::with_quad_mask(|| translate(container))
}

pub fn quad_mask_ps(first: &[u8]) -> Result<HostShader, ShaderError>
{
    let c = Container::parse(first)?;
    let outputs = match c.part(FourCC::OSG1)
    {
        Some(part) => signature(part.data)?,
        None => Vec::new(),
    };
    let mut position = outputs
        .into_iter()
        .find(|e| e.kind == 3)
        .ok_or(ShaderError::Malformed(
            "a first stage that writes no position",
        ))?;
    position.interp = 4;
    position.usage = 0;

    let mut s = Shader::Shader::new(true);
    s.inputs = vec![position];
    let b = s.entry;
    let h = s.user_data_handle();
    s.user_data = 1;
    let row = s.m.i32(0);
    let r = s.op(
        b,
        "cbufferLoadLegacy.i32",
        Bitcode::Attr::ReadOnly,
        s.t.cbuf_ret,
        59,
        &[h, row],
    );
    let mask = s.m.extract(b, r, 0);
    s.kill_by_quad_mask(b, 0, mask);
    s.m.terminate(b, Bitcode::Term::Ret);

    Ok(HostShader {
        stage: HwStage::Ps,
        dxil: s.finish(),
        user_data: vec![UserData {
            index: 0,
            slot: 0,
            root: RootType::Other(USER_QUAD_MASK),
            dword: 0,
        }],
        samplers: Vec::new(),
        static_samplers: Vec::new(),
        root_cbvs: Vec::new(),
        root_srvs: Vec::new(),
        root_uavs: Vec::new(),
        root_indexed_views: Vec::new(),
        half_views: Vec::new(),
        half_accesses: 0,
        constant_reads: Vec::new(),
        slot_views: Vec::new(),
        lds_meetings: [0; 2],
    })
}

pub(in crate::ShaderIr::Emit) fn translated_program(
    c: &Container,
) -> Result<NativeProgram, ShaderError>
{
    let dxil = c
        .part(FourCC::DXIL)
        .ok_or(ShaderError::Malformed("no DXIL part"))?;
    crate::ShaderIr::native_programs(dxil.data)?
        .into_iter()
        .find(|p| {
            matches!(
                p.stage,
                HwStage::Vs | HwStage::Ps | HwStage::Cs | HwStage::Ms
            )
        })
        .ok_or(ShaderError::Unsupported {
            offset: 0,
            what: "a container without a vertex, pixel, compute or mesh program",
        })
}

pub fn differs_by_diagnostics(container: &[u8]) -> bool
{
    Sites::counted()
        && Container::parse(container).is_ok_and(|c| Sites::has_bodies(ByHash::hash(&c)))
}

pub(in crate::ShaderIr::Emit) fn translate_built(
    c: &Container,
    native: &NativeProgram,
    p: &IrCore::Program,
) -> Result<HostShader, ShaderError>
{
    FELL_BACK.with(|f| f.set(None));
    let program = ByHash::hash(c);
    let _ownViews = AmdOwnViews::enter(program);
    if native.stage != HwStage::Ps
    {
        return Structure::without_live_quads(|| translate_structured(c, native, p));
    }
    if amd_kill_alone(program) && !Structure::live_quad_sources(p).is_empty()
    {
        return Structure::without_live_quads(|| translate_structured(c, native, p));
    }
    match translate_structured(c, native, p)
    {
        Err(e) if !Structure::live_quad_sources(p).is_empty() =>
        {
            FELL_BACK.with(|f| f.set(Some(e)));
            Structure::without_live_quads(|| translate_structured(c, native, p))
        }
        r => r,
    }
}

/*Sorted pixel hashes where AMD's driver TDRs if killed lanes stay with their quad*/
const AMD_KILL_ALONE: [u64; 5] = [
    0x35df_f737_5942_8365,
    0x43fc_2af1_f709_20f1,
    0x59b1_ba49_4f18_c894,
    0xb375_6505_5f2f_7d3b,
    0xc10e_7d95_d826_6d2a,
];

#[inline]
fn amd_kill_alone(program: u64) -> bool
{
    host_is_amd() && AMD_KILL_ALONE.binary_search(&program).is_ok()
}

/*Compute hashes whose lanes hold distinct heap indices without marking them per-lane on RDNA2*/
const RDNA2_OWN_VIEWS: [u64; 1] = [0x3e28_ebd6_128b_d351];

thread_local! {
    static OWN_VIEWS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[inline(always)]
pub(in crate::ShaderIr::Emit) fn amd_all_lanes_own_views() -> bool
{
    OWN_VIEWS.get()
}

struct AmdOwnViews(bool);

impl AmdOwnViews
{
    #[inline]
    fn enter(program: u64) -> Self
    {
        let active = host_is_amd()
            && (0x73A0..=0x743F).contains(&crate::Graphics::Device::adapter_device_id())
            && RDNA2_OWN_VIEWS.contains(&program);
        Self(OWN_VIEWS.replace(active))
    }
}

impl Drop for AmdOwnViews
{
    #[inline]
    fn drop(&mut self)
    {
        OWN_VIEWS.set(self.0);
    }
}

pub fn live_quads_fell_back() -> Option<ShaderError>
{
    FELL_BACK.take()
}

pub fn live_quads_lowered() -> [u32; 2]
{
    Lower::take_live_quads()
}

pub fn live_quad_kills(container: &[u8]) -> usize
{
    let Ok(c) = Container::parse(container) else
    {
        return 0;
    };
    let Ok(native) = translated_program(&c) else
    {
        return 0;
    };
    if native.stage != HwStage::Ps
    {
        return 0;
    }
    let Ok(p) = crate::ShaderIr::Spill::build(&native) else
    {
        return 0;
    };
    let sources = Structure::live_quad_sources(&p);
    let read: std::collections::HashSet<_> = p
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter(|i| i.name().starts_with("s_cbranch_scc"))
        .filter_map(|i| i.read(IrCore::Reg::Scc))
        .collect();
    p.blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter(|i| i.write(IrCore::Reg::Scc).is_some_and(|s| read.contains(&s)))
        .filter(|i| {
            i.writes
                .iter()
                .any(|&(r, v)| matches!(r, IrCore::Reg::S(_)) && sources.contains(&v))
        })
        .count()
}

pub fn lane_reads(container: &[u8]) -> [usize; 3]
{
    let Ok(c) = Container::parse(container) else
    {
        return [0; 3];
    };
    let Ok(native) = translated_program(&c) else
    {
        return [0; 3];
    };
    let Ok(p) = crate::ShaderIr::Spill::build(&native) else
    {
        return [0; 3];
    };
    Lower::lane_reads(&p, native.stage, native.wave64)
}

pub(in crate::ShaderIr::Emit) fn translate_structured(
    c: &Container,
    native: &NativeProgram,
    p: &IrCore::Program,
) -> Result<HostShader, ShaderError>
{
    let st = Structure::structure(p);
    let res = Resource::track(p, &native.layout, native.stage, st.as_ref().ok())?;
    let io = Io::raise(p, native)?;
    let st = st?;
    emit(c, native, p, &st, &io, &res)
}

pub fn emit(
    c: &Container,
    native: &NativeProgram,
    p: &IrCore::Program,
    st: &Structure::Structured,
    io: &Io::Io,
    res: &Resource::Resources,
) -> Result<HostShader, ShaderError>
{
    let _zone = crate::Profiling::zone!("shader: emit");
    let _occlusion = Lower::Intersect::with_program(c.raw);
    let run = || match emit_forms(c, native, p, st, io, res)
    {
        Err(ShaderError::Unsupported { what, .. }) if what == Lower::ONLY_DATA =>
        {
            Lower::with_measured_descriptors(|| emit_forms(c, native, p, st, io, res))
        }
        Err(ShaderError::Unsupported { what, .. }) if what == Lower::MASK_ELSEWHERE =>
        {
            Lower::with_mask_ops_on_numbers(|| emit_forms(c, native, p, st, io, res))
        }
        r => r,
    };

    let initialGone = ByHash::stripped_gone(c);
    let initialOpen = ByHash::loops_open(c);
    let runAll = || {
        let runOnce = || {
            if initialOpen
            {
                IrCore::with_stall_guard_off(run)
            }
            else
            {
                run()
            }
        };
        match IrCore::with_gone(initialGone, runOnce)
        {
            Ok(res) => Ok(res),
            Err(_) if !initialGone => IrCore::with_gone(true, runOnce),
            Err(e) => Err(e),
        }
    };
    let first = runAll();

    let stillWave64 = match &first
    {
        Ok((_, Some(64))) => true,
        Err(ShaderError::Unsupported { what, .. }) => Lower::needs_every_lane(what),
        _ => false,
    };
    if !initialOpen
        && stillWave64
        && native.stage == HwStage::Cs
        && native.wave64
        && host_uses_wave32()
        && let Ok((shader, wave)) = IrCore::with_stall_guard_off(runAll)
        && wave != Some(64)
    {
        return Ok(shader);
    }
    first.map(|(shader, _)| shader)
}

