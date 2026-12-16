use super::*;

pub(in crate::Graphics::Pipelines::ShaderReplace) const STAGES: [(&str, ShaderKind); 4] = [
    ("vertex", ShaderKind::Vertex),
    ("pixel", ShaderKind::Pixel),
    ("compute", ShaderKind::Compute),
    ("mesh", ShaderKind::Mesh),
];

pub fn stage_name(stage: HwStage) -> Option<&'static str> {
    match stage {
        HwStage::Vs => Some("vertex"),
        HwStage::Ps => Some("pixel"),
        HwStage::Cs => Some("compute"),
        HwStage::Ms => Some("mesh"),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy)]
pub(in crate::Graphics::Pipelines::ShaderReplace) struct Binding {
    pub(in crate::Graphics::Pipelines::ShaderReplace) kind: u32,
    pub(in crate::Graphics::Pipelines::ShaderReplace) space: u32,
    pub(in crate::Graphics::Pipelines::ShaderReplace) lower: u32,
    pub(in crate::Graphics::Pipelines::ShaderReplace) upper: u32,

    pub(in crate::Graphics::Pipelines::ShaderReplace) structure: bool,
}

pub(in crate::Graphics::Pipelines::ShaderReplace) const KIND_STRUCTURE: u32 = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::Graphics::Pipelines::ShaderReplace) struct View {
    pub(in crate::Graphics::Pipelines::ShaderReplace) k: u8,
    pub(in crate::Graphics::Pipelines::ShaderReplace) slot: u8,
    pub(in crate::Graphics::Pipelines::ShaderReplace) dword: u32,
    pub(in crate::Graphics::Pipelines::ShaderReplace) positions: bool,
}

impl std::fmt::Display for Binding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (class, what) = match self.kind {
            4 if self.structure => ('t', "ray-tracing structure"),
            1 => ('s', "sampler"),
            2 => ('b', "constant buffer"),
            3 => ('t', "typed SRV"),
            4 => ('t', "raw SRV"),
            5 => ('t', "structured SRV"),
            6 => ('u', "typed UAV"),
            7 => ('u', "raw UAV"),
            8 => ('u', "structured UAV"),
            9 => ('u', "structured UAV with a counter"),
            _ => ('?', "resource of unknown type"),
        };
        write!(f, "{what} {class}{}", self.lower)?;
        if self.upper != self.lower {
            write!(f, "..{}", self.upper)?;
        }
        write!(f, " space{}", self.space)
    }
}

pub(in crate::Graphics::Pipelines::ShaderReplace) struct File {
    pub(in crate::Graphics::Pipelines::ShaderReplace) path: PathBuf,

    pub(in crate::Graphics::Pipelines::ShaderReplace) bytes: Vec<u8>,

    pub(in crate::Graphics::Pipelines::ShaderReplace) digest_set: bool,
    pub(in crate::Graphics::Pipelines::ShaderReplace) bindings: Vec<Binding>,

    pub(in crate::Graphics::Pipelines::ShaderReplace) views: Vec<View>,

    pub(in crate::Graphics::Pipelines::ShaderReplace) heap: bool,

    pub(in crate::Graphics::Pipelines::ShaderReplace) interface: Option<Interface>,

    /// The reduced-size `-O3` build from `nvidia-small/`, used instead of the
    /// translation where the driver's compiler cannot hold the full one.
    pub(in crate::Graphics::Pipelines::ShaderReplace) small: Option<Vec<u8>>,
}

impl File {
    pub(in crate::Graphics::Pipelines::ShaderReplace) fn is_rt(&self) -> bool {
        !self.views.is_empty() || self.heap || self.bindings.iter().any(|b| b.structure)
    }
}

pub(in crate::Graphics::Pipelines::ShaderReplace) static FOLDER: OnceLock<Result<HashMap<(String, &'static str), File>, String>> = OnceLock::new();

pub(in crate::Graphics::Pipelines::ShaderReplace) static EMPTY: OnceLock<HashMap<(String, &'static str), File>> = OnceLock::new();

pub(in crate::Graphics::Pipelines::ShaderReplace) static REPLACED: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Pipelines::ShaderReplace) static REFUSED: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Pipelines::ShaderReplace) static UNTRANSLATED: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Pipelines::ShaderReplace) static WITHOUT: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Pipelines::ShaderReplace) static HEAP: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

pub(in crate::Graphics::Pipelines::ShaderReplace) static HAS_HEAP: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Default)]
pub(in crate::Graphics::Pipelines::ShaderReplace) struct Interface {
    pub(in crate::Graphics::Pipelines::ShaderReplace) group_base: Option<u32>,
    pub(in crate::Graphics::Pipelines::ShaderReplace) strides: bool,
    pub(in crate::Graphics::Pipelines::ShaderReplace) samplers: Vec<([u32; 4], bool)>,
}

/*Retired graphics-stage shader replacements lacking USER_ZERO support.*/
const RETIRED_REPLACEMENTS: &[(&str, &str)] = &[
    ("7c649c422f6208e4", "pixel"),
    ("c3f65a5eb6b8cbb3", "pixel"),
];

pub(in crate::Graphics::Pipelines::ShaderReplace) fn file(hash: &str, stage: &str) -> Option<&'static File> {
    if RETIRED_REPLACEMENTS.contains(&(hash, stage)) {
        return None;
    }
    let stage = STAGES.iter().find(|s| s.0 == stage)?.0;
    files().get(&(hash.to_owned(), stage))
}

pub(in crate::Graphics::Pipelines::ShaderReplace) const NVIDIA_VENDOR_ID: u32 = 0x10DE;

pub(in crate::Graphics::Pipelines::ShaderReplace) const NVIDIA_616_OOM_HASH: &str = "191ecaed66eea3b1";

pub(in crate::Graphics::Pipelines::ShaderReplace) const NVIDIA_616_OOM_STAGE: &str = "compute";

pub(in crate::Graphics::Pipelines::ShaderReplace) fn parse_nvidia_umd_version(umd_version: u64) -> Option<u32> {
    let hi_word = ((umd_version >> 16) & 0xFFFF) as u32;
    let lo_word = (umd_version & 0xFFFF) as u32;
    if hi_word < 10 || lo_word >= 10_000 {
        return None;
    }
    Some((hi_word - 10) * 10_000 + lo_word)
}

pub(in crate::Graphics::Pipelines::ShaderReplace) fn is_nvidia_616_oom_driver(version: u32) -> bool {
    version >= 61_600
}

pub(in crate::Graphics::Pipelines::ShaderReplace) fn native_nvidia_driver_version() -> Option<u32> {
    static VERSION: OnceLock<Option<u32>> = OnceLock::new();
    *VERSION.get_or_init(|| {
        if crate::Graphics::Host::on_wine() {
            return None;
        }
        use windows::Win32::Graphics::Dxgi::{
            CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIAdapter1, IDXGIDevice,
            IDXGIFactory1,
        };
        use windows::core::Interface;

        let check_adapter = |adapter: &IDXGIAdapter1| -> Option<u32> {
            // SAFETY: plain DXGI descriptor and UMD version queries on a live adapter.
            let desc = unsafe { adapter.GetDesc1() }.ok()?;
            if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0
                || desc.VendorId != NVIDIA_VENDOR_ID
            {
                return None;
            }
            // SAFETY: `CheckInterfaceSupport` returns the 64-bit UMD driver version.
            let ver = unsafe { adapter.CheckInterfaceSupport(&IDXGIDevice::IID) }.ok()?;
            parse_nvidia_umd_version(ver as u64)
        };

        if let Some((adapter, _, _, _)) = crate::Graphics::Dxgi::hardware_adapter_with_luid() {
            return check_adapter(&adapter);
        }

        // SAFETY: plain DXGI factory enumeration.
        let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.ok()?;
        for i in 0.. {
            // SAFETY: plain DXGI adapter enumeration.
            let Ok(adapter) = (unsafe { factory.EnumAdapters1(i) }) else {
                break;
            };
            if let Some(ver) = check_adapter(&adapter) {
                return Some(ver);
            }
        }
        None
    })
}

pub(in crate::Graphics::Pipelines::ShaderReplace) fn force_191ecaed() -> bool {
    false
}

pub(in crate::Graphics::Pipelines::ShaderReplace) fn skipped_driver_version(hash: &str, stage: &str) -> Option<u32> {
    if hash != NVIDIA_616_OOM_HASH || stage != NVIDIA_616_OOM_STAGE {
        return None;
    }
    if force_191ecaed() {
        return None;
    }
    let ver = native_nvidia_driver_version()?;
    is_nvidia_616_oom_driver(ver).then_some(ver)
}

pub(in crate::Graphics::Pipelines::ShaderReplace) fn skip_for_driver(hash: &str, stage: &str) -> bool {
    let Some(ver) = skipped_driver_version(hash, stage) else {
        return false;
    };
    static LOGGED: AtomicBool = AtomicBool::new(false);
    if !LOGGED.swap(true, Relaxed) {
        tracing::info!(
            hash,
            stage,
            nvidia_driver = format_args!("{}.{:02}", ver / 100, ver % 100),
            "shader replacement skipped: avoiding NVIDIA 616.x-621.x driver compiler OOM; \
             falling back to generic translation"
        );
    }
    true
}

pub fn has_active_replacement(hash: &str, stage: &str) -> bool {
    let Some(f) = file(hash, stage) else {
        return false;
    };
    if f.is_rt() && !crate::ShaderIr::Emit::hw_rt() {
        return false;
    }
    !skip_for_driver(hash, stage) || f.small.is_some()
}

/// Shader replacements built into the binary; used when neither the folder nor
/// the cache bundle beside it is there.
static EMBEDDED: OnceLock<&'static [u8]> = OnceLock::new();

/// Hands over the bundle a build script put into the binary.
pub fn embed(bundle: &'static [u8]) {
    let _ = EMBEDDED.set(bundle);
}

pub fn open() -> Result<(), String> {
    FOLDER
        .get_or_init(|| {
            // The bundle built into the binary comes first: it is always the one this build
            // was made with. A folder or an older cache bundle is only a fallback.
            if let Some(embedded) = EMBEDDED.get().filter(|b| !b.is_empty()) {
                let mut bytes = embedded.to_vec();
                if let Ok(files) = read_bundle_bytes(&mut bytes, "the built-in shader bundle")
                    && !files.is_empty()
                {
                    return Ok(files);
                }
            }
            if let Some(dir) = folder()? {
                return read(&dir);
            }
            if let Some(bundle) = bundle_path().filter(|p| p.is_file()) {
                match read_bundle(&bundle) {
                    Ok(files) if !files.is_empty() => return Ok(files),
                    Ok(_) => {}
                    Err(e) => tracing::warn!(error = %e, "shader cache bundle: not used"),
                }
            }
            if let Some(embedded) = EMBEDDED.get() {
                let mut bytes = embedded.to_vec();
                return read_bundle_bytes(&mut bytes, "the built-in shader bundle");
            }
            Ok(HashMap::new())
        })
        .as_ref()
        .map(|_| ())
        .map_err(Clone::clone)
}

/// Shader bundle header; changed with the SeriesEmu cache layout so bundles
/// written by older builds are ignored and rebuilt.
pub(in crate::Graphics::Pipelines::ShaderReplace) const SHADER_BUNDLE_MAGIC: &[u8; 8] = b"SEMUSC02";

pub(in crate::Graphics::Pipelines::ShaderReplace) fn bundle_path() -> Option<PathBuf> {
    crate::System::AppPaths::CacheDir().map(|cache| cache.join("ShaderBundle.bin"))
}

pub(in crate::Graphics::Pipelines::ShaderReplace) fn xor_mask(buf: &mut [u8]) {
    const SEED: [u8; 16] = [
        0x4d, 0x91, 0x2c, 0xe7, 0x58, 0xa3, 0x19, 0x7f, 0xb4, 0x0e, 0x62, 0xd5, 0x3a, 0x8c, 0xf1,
        0x67,
    ];
    let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
    for (i, b) in buf.iter_mut().enumerate() {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let k = ((state >> 32) as u8) ^ SEED[i & 15];
        *b ^= k;
    }
}

pub(in crate::Graphics::Pipelines::ShaderReplace) fn read_bundle(path: &Path) -> Result<HashMap<(String, &'static str), File>, String> {
    let mut raw = std::fs::read(path)
        .map_err(|e| format!("shader cache bundle {} unreadable: {e}", path.display()))?;
    read_bundle_bytes(&mut raw, &format!("shader cache bundle {}", path.display()))
}

fn read_bundle_bytes(
    raw: &mut [u8],
    what: &str,
) -> Result<HashMap<(String, &'static str), File>, String> {
    xor_mask(raw);
    if raw.len() < 12 || &raw[..8] != SHADER_BUNDLE_MAGIC {
        return Err(format!("{what} has invalid header"));
    }
    let raw: &[u8] = raw;
    let count = u32::from_le_bytes(raw[8..12].try_into().expect("4 bytes")) as usize;
    let mut pos = 12usize;
    let read_u32 = |buf: &[u8], p: &mut usize| -> Result<usize, String> {
        if *p + 4 > buf.len() {
            return Err("truncated shader cache bundle".to_owned());
        }
        let v = u32::from_le_bytes(buf[*p..*p + 4].try_into().expect("4 bytes")) as usize;
        *p += 4;
        Ok(v)
    };
    fn read_slice<'a>(buf: &'a [u8], p: &mut usize, len: usize) -> Result<&'a [u8], String> {
        if *p + len > buf.len() {
            return Err("truncated shader cache bundle".to_owned());
        }
        let s = &buf[*p..*p + len];
        *p += len;
        Ok(s)
    }

    let mut files = HashMap::with_capacity(count);
    let mut refused = 0u64;
    for _ in 0..count {
        let hash_bytes = read_slice(&raw, &mut pos, 16)?;
        let hash = std::str::from_utf8(hash_bytes)
            .map_err(|_| "invalid hash in shader cache bundle".to_owned())?
            .to_owned();
        let stage_id = read_slice(&raw, &mut pos, 1)?[0];
        let Some(&(stage, kind)) = STAGES.get(stage_id as usize) else {
            return Err(format!(
                "invalid stage id {stage_id} in shader cache bundle"
            ));
        };
        let dxil_len = read_u32(&raw, &mut pos)?;
        let dxil_bytes = read_slice(&raw, &mut pos, dxil_len)?.to_vec();
        let views_len = read_u32(&raw, &mut pos)?;
        let views_bytes = read_slice(&raw, &mut pos, views_len)?;
        let iface_len = read_u32(&raw, &mut pos)?;
        let iface_bytes = read_slice(&raw, &mut pos, iface_len)?;

        let virtual_path = PathBuf::from(format!("scache://{hash}.{stage}"));
        match load_bytes(hash, stage, kind, virtual_path, dxil_bytes) {
            Ok((key, mut file)) => {
                let mut ok = true;
                if !views_bytes.is_empty() {
                    match std::str::from_utf8(views_bytes)
                        .map_err(|_| "non-utf8 views".to_owned())
                        .and_then(views_str)
                    {
                        Ok((v, heap)) => {
                            file.views = v;
                            file.heap = heap;
                        }
                        Err(why) => {
                            refused += 1;
                            ok = false;
                            tracing::warn!(hash = %key.0, stage = key.1, "shader cache entry refused: {why}");
                        }
                    }
                }
                if ok && !iface_bytes.is_empty() {
                    match std::str::from_utf8(iface_bytes)
                        .map_err(|_| "non-utf8 interface".to_owned())
                        .and_then(read_interface_str)
                    {
                        Ok(iface) => file.interface = Some(iface),
                        Err(why) => {
                            refused += 1;
                            tracing::warn!(hash = %key.0, stage = key.1, "shader cache interface refused: {why}");
                        }
                    }
                }
                if ok {
                    files.insert(key, file);
                }
            }
            Err(why) => {
                refused += 1;
                tracing::warn!("shader cache entry refused: {why}");
            }
        }
    }
    REFUSED.fetch_add(refused, Relaxed);
    tracing::info!(
        bundle = %what,
        usable = files.len(),
        with_structure_views = files.values().filter(|f| !f.views.is_empty()).count(),
        with_interface = files.values().filter(|f| f.interface.is_some()).count(),
        hw_rt = crate::ShaderIr::Emit::hw_rt(),
        refused,
        "shader cache: bundle loaded"
    );
    Ok(files)
}

pub(in crate::Graphics::Pipelines::ShaderReplace) fn files() -> &'static HashMap<(String, &'static str), File> {
    FOLDER
        .get()
        .and_then(|f| f.as_ref().ok())
        .unwrap_or_else(|| EMPTY.get_or_init(HashMap::new))
}

pub(in crate::Graphics::Pipelines::ShaderReplace) fn folder() -> Result<Option<PathBuf>, String> {
    let Ok(exe) = std::env::current_exe() else {
        return Ok(None);
    };
    let at = exe.parent().unwrap_or(Path::new("."));
    let looked: Vec<PathBuf> = [Some(at), at.parent(), at.parent().and_then(Path::parent)]
        .into_iter()
        .flatten()
        .map(|d| d.join("shader-replace"))
        .collect();
    if let Some(found) = looked.iter().find(|d| d.is_dir()) {
        return Ok(Some(found.clone()));
    }
    tracing::info!(
        looked = %looked.iter().map(|d| d.display().to_string()).collect::<Vec<_>>().join(", "),
        "shader replacements: no shader-replace folder found; using generic translator only"
    );
    Ok(None)
}

/// The reduced-size `-O3` builds in `nvidia-small/`, read where the full
/// replacement cannot be compiled by the driver (616 and newer on NVIDIA).
///
/// Opt-in: `191ecaed66eea3b1`'s reduced build (CS_ShadowRenderTiledCascades) draws solid black
/// blocks across shadowed ground on 621.40, and the driver's own skip is what keeps that pass on
/// the translation, so the folder is read only under shader small=1`.
pub(in crate::Graphics::Pipelines::ShaderReplace) fn small_beside(dir: &Path, files: &mut HashMap<(String, &'static str), File>) {
    const SUBDIR: &str = "nvidia-small";
    if !Err::<String, std::env::VarError>(std::env::VarError::NotPresent).is_ok_and(|v| v.trim() == "1") {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir.join(SUBDIR)) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e == "dxil"))
        .collect();
    paths.sort();
    for path in paths {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        let Some((hash, stage, _)) = key(name, ".dxil") else {
            tracing::warn!(file = %path.display(), "shader replacement: a sidecar not named <16 hex digits>.<stage>.dxil");
            continue;
        };
        let Some(file) = files.get_mut(&(hash.clone(), stage)) else {
            tracing::warn!(file = %path.display(), "shader replacement: a sidecar with no full replacement beside it");
            continue;
        };
        match load(&path) {
            Ok((_, small)) => file.small = Some(small.bytes),
            Err(why) => {
                tracing::warn!(file = %path.display(), "shader replacement: an unreadable sidecar: {why}")
            }
        }
    }
}
