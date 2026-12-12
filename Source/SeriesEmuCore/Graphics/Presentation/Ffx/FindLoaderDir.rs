use super::*;

pub const OK: u32 = 0;

pub const ERROR: u32 = 1;

pub const UNKNOWN_DESCTYPE: u32 = 2;

pub const PARAMETER: u32 = 6;

pub const QUERY_GET_VERSIONS: u64 = 4;

pub const OVERRIDE_VERSION: u64 = 5;

pub const QUERY_GET_PROVIDER_VERSION: u64 = 6;

pub const CREATE_BACKEND_DX12: u64 = 0x0000_0002;

pub const CREATE_UPSCALE: u64 = 0x0001_0000;

pub const DISPATCH_UPSCALE: u64 = 0x0001_0001;

pub const QUERY_UPSCALE_JITTER_PHASE_COUNT: u64 = 0x0001_0004;

pub const QUERY_UPSCALE_JITTER_OFFSET: u64 = 0x0001_0005;

pub const QUERY_UPSCALE_GPU_MEMORY: u64 = 0x0001_0008;

pub const CREATE_UPSCALE_VERSION: u64 = 0x0001_000B;

pub const CREATE_FRAMEGENERATION: u64 = 0x0002_0001;

pub const CONFIGURE_FRAMEGENERATION: u64 = 0x0002_0002;

pub const DISPATCH_FRAMEGENERATION: u64 = 0x0002_0003;

pub const DISPATCH_FRAMEGENERATION_PREPARE: u64 = 0x0002_0004;

pub const QUERY_FRAMEGENERATION_GPU_MEMORY_USAGE: u64 = 0x0002_0007;

pub const CREATE_FRAMEGENERATION_HUDLESS: u64 = 0x0002_0009;

pub const DISPATCH_FRAMEGENERATION_PREPARE_CAMERAINFO: u64 = 0x0002_000A;

pub const DISPATCH_FRAMEGENERATION_PREPARE_V2: u64 = 0x0002_000C;

pub const CREATE_FRAMEGENERATION_VERSION: u64 = 0x0002_000E;

pub const STATE_COMMON: u32 = 1 << 0;

pub const STATE_UNORDERED_ACCESS: u32 = 1 << 1;

pub const STATE_COMPUTE_READ: u32 = 1 << 2;

pub const STATE_PIXEL_READ: u32 = 1 << 3;

pub const STATE_PIXEL_COMPUTE_READ: u32 = STATE_PIXEL_READ | STATE_COMPUTE_READ;

pub const STATE_COPY_SRC: u32 = 1 << 4;

pub const STATE_COPY_DEST: u32 = 1 << 5;

pub const STATE_INDIRECT_ARGUMENT: u32 = 1 << 6;

pub const STATE_RENDER_TARGET: u32 = 1 << 8;

pub const STATE_DEPTH_ATTACHMENT: u32 = 1 << 9;

pub(in crate::Graphics::Presentation::Ffx) const LOADER_DLL: &str = "amd_fidelityfx_loader_dx12.dll";

pub(in crate::Graphics::Presentation::Ffx) const UPSCALER_DLL: &str = "amd_fidelityfx_upscaler_dx12.dll";

pub(in crate::Graphics::Presentation::Ffx) const FRAMEGEN_DLL: &str = "amd_fidelityfx_framegeneration_dx12.dll";

pub(in crate::Graphics::Presentation::Ffx) const MAX_PROVIDERS: u64 = 64;

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ResourceDescription {
    pub kind: u32,
    pub format: u32,
    pub width: u32,
    pub height: u32,
    pub depth: u32,
    pub mip_count: u32,
    pub flags: u32,
    pub usage: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct Resource {
    pub resource: *mut c_void,
    pub description: ResourceDescription,
    pub state: u32,
}

impl Resource {
    pub const NONE: Resource = Resource {
        resource: std::ptr::null_mut(),
        description: ResourceDescription {
            kind: 0,
            format: 0,
            width: 0,
            height: 0,
            depth: 0,
            mip_count: 0,
            flags: 0,
            usage: 0,
        },
        state: 0,
    };
}

pub fn surface_format(format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT) -> u32 {
    use windows::Win32::Graphics::Dxgi::Common::*;
    match format {
        DXGI_FORMAT_R32G32B32A32_TYPELESS => 1,
        DXGI_FORMAT_R32G32B32A32_UINT => 2,
        DXGI_FORMAT_R32G32B32A32_FLOAT => 3,
        DXGI_FORMAT_R16G16B16A16_FLOAT => 4,
        DXGI_FORMAT_R32G32_FLOAT => 6,
        DXGI_FORMAT_X32_TYPELESS_G8X24_UINT
        | DXGI_FORMAT_X24_TYPELESS_G8_UINT
        | DXGI_FORMAT_R8_UINT => 7,
        DXGI_FORMAT_R24G8_TYPELESS
        | DXGI_FORMAT_D24_UNORM_S8_UINT
        | DXGI_FORMAT_R24_UNORM_X8_TYPELESS
        | DXGI_FORMAT_R32_UINT => 8,
        DXGI_FORMAT_R8G8B8A8_TYPELESS => 9,
        DXGI_FORMAT_R8G8B8A8_UNORM => 10,
        DXGI_FORMAT_R8G8B8A8_SNORM => 11,
        DXGI_FORMAT_R8G8B8A8_UNORM_SRGB => 12,
        DXGI_FORMAT_B8G8R8A8_TYPELESS => 13,
        DXGI_FORMAT_B8G8R8A8_UNORM => 14,
        DXGI_FORMAT_B8G8R8A8_UNORM_SRGB => 15,
        DXGI_FORMAT_R11G11B10_FLOAT => 16,
        DXGI_FORMAT_R10G10B10A2_UNORM => 17,
        DXGI_FORMAT_R16G16_FLOAT => 18,
        DXGI_FORMAT_R16G16_UINT => 19,
        DXGI_FORMAT_R16_FLOAT => 21,
        DXGI_FORMAT_R16_UINT => 22,
        DXGI_FORMAT_D16_UNORM | DXGI_FORMAT_R16_UNORM => 23,
        DXGI_FORMAT_R16_SNORM => 24,
        DXGI_FORMAT_R8_UNORM | DXGI_FORMAT_A8_UNORM => 25,
        DXGI_FORMAT_R8G8_UNORM => 26,
        DXGI_FORMAT_R8G8_UINT => 27,
        DXGI_FORMAT_R32G8X24_TYPELESS
        | DXGI_FORMAT_D32_FLOAT_S8X24_UINT
        | DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS
        | DXGI_FORMAT_D32_FLOAT
        | DXGI_FORMAT_R32_FLOAT => 28,
        DXGI_FORMAT_R9G9B9E5_SHAREDEXP => 29,
        DXGI_FORMAT_R16G16B16A16_TYPELESS => 30,
        DXGI_FORMAT_R32G32_TYPELESS => 31,
        DXGI_FORMAT_R10G10B10A2_TYPELESS => 32,
        DXGI_FORMAT_R16G16_TYPELESS => 33,
        DXGI_FORMAT_R16_TYPELESS => 34,
        DXGI_FORMAT_R8_TYPELESS => 35,
        DXGI_FORMAT_R8G8_TYPELESS => 36,
        DXGI_FORMAT_R32_TYPELESS => 37,
        DXGI_FORMAT_R8_SNORM => 39,
        _ => 0,
    }
}

pub fn resource(
    texture: &windows::Win32::Graphics::Direct3D12::ID3D12Resource,
    state: u32,
) -> Resource {
    use windows::Win32::Graphics::Direct3D12::{
        D3D12_RESOURCE_DIMENSION_TEXTURE1D, D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        D3D12_RESOURCE_DIMENSION_TEXTURE3D, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
    };
    use windows::Win32::Graphics::Dxgi::Common::*;
    // SAFETY: a live resource.
    let desc = unsafe { texture.GetDesc() };

    const DEPTH_TARGET: u32 = 1 << 2;
    const STENCIL_TARGET: u32 = 1 << 5;
    const UAV: u32 = 1 << 1;
    let mut usage = match desc.Format {
        DXGI_FORMAT_D16_UNORM | DXGI_FORMAT_D32_FLOAT => DEPTH_TARGET,
        DXGI_FORMAT_D24_UNORM_S8_UINT | DXGI_FORMAT_D32_FLOAT_S8X24_UINT => {
            DEPTH_TARGET | STENCIL_TARGET
        }
        _ => 0,
    };
    if desc
        .Flags
        .contains(D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS)
    {
        usage |= UAV;
    }

    let kind = match (desc.Dimension, desc.DepthOrArraySize) {
        (D3D12_RESOURCE_DIMENSION_TEXTURE1D, _) => 1,
        (D3D12_RESOURCE_DIMENSION_TEXTURE2D, 6) => 3,
        (D3D12_RESOURCE_DIMENSION_TEXTURE2D, _) => 2,
        (D3D12_RESOURCE_DIMENSION_TEXTURE3D, _) => 4,
        _ => 0,
    };
    Resource {
        resource: texture.as_raw(),
        description: ResourceDescription {
            kind,
            format: surface_format(desc.Format),
            width: desc.Width as u32,
            height: desc.Height,
            depth: u32::from(desc.DepthOrArraySize),
            mip_count: u32::from(desc.MipLevels),
            flags: 0,
            usage,
        },
        state,
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct Header {
    pub kind: u64,
    pub next: *mut Header,
}

impl Header {
    pub const fn new(kind: u64) -> Self {
        Self {
            kind,
            next: std::ptr::null_mut(),
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct BackendDx12 {
    pub header: Header,
    pub device: *mut c_void,
}

#[repr(C)]
pub(in crate::Graphics::Presentation::Ffx) struct GetVersions {
    pub(in crate::Graphics::Presentation::Ffx) header: Header,
    pub(in crate::Graphics::Presentation::Ffx) create_desc_type: u64,
    pub(in crate::Graphics::Presentation::Ffx) device: *mut c_void,
    pub(in crate::Graphics::Presentation::Ffx) count: *mut u64,
    pub(in crate::Graphics::Presentation::Ffx) ids: *mut u64,
    pub(in crate::Graphics::Presentation::Ffx) names: *mut *const u8,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct OverrideVersion {
    pub header: Header,
    pub version_id: u64,
}

#[repr(C)]
pub struct ProviderVersion {
    pub header: Header,
    pub id: u64,
    pub name: *const u8,
}

const _: () = {
    assert!(std::mem::size_of::<OverrideVersion>() == 24);
    assert!(std::mem::size_of::<ProviderVersion>() == 32);
};

pub type Context = *mut c_void;

pub(in crate::Graphics::Presentation::Ffx) type Create = unsafe extern "C" fn(*mut Context, *mut Header, *const c_void) -> u32;

pub(in crate::Graphics::Presentation::Ffx) type Destroy = unsafe extern "C" fn(*mut Context, *const c_void) -> u32;

pub(in crate::Graphics::Presentation::Ffx) type Configure = unsafe extern "C" fn(*mut Context, *const Header) -> u32;

pub(in crate::Graphics::Presentation::Ffx) type Query = unsafe extern "C" fn(*mut Context, *mut Header) -> u32;

pub(in crate::Graphics::Presentation::Ffx) type Dispatch = unsafe extern "C" fn(*mut Context, *const Header) -> u32;

pub struct Api {
    pub create: Create,
    pub destroy: Destroy,
    pub configure: Configure,
    pub query: Query,
    pub dispatch: Dispatch,
}

pub(in crate::Graphics::Presentation::Ffx) static API: OnceLock<Api> = OnceLock::new();

pub(in crate::Graphics::Presentation::Ffx) static LOADER_DIR: OnceLock<PathBuf> = OnceLock::new();

pub fn api() -> Option<&'static Api> {
    API.get()
}

pub fn loader_dir() -> Option<&'static Path> {
    LOADER_DIR.get().map(PathBuf::as_path)
}

pub fn backend() -> Option<BackendDx12> {
    let host = crate::Graphics::Host::host()?;
    Some(BackendDx12 {
        header: Header::new(CREATE_BACKEND_DX12),
        device: host.device.as_raw(),
    })
}

pub(in crate::Graphics::Presentation::Ffx) fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    s.encode_wide().chain(Some(0)).collect()
}

pub(in crate::Graphics::Presentation::Ffx) fn export(module: usize, name: &std::ffi::CStr) -> Result<usize, String> {
    use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
    // SAFETY: a loaded module and a terminated name.
    match unsafe { GetProcAddress(module as _, name.as_ptr().cast()) } {
        Some(f) => Ok(f as usize),
        None => Err(format!(
            "the FidelityFX loader has no {}",
            name.to_string_lossy()
        )),
    }
}

pub fn parse_semver(name: &str) -> Option<(u32, u32, u32)> {
    let mut parts = name.trim().split('.').map(|n| n.parse::<u32>().ok());
    Some((
        parts.next()??,
        parts.next()??,
        parts.next().flatten().unwrap_or(0),
    ))
}

pub fn pick_provider<'a>(
    offered: &'a [(u64, String)],
    max_major: Option<u32>,
) -> Option<(u64, &'a str)> {
    let best = |want: &dyn Fn((u32, u32, u32)) -> bool| {
        offered
            .iter()
            .filter_map(|(id, name)| {
                (*id != 0)
                    .then(|| {
                        parse_semver(name)
                            .filter(|&v| want(v))
                            .map(|v| (v, *id, name.as_str()))
                    })
                    .flatten()
            })
            .max_by_key(|(v, _, _)| *v)
            .map(|(_, id, name)| (id, name))
    };
    match max_major {
        None => best(&|(maj, _, _)| maj >= 4)
            .or_else(|| best(&|(maj, min, _)| maj == 3 && min >= 1))
            .or_else(|| {
                offered
                    .iter()
                    .find(|(id, _)| *id != 0)
                    .map(|(id, name)| (*id, name.as_str()))
            }),
        Some(cap) => best(&|(maj, min, _)| maj <= cap && (maj < 3 || min >= 1))
            .or_else(|| best(&|(maj, _, _)| maj <= cap)),
    }
}

pub fn versions(create_desc_type: u64) -> Vec<(u64, String)> {
    let (Some(api), Some(host)) = (api(), crate::Graphics::Host::host()) else {
        return Vec::new();
    };
    let mut count = 0u64;
    let mut q = GetVersions {
        header: Header::new(QUERY_GET_VERSIONS),
        create_desc_type,
        device: host.device.as_raw(),
        count: &mut count,
        ids: std::ptr::null_mut(),
        names: std::ptr::null_mut(),
    };
    // SAFETY: the runtime's query with no context; it writes the count.
    if unsafe { (api.query)(std::ptr::null_mut(), &mut q.header) } != OK
        || !(1..=MAX_PROVIDERS).contains(&count)
    {
        return Vec::new();
    }
    let mut ids = vec![0u64; count as usize];
    let mut names = vec![std::ptr::null::<u8>(); count as usize];
    q.ids = ids.as_mut_ptr();
    q.names = names.as_mut_ptr();
    // SAFETY: arrays of `count` entries, as the first call said.
    if unsafe { (api.query)(std::ptr::null_mut(), &mut q.header) } != OK {
        return Vec::new();
    }
    let n = (count as usize).min(ids.len());
    ids.iter()
        .zip(&names)
        .take(n)
        .map(|(&id, &name)| {
            let text = if name.is_null() {
                String::from("?")
            } else {
                // SAFETY: a terminated string the runtime keeps.
                unsafe { std::ffi::CStr::from_ptr(name.cast()) }
                    .to_string_lossy()
                    .into_owned()
            };
            (id, text)
        })
        .collect()
}

pub fn provider(context: &mut Context) -> Option<String> {
    let api = api()?;
    let mut q = ProviderVersion {
        header: Header::new(QUERY_GET_PROVIDER_VERSION),
        id: 0,
        name: std::ptr::null(),
    };
    // SAFETY: a context the runtime made; it writes the name's pointer.
    if unsafe { (api.query)(context, &mut q.header) } != OK || q.name.is_null() {
        return None;
    }
    // SAFETY: a terminated string the runtime keeps.
    Some(
        unsafe { std::ffi::CStr::from_ptr(q.name.cast()) }
            .to_string_lossy()
            .into_owned(),
    )
}

pub(in crate::Graphics::Presentation::Ffx) fn resolve_loader_in_dir(base: &Path) -> Option<PathBuf> {
    for rel in [
        Path::new(""),
        Path::new("FidelityFX").join("bin").as_path(),
        Path::new("bin"),
    ] {
        let dir = if rel.as_os_str().is_empty() {
            base.to_path_buf()
        } else {
            base.join(rel)
        };
        if dir.join(LOADER_DLL).is_file() {
            return Some(dir);
        }
    }
    None
}

pub(in crate::Graphics::Presentation::Ffx) fn find_loader_dir() -> Result<(PathBuf, &'static str), String> {
    let mut explicit_missing: Vec<String> = Vec::new();
    let var = "the launcher's AMD SDK folder";
    {
        if let Some(raw) = crate::System::LaunchOptions::VarOs(crate::System::LaunchOptions::LaunchOption::AmdSdkDir) {
            let trimmed = raw.to_string_lossy();
            let trimmed = trimmed.trim();
            let base = PathBuf::from(trimmed);
            if let Some(found) = resolve_loader_in_dir(&base) {
                return Ok((found, var));
            }
            explicit_missing.push(format!("{var}={}", base.display()));
        }
    }

    let mut roots: Vec<(PathBuf, &'static str)> = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(exe_dir) = exe.parent()
    {
        if exe_dir.join(LOADER_DLL).is_file() {
            return Ok((exe_dir.to_path_buf(), "exe-dir"));
        }
        roots.push((exe_dir.to_path_buf(), "exe-dir"));
        let mut parent = exe_dir.parent();
        for _ in 0..2 {
            if let Some(p) = parent {
                roots.push((p.to_path_buf(), "repo-dir"));
                parent = p.parent();
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir()
        && !roots.iter().any(|(r, _)| r == &cwd)
    {
        roots.push((cwd, "cwd"));
    }

    for (root, source) in &roots {
        for sub in [
            Path::new("amd-sdk").join("FidelityFX").join("bin"),
            Path::new("amd-sdk").join("bin"),
            PathBuf::from("amd-sdk"),
            Path::new("fidelityfx").join("bin"),
            PathBuf::from("fidelityfx"),
        ] {
            let candidate = root.join(&sub);
            if let Some(found) = resolve_loader_in_dir(&candidate) {
                return Ok((found, *source));
            }
        }
    }

    if !explicit_missing.is_empty() {
        Err(format!(
            "no {LOADER_DLL} found in {} or default amd-sdk\\FidelityFX\\bin",
            explicit_missing.join(", ")
        ))
    } else {
        Err(format!(
            "AMD FidelityFX SDK v2.4.0 not found (checked amd-sdk\\FidelityFX\\bin)"
        ))
    }
}

pub fn prepare() -> Result<String, String> {
    static ANSWER: OnceLock<Result<String, String>> = OnceLock::new();
    ANSWER.get_or_init(load).clone()
}
