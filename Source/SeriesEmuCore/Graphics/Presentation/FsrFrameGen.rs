use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::{ID3D12GraphicsCommandList, ID3D12Resource};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM,
    DXGI_FORMAT_R10G10B10A2_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT,
};
use windows::core::Interface;

use crate::Graphics::Ffx::{self, Header, OK, OverrideVersion, Resource};

const MOTION_VECTORS_AT_OUTPUT: u32 = 1 << 1;
const MOTION_VECTORS_JITTERED: u32 = 1 << 2;
const DEPTH_INVERTED: u32 = 1 << 3;
const HIGH_DYNAMIC_RANGE: u32 = 1 << 5;

const DRAW_DEBUG_TEAR_LINES: u32 = 1 << 0;

const NO_SWAP_CHAIN: u32 = 1 << 3;
const DRAW_DEBUG_PACING_LINES: u32 = 1 << 4;

const HEADERS_VERSION: u32 = (4 << 22) | 2;

const TRANSFER_SRGB: u32 = 0;
const TRANSFER_PQ: u32 = 1;
const TRANSFER_SCRGB: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EnvMode {
    Auto,

    Analytical,

    Ml,

    Off,
}

pub(crate) fn parse_env_mode(value: Option<&str>) -> EnvMode {
    let Some(raw) = value.map(str::trim) else {
        return EnvMode::Auto;
    };
    if raw.is_empty() {
        return EnvMode::Auto;
    }
    if raw == "4" || raw.eq_ignore_ascii_case("ml") || raw.eq_ignore_ascii_case("fsr4") {
        return EnvMode::Ml;
    }
    if raw == "1"
        || raw == "2"
        || raw.eq_ignore_ascii_case("2x")
        || raw.eq_ignore_ascii_case("on")
        || raw.eq_ignore_ascii_case("true")
        || raw.eq_ignore_ascii_case("fsr3")
    {
        return EnvMode::Analytical;
    }
    if raw == "0"
        || raw.eq_ignore_ascii_case("off")
        || raw.eq_ignore_ascii_case("false")
        || raw.eq_ignore_ascii_case("no")
    {
        return EnvMode::Off;
    }
    EnvMode::Auto
}

pub(crate) fn env_mode() -> EnvMode {
    static MODE: OnceLock<EnvMode> = OnceLock::new();
    *MODE.get_or_init(|| parse_env_mode(Err::<String, std::env::VarError>(std::env::VarError::NotPresent).ok().as_deref()))
}

pub(crate) fn fsr4_format_supported(format: DXGI_FORMAT) -> bool {
    matches!(
        format,
        DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM | DXGI_FORMAT_R10G10B10A2_UNORM
    )
}

fn debug_flags() -> u32 {
    static FLAGS: OnceLock<u32> = OnceLock::new();
    *FLAGS.get_or_init(|| {
        let on = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            
            .is_ok_and(|v| v.trim() == "1");
        if on {
            DRAW_DEBUG_TEAR_LINES | DRAW_DEBUG_PACING_LINES
        } else {
            0
        }
    })
}

fn transfer_and_luminance(
    format: DXGI_FORMAT,
    hdr10_active: bool,
    display_nits: Option<[f32; 3]>,
) -> (u32, [f32; 2]) {
    if hdr(format) {
        (TRANSFER_SCRGB, [0.0, 80.0])
    } else if hdr10_active && format == DXGI_FORMAT_R10G10B10A2_UNORM {
        let luminance = display_nits
            .map(|[min, max, _]| [min, max])
            .unwrap_or([0.001, 1000.0]);
        (TRANSFER_PQ, luminance)
    } else {
        (TRANSFER_SRGB, [0.0, 0.0])
    }
}

#[repr(C)]
struct CreateDesc {
    header: Header,
    flags: u32,
    display: [u32; 2],
    max_render: [u32; 2],
    format: u32,
}

#[repr(C)]
struct CreateVersion {
    header: Header,
    version: u32,
}

#[repr(C)]
struct Configure {
    header: Header,
    swap_chain: *mut c_void,
    present_callback: *const c_void,
    present_callback_context: *mut c_void,
    generation_callback: *const c_void,
    generation_callback_context: *mut c_void,
    enabled: bool,
    allow_async: bool,
    hudless: Resource,
    flags: u32,
    only_generated: bool,
    rect: [i32; 4],
    frame: u64,
}

#[repr(C)]
struct Prepare {
    header: Header,
    frame: u64,
    flags: u32,
    list: *mut c_void,
    render: [u32; 2],
    jitter: [f32; 2],
    vectors_scale: [f32; 2],
    frame_ms: f32,
    reset: bool,
    near: f32,
    far: f32,
    fov: f32,
    meters: f32,
    depth: Resource,
    vectors: Resource,
    position: [f32; 3],
    up: [f32; 3],
    right: [f32; 3],
    forward: [f32; 3],
}

#[repr(C)]
struct Generate {
    header: Header,
    list: *mut c_void,
    picture: Resource,
    outputs: [Resource; 4],
    count: u32,
    reset: bool,
    transfer: u32,
    luminance: [f32; 2],
    rect: [i32; 4],
    frame: u64,
}

#[repr(C)]
#[derive(Default)]
struct MemoryUsage {
    total: u64,
    aliasable: u64,
}

#[repr(C)]
struct MemoryQuery {
    header: Header,
    usage: *mut MemoryUsage,
}

const _: () = {
    assert!(std::mem::size_of::<Resource>() == 48);
    assert!(std::mem::size_of::<CreateDesc>() == 40);
    assert!(std::mem::size_of::<Configure>() == 144);
    assert!(std::mem::size_of::<Prepare>() == 232);
    assert!(std::mem::size_of::<Generate>() == 312);
};

pub(crate) fn flags(
    depth_inverted: bool,
    vectors_jittered: bool,
    vectors_at_output: bool,
    picture: DXGI_FORMAT,
) -> u32 {
    let mut flags = 0;
    for (on, flag) in [
        (depth_inverted, DEPTH_INVERTED),
        (vectors_jittered, MOTION_VECTORS_JITTERED),
        (vectors_at_output, MOTION_VECTORS_AT_OUTPUT),
        (hdr(picture), HIGH_DYNAMIC_RANGE),
    ] {
        if on {
            flags |= flag;
        }
    }
    flags
}

fn hdr(picture: DXGI_FORMAT) -> bool {
    picture == DXGI_FORMAT_R16G16B16A16_FLOAT
}

pub(crate) struct Context {
    handle: Ffx::Context,

    next: AtomicU64,

    pub(crate) provider: String,

    pub(crate) memory: u64,
}

// SAFETY: the runtime's handle, used under [`crate::gfx::dlssfg`]'s lock.
unsafe impl Send for Context {}
// SAFETY: as above.
unsafe impl Sync for Context {}

impl Drop for Context {
    fn drop(&mut self) {
        let Some(api) = Ffx::api() else { return };

        // SAFETY: a context the runtime made.
        let result = unsafe { (api.destroy)(&mut self.handle, std::ptr::null()) };
        if result != OK {
            tracing::warn!(
                result,
                "FSR frame generation: the context could not be destroyed"
            );
        }
    }
}

pub(crate) struct Frame<'a> {
    pub swap_chain: *mut c_void,

    pub depth: &'a ID3D12Resource,
    pub vectors: &'a ID3D12Resource,

    pub picture: &'a ID3D12Resource,
    pub output: &'a ID3D12Resource,
    pub size: [u32; 2],
    pub format: DXGI_FORMAT,
    pub render: [u32; 2],

    pub jitter: [f32; 2],
    pub vectors_scale: [f32; 2],
    pub planes: [f32; 2],
    pub fov: f32,
    pub frame_ms: f32,
    pub reset: bool,

    pub position: [f32; 3],
    pub up: [f32; 3],
    pub right: [f32; 3],
    pub forward: [f32; 3],

    pub hudless: Option<&'a ID3D12Resource>,
}

impl Context {
    pub(crate) fn make(
        size: [u32; 2],
        format: DXGI_FORMAT,
        render: [u32; 2],
        flags: u32,
    ) -> Result<Context, String> {
        let api = Ffx::api().ok_or("no FidelityFX runtime")?;
        let offered = Ffx::versions(Ffx::CREATE_FRAMEGENERATION);
        let mode = env_mode();
        let max_major = match mode {
            EnvMode::Analytical => Some(3),
            EnvMode::Auto | EnvMode::Ml | EnvMode::Off => {
                (!fsr4_format_supported(format)).then_some(3)
            }
        };
        let picked = Ffx::pick_provider(&offered, max_major);
        if mode == EnvMode::Ml
            && picked
                .is_some_and(|(_, name)| Ffx::parse_semver(name).is_none_or(|(maj, _, _)| maj < 4))
        {
            tracing::info!(
                format = format.0,
                selected = picked.map(|(_, name)| name).unwrap_or("default"),
                "SeriesEmu FSR FG: FSR 4 ML provider not available for this card/format; falling back to analytical FSR 3"
            );
        }

        let try_create = |override_id: Option<u64>| -> Result<Ffx::Context, u32> {
            let mut backend = Ffx::backend().ok_or(Ffx::ERROR)?;
            let mut version = CreateVersion {
                header: Header {
                    kind: Ffx::CREATE_FRAMEGENERATION_VERSION,
                    next: &mut backend.header,
                },
                version: HEADERS_VERSION,
            };
            let mut override_desc = OverrideVersion {
                header: Header {
                    kind: Ffx::OVERRIDE_VERSION,
                    next: &mut version.header,
                },
                version_id: override_id.unwrap_or(0),
            };
            let next = if override_id.is_some() {
                &mut override_desc.header
            } else {
                &mut version.header
            };
            let mut desc = CreateDesc {
                header: Header {
                    kind: Ffx::CREATE_FRAMEGENERATION,
                    next,
                },
                flags,
                display: size,
                max_render: render,
                format: Ffx::surface_format(format),
            };
            let mut handle: Ffx::Context = std::ptr::null_mut();
            // SAFETY: a chain of descriptions that live until the call returns;

            let result = unsafe { (api.create)(&mut handle, &mut desc.header, std::ptr::null()) };
            if result == OK && !handle.is_null() {
                Ok(handle)
            } else {
                Err(result)
            }
        };

        let mut handle = match picked.map(|(id, _)| id) {
            Some(id) => match try_create(Some(id)) {
                Ok(h) => h,
                Err(first_err) => {
                    tracing::warn!(
                        result = first_err,
                        provider = picked.map(|(_, name)| name).unwrap_or("?"),
                        "SeriesEmu FSR FG: provider override failed; retrying with FidelityFX loader default"
                    );
                    try_create(None)
                        .map_err(|r| format!("the context could not be made (FidelityFX {r})"))?
                }
            },
            None => try_create(None)
                .map_err(|r| format!("the context could not be made (FidelityFX {r})"))?,
        };
        let provider = Ffx::provider(&mut handle).unwrap_or_else(|| "?".to_owned());
        let is_ml = Ffx::parse_semver(&provider).is_some_and(|(maj, _, _)| maj >= 4);
        let color_mode = if hdr(format) {
            "scRGB"
        } else if crate::Graphics::Hdr::hdr_active() && format == DXGI_FORMAT_R10G10B10A2_UNORM {
            "HDR10 PQ"
        } else {
            "SDR"
        };
        tracing::info!(
            provider = %provider,
            kind = if is_ml { "FSR 4 ML" } else { "FSR 3 analytical" },
            color_mode,
            format = format.0,
            "SeriesEmu FSR FG: confirmed frame generation provider (2x max)"
        );
        let mut usage = MemoryUsage::default();
        let mut query = MemoryQuery {
            header: Header::new(Ffx::QUERY_FRAMEGENERATION_GPU_MEMORY_USAGE),
            usage: &mut usage,
        };
        // SAFETY: a context the runtime made; it writes the usage.
        let memory = if unsafe { (api.query)(&mut handle, &mut query.header) } == OK {
            usage.total
        } else {
            0
        };
        Ok(Context {
            handle,
            next: AtomicU64::new(0),
            provider,
            memory,
        })
    }

    pub(crate) fn generate(
        &self,
        list: &ID3D12GraphicsCommandList,
        f: &Frame,
    ) -> Result<(), String> {
        let api = Ffx::api().ok_or("no FidelityFX runtime")?;
        let frame = self.next.fetch_add(1, Relaxed);
        let rect = [0, 0, f.size[0] as i32, f.size[1] as i32];
        let dispatch_flags = NO_SWAP_CHAIN | debug_flags();
        let mut handle = self.handle;

        let hudless = f.hudless.filter(|t| {
            // SAFETY: live D3D12 texture.
            let desc = unsafe { t.GetDesc() };
            let same = [desc.Width as u32, desc.Height] == f.size;
            if !same {
                static WARNED: AtomicBool = AtomicBool::new(false);
                if !WARNED.swap(true, Relaxed) {
                    tracing::warn!(
                        hudless = ?[desc.Width as u32, desc.Height],
                        picture = ?f.size,
                        "SeriesEmu FSR FG: skipping hudless texture whose size does not match picture (said once)"
                    );
                }
            }
            same
        });
        let configure = Configure {
            header: Header::new(Ffx::CONFIGURE_FRAMEGENERATION),
            swap_chain: f.swap_chain,
            present_callback: std::ptr::null(),
            present_callback_context: std::ptr::null_mut(),
            generation_callback: std::ptr::null(),
            generation_callback_context: std::ptr::null_mut(),
            enabled: true,
            allow_async: false,
            hudless: hudless.map_or(Resource::NONE, |t| {
                Ffx::resource(t, Ffx::STATE_COMPUTE_READ)
            }),
            flags: dispatch_flags,
            only_generated: false,
            rect,
            frame,
        };
        // SAFETY: a context the runtime made and a description that lives

        let result = unsafe { (api.configure)(&mut handle, &configure.header) };
        if result != OK {
            return Err(format!("configuring returned FidelityFX {result}"));
        }
        let frame_ms = if f.frame_ms.is_finite() && f.frame_ms > 0.0 {
            f.frame_ms
        } else {
            16.667
        };
        let prepare = Prepare {
            header: Header::new(Ffx::DISPATCH_FRAMEGENERATION_PREPARE_V2),
            frame,
            flags: dispatch_flags,
            list: list.as_raw(),
            render: f.render,
            jitter: f.jitter.map(|v| if v.is_finite() { v } else { 0.0 }),
            vectors_scale: f
                .vectors_scale
                .map(|v| if v.is_finite() && v != 0.0 { v } else { 1.0 }),
            frame_ms,
            reset: f.reset,
            near: f.planes[0],
            far: f.planes[1],
            fov: f.fov,

            meters: 0.0,
            depth: Ffx::resource(f.depth, Ffx::STATE_COMPUTE_READ),
            vectors: Ffx::resource(f.vectors, Ffx::STATE_COMPUTE_READ),
            position: f.position,
            up: f.up,
            right: f.right,
            forward: f.forward,
        };
        // SAFETY: as above; an open list of ours and live textures.
        let result = unsafe { (api.dispatch)(&mut handle, &prepare.header) };
        if result != OK {
            return Err(format!("the preparation returned FidelityFX {result}"));
        }
        let mut outputs = [Resource::NONE; 4];
        outputs[0] = Ffx::resource(f.output, Ffx::STATE_UNORDERED_ACCESS);
        let (transfer, luminance) = transfer_and_luminance(
            f.format,
            crate::Graphics::Hdr::hdr_active(),
            crate::Graphics::Hdr::display_info(),
        );
        let generate = Generate {
            header: Header::new(Ffx::DISPATCH_FRAMEGENERATION),
            list: list.as_raw(),
            picture: Ffx::resource(f.picture, Ffx::STATE_COMPUTE_READ),
            outputs,
            count: 1,
            reset: f.reset,
            transfer,
            luminance,
            rect,
            frame,
        };
        // SAFETY: as above.
        let result = unsafe { (api.dispatch)(&mut handle, &generate.header) };
        if result != OK {
            return Err(format!("the generation returned FidelityFX {result}"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod Tests {
    use super::*;

    #[test]
    fn env_mode_parses_semu_fsr_framegen_values() {
        assert_eq!(parse_env_mode(None), EnvMode::Auto);
        assert_eq!(parse_env_mode(Some("")), EnvMode::Auto);
        assert_eq!(parse_env_mode(Some("0")), EnvMode::Off);
        assert_eq!(parse_env_mode(Some("off")), EnvMode::Off);
        assert_eq!(parse_env_mode(Some("1")), EnvMode::Analytical);
        assert_eq!(parse_env_mode(Some("2x")), EnvMode::Analytical);
        assert_eq!(parse_env_mode(Some("4")), EnvMode::Ml);
        assert_eq!(parse_env_mode(Some(" 4 ")), EnvMode::Ml);
        assert_eq!(parse_env_mode(Some("fsr4")), EnvMode::Ml);
    }

    #[test]
    fn hdr10_and_scrgb_flags_and_transfer_functions() {
        assert!(fsr4_format_supported(DXGI_FORMAT_R8G8B8A8_UNORM));
        assert!(fsr4_format_supported(DXGI_FORMAT_B8G8R8A8_UNORM));
        assert!(fsr4_format_supported(DXGI_FORMAT_R10G10B10A2_UNORM));
        assert!(!fsr4_format_supported(DXGI_FORMAT_R16G16B16A16_FLOAT));

        assert_eq!(
            flags(true, false, false, DXGI_FORMAT_R10G10B10A2_UNORM) & HIGH_DYNAMIC_RANGE,
            0
        );
        assert_ne!(
            flags(true, false, false, DXGI_FORMAT_R16G16B16A16_FLOAT) & HIGH_DYNAMIC_RANGE,
            0
        );

        assert_eq!(
            transfer_and_luminance(DXGI_FORMAT_R8G8B8A8_UNORM, false, None),
            (TRANSFER_SRGB, [0.0, 0.0])
        );
        assert_eq!(
            transfer_and_luminance(DXGI_FORMAT_R10G10B10A2_UNORM, false, None),
            (TRANSFER_SRGB, [0.0, 0.0])
        );
        assert_eq!(
            transfer_and_luminance(
                DXGI_FORMAT_R10G10B10A2_UNORM,
                true,
                Some([0.005, 1000.0, 600.0])
            ),
            (TRANSFER_PQ, [0.005, 1000.0])
        );
        assert_eq!(
            transfer_and_luminance(
                DXGI_FORMAT_R16G16B16A16_FLOAT,
                true,
                Some([0.005, 1000.0, 600.0])
            ),
            (TRANSFER_SCRGB, [0.0, 80.0])
        );
    }
}
