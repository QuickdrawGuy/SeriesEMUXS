use super::*;

pub(in crate::Graphics::Pipelines::Pipeline) const PIPELINE_IIDS: [Iid; 4] = [
    guid(
        0x765a30f3,
        0xf624,
        0x4c6f,
        [0xa8, 0x28, 0xac, 0xe9, 0x48, 0x62, 0x24, 0x45],
    ),
    PAGEABLE_IIDS[0],
    PAGEABLE_IIDS[1],
    PAGEABLE_IIDS[2],
];

#[repr(C)]
pub(crate) struct Bytecode {
    pub(in crate::Graphics::Pipelines::Pipeline) code: *const u8,
    pub(in crate::Graphics::Pipelines::Pipeline) size: usize,
}

#[repr(C)]
pub(crate) struct GraphicsHead {
    pub(in crate::Graphics::Pipelines::Pipeline) root: This,
    pub(in crate::Graphics::Pipelines::Pipeline) stages: [Bytecode; 5],
}

#[repr(C)]
pub(crate) struct ComputeHead {
    pub(in crate::Graphics::Pipelines::Pipeline) root: This,
    pub(in crate::Graphics::Pipelines::Pipeline) stage: Bytecode,
}

pub(crate) struct Shader {
    pub(crate) stage: &'static str,
    pub(crate) hash: String,
    pub(in crate::Graphics::Pipelines::Pipeline) container: Vec<u8>,
    pub(in crate::Graphics::Pipelines::Pipeline) translated: OnceLock<Option<Translated>>,
    pub(in crate::Graphics::Pipelines::Pipeline) quad: OnceLock<Option<Translated>>,
    pub(in crate::Graphics::Pipelines::Pipeline) native_meta: OnceLock<NativeMeta>,
    pub(in crate::Graphics::Pipelines::Pipeline) quad_mask_ps: OnceLock<Option<Arc<Shader>>>,
}

impl std::fmt::Debug for Shader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.stage, self.hash)
    }
}

/// Every shader container seen, keyed by its full BLAKE3 hash.
pub(in crate::Graphics::Pipelines::Pipeline) static SHADERS: std::sync::RwLock<
    Option<HashMap<[u8; 32], Arc<Shader>>>,
> = std::sync::RwLock::new(None);

pub(in crate::Graphics::Pipelines::Pipeline) static KEPT: [std::sync::atomic::AtomicU64; 4] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 4];

#[allow(dead_code)]
pub(crate) fn kept() -> [u64; 4] {
    use std::sync::atomic::Ordering::Relaxed;
    [
        KEPT[0].load(Relaxed),
        KEPT[1].load(Relaxed),
        KEPT[2].load(Relaxed),
        KEPT[3].load(Relaxed),
    ]
}

#[inline]
pub(in crate::Graphics::Pipelines::Pipeline) fn shader(
    stage: &'static str,
    bytes: &[u8],
) -> Arc<Shader> {
    shader_hashed(stage, bytes, blake3::hash(bytes))
}

#[inline]
pub(in crate::Graphics::Pipelines::Pipeline) fn find_shader(
    full: blake3::Hash,
) -> Option<Arc<Shader>> {
    let shaders = SHADERS.read().unwrap_or_else(|e| e.into_inner());
    shaders.as_ref()?.get(full.as_bytes()).cloned()
}

pub(in crate::Graphics::Pipelines::Pipeline) fn shader_hashed(
    stage: &'static str,
    bytes: &[u8],
    full: blake3::Hash,
) -> Arc<Shader> {
    if let Some(known) = find_shader(full) {
        return known;
    }
    let mut shaders = SHADERS.write().unwrap_or_else(|e| e.into_inner());
    shaders
        .get_or_insert_with(HashMap::new)
        .entry(*full.as_bytes())
        .or_insert_with(|| {
            KEPT[0].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            KEPT[1].fetch_add(bytes.len() as u64, std::sync::atomic::Ordering::Relaxed);
            Arc::new(Shader {
                stage,
                hash: full.to_hex()[..16].to_owned(),
                container: bytes.to_vec(),
                translated: OnceLock::new(),
                quad: OnceLock::new(),
                native_meta: OnceLock::new(),
                quad_mask_ps: OnceLock::new(),
            })
        })
        .clone()
}

pub(crate) struct NativeMeta {
    pub(crate) used: Vec<crate::ShaderIr::UsedResource>,
    pub(crate) stores: bool,
    pub(crate) stores_by_address: bool,
    pub(crate) stores_images: bool,
    pub(crate) threads: Option<[u32; 3]>,
}

pub(crate) struct Translated {
    pub(crate) host: crate::ShaderIr::Emit::HostShader,
    pub(crate) replaced: bool,
    pub(in crate::Graphics::Pipelines::Pipeline) plan: OnceLock<Arc<Host::Plan>>,
}

impl Translated {
    #[inline]
    pub(crate) fn plan(&self, shader: &Shader) -> Arc<Host::Plan> {
        self.plan
            .get_or_init(|| Arc::new(Host::Plan::of(self, shader.native_meta())))
            .clone()
    }
}

#[inline(always)]
pub(in crate::Graphics::Pipelines::Pipeline) fn shader_save_dir() -> Option<&'static std::path::Path>
{
    static DIR: OnceLock<Option<std::path::PathBuf>> = OnceLock::new();
    DIR.get_or_init(|| None::<std::ffi::OsString>.map(std::path::PathBuf::from))
        .as_deref()
}

impl Shader {
    #[inline(always)]
    pub(crate) fn container_len(&self) -> usize {
        self.container.len()
    }

    #[inline]
    pub(crate) fn native_meta(&self) -> &NativeMeta {
        self.native_meta
            .get_or_init(|| native_meta_of(&self.container))
    }

    #[inline]
    pub(crate) fn translated(&self) -> Option<&Translated> {
        timed(&self.translated, || {
            let zone = crate::Profiling::zone!("shader translation", "{} {}", self.stage, self.hash);
            let unlifted =
                crate::Graphics::ShaderReplace::has_active_replacement(&self.hash, self.stage);
            let mut done = if unlifted {
                crate::ShaderIr::Emit::with_hw_rt_lift(false, || translate(&self.container, false))
            } else {
                translate(&self.container, false)
            };
            drop(zone);

            let mut without = false;
            if let Err(e) = &done
                && let Some(t) = untranslated(&self.container, &self.hash, self.stage)
            {
                tracing::debug!(
                    stage = self.stage,
                    hash = %self.hash,
                    error = %e,
                    "shader: does not translate, its replacement is used without a translation"
                );
                done = Ok(t);
                without = true;
            }

            if let Some(dir) = shader_save_dir() {
                let _ = std::fs::create_dir_all(dir);
                let stem = format!("{}.{}", self.hash, self.stage);
                let _ = std::fs::write(dir.join(format!("{stem}.cdxil")), &self.container);
                if let Ok(t) = &done {
                    let _ = std::fs::write(dir.join(format!("{stem}.dxil")), &t.host.dxil);
                }
            }

            match &mut done {
                Ok(t) => {
                    let applied =
                        crate::Graphics::ShaderReplace::apply(&self.hash, self.stage, &mut t.host);
                    t.replaced = applied.is_some();
                    if without && applied.is_none() {
                        done = Err(
                            "it does not translate, and its replacement was refused".to_owned(),
                        );
                    }
                }
                Err(_) => crate::Graphics::ShaderReplace::untranslated(&self.hash, self.stage),
            }
            if let Ok(t) = &done {
                crate::Graphics::Halves::translated(&self.hash, self.stage, &t.host);
                KEPT[2].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                KEPT[3].fetch_add(
                    t.host.dxil.len() as u64,
                    std::sync::atomic::Ordering::Relaxed,
                );
            }
            match &done {
                Ok(t) => tracing::trace!(
                    stage = self.stage,
                    hash = %self.hash,
                    user_data = t.host.user_data.len(),
                    samplers = t.host.samplers.len(),
                    "shader: translated"
                ),
                Err(e) => {
                    tracing::warn!(
                        stage = self.stage,
                        hash = %self.hash,
                        error = %e,
                        "shader: does not translate, its pipelines' draws are dropped"
                    );
                    if crate::System::DebugMode::is_enabled() {
                        crate::System::DebugMode::log_shader_failure(
                            self.stage,
                            &self.hash,
                            &e.to_string(),
                        );
                    }
                }
            }
            if let Some(e) = crate::ShaderIr::Emit::live_quads_fell_back() {
                tracing::debug!(
                    hash = %self.hash,
                    error = %e,
                    "killed lanes: leave at the kill in this program, which does not translate with them going on \
                     with their quad"
                );
            }
            done.ok()
        })
    }

    #[inline]
    pub(crate) fn quad_translated(&self) -> Option<&Translated> {
        timed(&self.quad, || {
            if self.stage != "pixel" || self.translated()?.replaced {
                if self.stage == "pixel" {
                    tracing::warn!(
                        hash = %self.hash,
                        "quad mask variant: none for a replaced pixel program, its draws with a quad sample \
                         mask are drawn whole"
                    );
                }
                return None;
            }
            let zone =
                crate::Profiling::zone!("shader translation (quad mask variant)", "{}", self.hash);
            let done = translate(&self.container, true);
            drop(zone);
            match done {
                Ok(t) => {
                    if tracing::enabled!(tracing::Level::TRACE) {
                        let first = depth_first(&self.container);
                        let meta = self.native_meta();
                        let stores = meta.stores || meta.stores_images;
                        tracing::trace!(
                            hash = %self.hash,
                            depth_tested_first_on_the_console = first,
                            stores,
                            "quad mask variant: translated"
                        );
                    }
                    Some(t)
                }
                Err(e) => {
                    tracing::warn!(
                        hash = %self.hash,
                        error = %e,
                        "quad mask variant: does not translate, draws with a quad sample mask are drawn whole"
                    );
                    None
                }
            }
        })
    }
}

pub(crate) static TRANSLATION_NS: [std::sync::atomic::AtomicU64; 2] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 2];

#[cold]
#[inline(never)]
fn timed_init(
    cell: &OnceLock<Option<Translated>>,
    init: impl FnOnce() -> Option<Translated>,
) -> Option<&Translated> {
    let began = std::time::Instant::now();
    let mut made_here = false;
    let t = cell.get_or_init(|| {
        made_here = true;
        init()
    });
    let ns = u64::try_from(began.elapsed().as_nanos()).unwrap_or(u64::MAX);
    TRANSLATION_NS[usize::from(!made_here)].fetch_add(ns, std::sync::atomic::Ordering::Relaxed);
    t.as_ref()
}

#[inline(always)]
pub(in crate::Graphics::Pipelines::Pipeline) fn timed(
    cell: &OnceLock<Option<Translated>>,
    init: impl FnOnce() -> Option<Translated>,
) -> Option<&Translated> {
    if let Some(t) = cell.get() {
        return t.as_ref();
    }
    timed_init(cell, init)
}

pub(in crate::Graphics::Pipelines::Pipeline) fn depth_first(container: &[u8]) -> bool {
    use crate::ShaderIr::{Container, FourCC, HwStage, Native::StageIo};
    let Some(programs) = Container::parse(container)
        .ok()
        .and_then(|c| crate::ShaderIr::native_programs(c.part(FourCC::DXIL)?.data).ok())
    else {
        return false;
    };
    programs.iter().any(|p| {
        matches!((p.stage, &p.io), (HwStage::Ps, StageIo::Ps { db_shader_control, .. })
            if (db_shader_control & (1 << 12)) != 0 && (db_shader_control & (0b111 | (1 << 8))) == 0)
    })
}

pub(crate) fn quad_mask_stage(first: &Shader) -> Option<Arc<Shader>> {
    first
        .quad_mask_ps
        .get_or_init(|| {
            let host = match crate::ShaderIr::Emit::quad_mask_ps(&first.translated()?.host.dxil) {
                Ok(host) => host,
                Err(e) => {
                    tracing::warn!(first = %first.hash, error = %e, "quad mask variant: no pixel stage made");
                    return None;
                }
            };
            let translated = OnceLock::new();
            let _ = translated.set(Some(Translated {
                host,
                replaced: false,
                plan: OnceLock::new(),
            }));
            let native_meta = OnceLock::new();
            let _ = native_meta.set(NativeMeta {
                used: Vec::new(),
                stores: false,
                stores_by_address: false,
                stores_images: false,
                threads: None,
            });
            Some(Arc::new(Shader {
                stage: "pixel",
                hash: format!("{}-quad-mask", first.hash),
                container: Vec::new(),
                translated,
                quad: OnceLock::new(),
                native_meta,
                quad_mask_ps: OnceLock::new(),
            }))
        })
        .clone()
}

pub(in crate::Graphics::Pipelines::Pipeline) fn untranslated(
    container: &[u8],
    hash: &str,
    stage: &str,
) -> Option<Translated> {
    use crate::ShaderIr::{Container, FourCC, HwStage};
    let c = Container::parse(container).ok()?;
    let programs = crate::ShaderIr::native_programs(c.part(FourCC::DXIL)?.data).ok()?;
    let native = programs.iter().find(|p| {
        matches!(
            p.stage,
            HwStage::Vs | HwStage::Ps | HwStage::Ms | HwStage::Cs
        )
    })?;
    let host = crate::Graphics::ShaderReplace::without_translation(hash, stage, native)?;
    Some(Translated {
        host,
        replaced: false,
        plan: OnceLock::new(),
    })
}

pub(in crate::Graphics::Pipelines::Pipeline) fn translate(
    container: &[u8],
    quad_masked: bool,
) -> Result<Translated, String> {
    crate::Graphics::Descriptor::Host::probe_view_limit();
    let host = if quad_masked {
        crate::Graphics::ShaderCache::host_shader_quad_masked(container)?
    } else {
        crate::Graphics::ShaderCache::host_shader(container)?
    };
    Ok(Translated {
        host,
        replaced: false,
        plan: OnceLock::new(),
    })
}

pub(in crate::Graphics::Pipelines::Pipeline) fn native_meta_of(container: &[u8]) -> NativeMeta {
    use crate::ShaderIr::{Container, FourCC, HwStage};
    let programs = Container::parse(container)
        .ok()
        .and_then(|c| match c.part(FourCC::DXIL) {
            Some(part) => crate::ShaderIr::native_programs(part.data).ok(),
            None => Some(Vec::new()),
        })
        .unwrap_or_default();
    if programs.is_empty() {
        return NativeMeta {
            used: Vec::new(),
            stores: true,
            stores_by_address: true,
            stores_images: true,
            threads: None,
        };
    }
    let mut stores = false;
    let mut stores_by_address = false;
    let mut stores_images = false;
    for p in &programs {
        let (s, sba, si) = analyze_stores(p);
        stores |= s;
        stores_by_address |= sba;
        stores_images |= si;
        if stores && stores_by_address && stores_images {
            break;
        }
    }
    let threads = programs.iter().find_map(|p| match p.io {
        crate::ShaderIr::Native::StageIo::Cs(cs) => Some(cs.threads),
        _ => None,
    });
    let used = programs
        .into_iter()
        .find(|p| {
            matches!(
                p.stage,
                HwStage::Vs | HwStage::Ps | HwStage::Ms | HwStage::Cs
            )
        })
        .map(|p| p.used)
        .unwrap_or_default();
    NativeMeta {
        used,
        stores,
        stores_by_address,
        stores_images,
        threads,
    }
}

pub(in crate::Graphics::Pipelines::Pipeline) fn of_builder(shaders: &[Arc<Shader>]) -> bool {
    use crate::ShaderIr::{Container, FourCC};
    let [shader] = shaders else { return false };
    if shader.stage != "compute" {
        return false;
    }
    let Ok(c) = Container::parse(&shader.container) else {
        return false;
    };
    c.part(FourCC::DXIL)
        .and_then(|part| crate::ShaderIr::native_programs(part.data).ok())
        .is_some_and(|programs| programs.iter().any(crate::ShaderIr::Spill::is_spilled))
}

#[inline(always)]
pub(crate) fn is_builder(this: This) -> bool {
    !this.is_null() && pipeline(this).builder
}

pub(in crate::Graphics::Pipelines::Pipeline) fn analyze_stores(
    program: &crate::ShaderIr::NativeProgram,
) -> (bool, bool, bool) {
    use crate::ShaderIr::Gfx10::{Encoding, decode};
    let Ok(code) = decode(&program.code) else {
        return (true, true, true);
    };
    let mut stores = false;
    let mut stores_by_address = false;
    let mut stores_images = false;
    for i in &code {
        match i.encoding {
            Encoding::Mubuf | Encoding::Mtbuf => {
                if !stores
                    && i.name().is_none_or(|n| {
                        (n.contains("store") || n.contains("atomic")) && !n.contains("scratch")
                    })
                {
                    stores = true;
                }
            }
            Encoding::Smem | Encoding::Flat | Encoding::Global => {
                if (!stores || !stores_by_address)
                    && i.name().is_none_or(|n| {
                        (n.contains("store") || n.contains("atomic")) && !n.contains("scratch")
                    })
                {
                    stores = true;
                    stores_by_address = true;
                }
            }
            Encoding::Sop1 => {
                if (!stores || !stores_by_address)
                    && i.name()
                        .is_none_or(|n| matches!(n, "s_setpc_b64" | "s_swappc_b64"))
                {
                    stores = true;
                    stores_by_address = true;
                }
            }
            Encoding::Mimg => {
                if !stores_images
                    && i.name()
                        .is_none_or(|n| n.contains("store") || n.contains("atomic"))
                {
                    stores_images = true;
                }
            }
            _ => {}
        }
        if stores && stores_by_address && stores_images {
            break;
        }
    }
    (stores, stores_by_address, stores_images)
}

#[repr(C)]
pub(in crate::Graphics::Pipelines::Pipeline) struct Pipeline {
    pub(in crate::Graphics::Pipelines::Pipeline) object: Object,
    pub(in crate::Graphics::Pipelines::Pipeline) packet: [u32; 8],
    pub(in crate::Graphics::Pipelines::Pipeline) shaders: Vec<Arc<Shader>>,
    pub(in crate::Graphics::Pipelines::Pipeline) bound: std::sync::atomic::AtomicBool,
    pub(in crate::Graphics::Pipelines::Pipeline) host: Arc<Make::Pending>,
    pub(in crate::Graphics::Pipelines::Pipeline) quad: OnceLock<Arc<Make::Pending>>,
    pub(in crate::Graphics::Pipelines::Pipeline) builder: bool,
}

const _: () = assert!(offset_of!(Pipeline, packet) == 0x10);

pub(in crate::Graphics::Pipelines::Pipeline) const GRAPHICS_STAGES: [&str; 5] =
    ["vertex", "pixel", "domain", "hull", "geometry"];

#[inline(always)]
pub(in crate::Graphics::Pipelines::Pipeline) fn pipeline<'a>(this: This) -> &'a Pipeline {
    // SAFETY: title passes one of our pipeline COM objects.
    unsafe { &*this.cast::<Pipeline>() }
}

#[cold]
#[inline(never)]
fn trace_first_bind(this: This, p: &Pipeline) {
    if !tracing::enabled!(tracing::Level::TRACE) {
        return;
    }
    let frame = crate::Graphics::Frame::current();
    for shader in &p.shaders {
        tracing::trace!(
            pipeline = ?this,
            frame,
            stage = shader.stage,
            size = shader.container.len(),
            hash = %shader.hash,
            "pipeline: first bind"
        );
    }
}

#[inline]
pub(crate) fn bound(this: This) {
    if this.is_null() {
        return;
    }
    let p = pipeline(this);
    if p.bound.load(std::sync::atomic::Ordering::Relaxed)
        || p.bound.swap(true, std::sync::atomic::Ordering::Relaxed)
    {
        return;
    }
    trace_first_bind(this, p);
}
