use super::*;

pub(in crate::Graphics::Presentation::Dlss) fn env_var(option: Option<crate::System::LaunchOptions::LaunchOption>) -> Option<String> {
    option.and_then(crate::System::LaunchOptions::Get).filter(|v| !v.trim().is_empty())
}

pub fn wanted() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let Some(v) = env_var(Some(crate::System::LaunchOptions::LaunchOption::Upscaler)) else {
            return true;
        };
        if !v.trim().eq_ignore_ascii_case("off") {
            return true;
        }

        let dlss_or_fsr_on = Err::<String, std::env::VarError>(std::env::VarError::NotPresent).is_ok_and(|x| x.trim() == "1")
            || crate::System::LaunchOptions::Var(crate::System::LaunchOptions::LaunchOption::FsrUpscaler).is_ok_and(|x| x.trim() == "1");
        if dlss_or_fsr_on {
            tracing::warn!(
                "dlss: ignoring stale upscaler=off because dlss=1 / pc fsr=1 is active"
            );
            return true;
        }
        false
    })
}

pub const OWN: u32 = 0;

pub const DLSS: u32 = 1;

pub const FSR: u32 = 2;

pub(in crate::Graphics::Presentation::Dlss) const DEFAULT: u32 = u32::MAX;

pub(in crate::Graphics::Presentation::Dlss) static ASKED_UPSCALER: AtomicU32 = AtomicU32::new(DEFAULT);

pub(in crate::Graphics::Presentation::Dlss) static ASKED_SCALE: AtomicU32 = AtomicU32::new(0x3F00_0000);

pub(in crate::Graphics::Presentation::Dlss) static TAKEN: AtomicU64 = AtomicU64::new(NOT_TAKEN);

pub(in crate::Graphics::Presentation::Dlss) const NOT_TAKEN: u64 = u64::MAX;

pub(in crate::Graphics::Presentation::Dlss) const UPSCALER_SHIFT: u32 = 32;

pub(in crate::Graphics::Presentation::Dlss) static MISSING: [OnceLock<String>; 2] = [const { OnceLock::new() }; 2];

pub(in crate::Graphics::Presentation::Dlss) static RESET_REQUEST: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Graphics::Presentation::Dlss) static RENDER_THREAD: AtomicBool = AtomicBool::new(false);

pub(in crate::Graphics::Presentation::Dlss) static NOT_USED: OnceLock<String> = OnceLock::new();

pub(in crate::Graphics::Presentation::Dlss) const GRID: i32 = 16;

pub(in crate::Graphics::Presentation::Dlss) fn ready(upscaler: u32) -> bool {
    match upscaler {
        DLSS => NGX.get().is_some(),
        FSR => crate::Graphics::Fsr::ready(),
        _ => true,
    }
}

pub(in crate::Graphics::Presentation::Dlss) fn name(upscaler: u32) -> &'static str {
    match upscaler {
        DLSS => "DLSS",
        FSR => "FSR",
        _ => "app own",
    }
}

pub(in crate::Graphics::Presentation::Dlss) fn upscaler_of(taken: u64) -> u32 {
    (taken >> UPSCALER_SHIFT) as u32
}

pub(in crate::Graphics::Presentation::Dlss) fn asked_upscaler() -> u32 {
    match ASKED_UPSCALER.load(Relaxed) {
        DEFAULT => [DLSS, FSR].into_iter().find(|&u| ready(u)).unwrap_or(OWN),
        u if ready(u) => u,
        _ => OWN,
    }
}

pub(in crate::Graphics::Presentation::Dlss) fn asked_for() -> u64 {
    u64::from(ASKED_SCALE.load(Relaxed)) | u64::from(asked_upscaler()) << UPSCALER_SHIFT
}

pub fn ask_upscaler(which: Option<u32>) {
    let which = which
        .filter(|w| matches!(*w, OWN | DLSS | FSR))
        .unwrap_or(DEFAULT);
    ASKED_UPSCALER.store(which, Relaxed);
}

pub fn missing(upscaler: u32, why: &str) {
    if let Some(slot) = upscaler
        .checked_sub(1)
        .and_then(|i| MISSING.get(i as usize))
    {
        let _ = slot.set(why.to_owned());
    }
}

pub fn ask_scale(scale: f64) {
    ASKED_SCALE.store((scale as f32).to_bits(), Relaxed);
}

pub fn reset_hooked(request: usize) {
    RESET_REQUEST.store(request, Relaxed);
}

pub fn render_thread_hooked() {
    RENDER_THREAD.store(true, Relaxed);
}

pub fn not_used(why: &str) {
    let _ = NOT_USED.set(why.to_owned());
}

pub fn live() -> bool {
    NOT_USED.get().is_none() && RESET_REQUEST.load(Relaxed) != 0 && RENDER_THREAD.load(Relaxed)
}

pub fn status() -> String {
    if let Some(why) = NOT_USED.get() {
        return crate::System::I18n::format("status.not_there", &[why]);
    }
    let mut said = Vec::new();
    let asked = ASKED_UPSCALER.load(Relaxed);
    if matches!(asked, DLSS | FSR) && !ready(asked) {
        let why = MISSING[asked as usize - 1]
            .get()
            .map(String::as_str)
            .unwrap_or_else(|| crate::System::I18n::text("status.not_readied"));
        said.push(crate::System::I18n::format(
            "status.upscaler_missing",
            &[&name(asked), &why],
        ));
    }
    match TAKEN.load(Relaxed) {
        taken if taken != NOT_TAKEN && taken != asked_for() => {
            let key = if live() {
                "status.waits_frame_reset"
            } else {
                "status.taken_next_start"
            };
            said.push(crate::System::I18n::text(key).to_owned());
        }
        taken => match upscaler_of(if taken == NOT_TAKEN {
            asked_for()
        } else {
            taken
        }) {
            DLSS => said.push(crate::System::I18n::text("status.dlss_answers").to_owned()),
            FSR => said.push(match crate::Graphics::Fsr::version() {
                Some(v) => crate::System::I18n::format("status.fsr_version_answers", &[&v]),
                None => crate::System::I18n::text("status.fsr_answers").to_owned(),
            }),
            _ => {}
        },
    }
    said.join(" ")
}

pub(in crate::Graphics::Presentation::Dlss) fn taken() -> u64 {
    let asked = asked_for();
    match TAKEN.compare_exchange(NOT_TAKEN, asked, Relaxed, Relaxed) {
        Ok(_) => asked,
        Err(taken) => taken,
    }
}

pub fn render_frame_begins() {
    let request = RESET_REQUEST.load(Relaxed);
    let taken = TAKEN.load(Relaxed);
    if request != 0 && taken != NOT_TAKEN && taken != asked_for() {
        // SAFETY: app global in its mapped image, a byte its own

        unsafe { (request as *mut u8).write_volatile(1) };
    }
}

pub(crate) fn upscaler() -> u32 {
    upscaler_of(match TAKEN.load(Relaxed) {
        NOT_TAKEN => asked_for(),
        taken => taken,
    })
}

pub(crate) fn on() -> bool {
    upscaler() != OWN
}

pub fn resetting() {
    crate::Graphics::SlotFree::frame_reset();
    let asked = asked_for();
    let was = TAKEN.swap(asked, Relaxed);
    if was != asked {
        tracing::info!(
            upscaler = name(upscaler_of(asked)),
            scale = f32::from_bits(asked as u32),
            "upscaler: the settings' choice taken at app frame reset"
        );
    }
}

pub fn answers() -> bool {
    upscaler_of(taken()) != OWN
}

/// The render size the upscaler draws at: about `scale` of the output, on the grid, and of
/// the output's own shape.
///
/// Snapping each side to the grid on its own gives most scales a size of a slightly
/// different shape (Balanced at 1080p was 1120x624, 1.795 against 1.778; Performance
/// 960x544), which the upscaler maps onto the screen stretched: smears and coloured
/// speckles that Quality (2/3, 1280x720) never had. So the size is the output's shape in
/// whole steps that land on the grid on both sides (256x144 for any 16:9 output), the step
/// count nearest `scale`. Native (DLAA) and an output whose shape has no such step within it (an odd size)
/// keeps the per-side snap.
pub fn render_size(width: i32, height: i32) -> (i32, i32) {
    let scale = f64::from(f32::from_bits(taken() as u32));
    // Native (DLAA) keeps the output itself, snapped as before.
    let shaped = if scale < 0.99 { same_shape_size(width, height, scale) } else { None };
    shaped.unwrap_or_else(|| {
        let side = |output: i32| {
            let lines = (f64::from(output) * scale / f64::from(GRID) + 0.5).floor() as i32;
            lines.min(output / GRID).max(1) * GRID
        };
        (side(width), side(height))
    })
}

/// About `scale` of `width` x `height`, of exactly its shape, both sides on the grid.
pub(in crate::Graphics::Presentation::Dlss) fn same_shape_size(width: i32, height: i32, scale: f64) -> Option<(i32, i32)> {
    fn gcd(mut a: i32, mut b: i32) -> i32 {
        while b != 0 {
            (a, b) = (b, a % b);
        }
        a
    }
    if width <= 0 || height <= 0 {
        return None;
    }
    let g = gcd(width, height);
    let (a, b) = (width / g, height / g);
    let (ka, kb) = (GRID / gcd(a, GRID), GRID / gcd(b, GRID));
    let k = ka / gcd(ka, kb) * kb;
    let (step_w, step_h) = (a.checked_mul(k)?, b.checked_mul(k)?);
    let most = (width / step_w).min(height / step_h);
    if most < 1 {
        return None;
    }
    let n = (f64::from(width) * scale / f64::from(step_w)).round() as i32;
    let n = n.clamp(1, most);
    Some((n * step_w, n * step_h))
}

pub(in crate::Graphics::Presentation::Dlss) const FFX_OK: u32 = 0;

pub(in crate::Graphics::Presentation::Dlss) const FFX_ERROR: u32 = 1;

pub(in crate::Graphics::Presentation::Dlss) const FFX_UNKNOWN_DESCTYPE: u32 = 2;

pub(in crate::Graphics::Presentation::Dlss) const FFX_PARAMETER: u32 = 6;

pub(in crate::Graphics::Presentation::Dlss) const CREATE_UPSCALE: u64 = 0x0001_0000;

pub(in crate::Graphics::Presentation::Dlss) const DISPATCH_UPSCALE: u64 = 0x0001_0001;

pub(in crate::Graphics::Presentation::Dlss) const QUERY_PHASE_COUNT: u64 = 0x0001_0004;

pub(in crate::Graphics::Presentation::Dlss) const QUERY_JITTER_OFFSET: u64 = 0x0001_0005;

pub(in crate::Graphics::Presentation::Dlss) const QUERY_GPU_MEMORY: u64 = 0x0001_0008;

pub(in crate::Graphics::Presentation::Dlss) const FFX_HDR: u32 = 1 << 0;

pub(in crate::Graphics::Presentation::Dlss) const FFX_DISPLAY_RESOLUTION_MV: u32 = 1 << 1;

pub(in crate::Graphics::Presentation::Dlss) const FFX_MV_JITTERED: u32 = 1 << 2;

pub(in crate::Graphics::Presentation::Dlss) const FFX_DEPTH_INVERTED: u32 = 1 << 3;

pub(in crate::Graphics::Presentation::Dlss) const FFX_AUTO_EXPOSURE: u32 = 1 << 5;

pub(in crate::Graphics::Presentation::Dlss) const NGX_VERSION_API: u32 = 0x15;

pub(in crate::Graphics::Presentation::Dlss) const NGX_ENGINE_CUSTOM: i32 = 0;

pub(in crate::Graphics::Presentation::Dlss) const NGX_FEATURE_SUPER_SAMPLING: i32 = 1;

pub(in crate::Graphics::Presentation::Dlss) const DLSS_IS_HDR: i32 = 1 << 0;

pub(in crate::Graphics::Presentation::Dlss) const DLSS_MV_LOW_RES: i32 = 1 << 1;

pub(in crate::Graphics::Presentation::Dlss) const DLSS_MV_JITTERED: i32 = 1 << 2;

pub(in crate::Graphics::Presentation::Dlss) const DLSS_DEPTH_INVERTED: i32 = 1 << 3;

pub(in crate::Graphics::Presentation::Dlss) const DLSS_AUTO_EXPOSURE: i32 = 1 << 6;

pub const PRESET_AUTO: u32 = 0;

pub const PRESET_E: u32 = 5;

pub const PRESET_F: u32 = 6;

pub const PRESET_J: u32 = 10;

pub const PRESET_K: u32 = 11;

pub const PRESET_L: u32 = 12;

pub const PRESET_M: u32 = 13;

pub(in crate::Graphics::Presentation::Dlss) const DEFAULT_PRESET: u32 = PRESET_M;

pub(in crate::Graphics::Presentation::Dlss) const PCI_VENDOR_NVIDIA: u32 = 0x10DE;

pub(in crate::Graphics::Presentation::Dlss) fn is_turing_rtx20(vendor_id: u32, device_id: u32) -> bool {
    vendor_id == PCI_VENDOR_NVIDIA && matches!(device_id, 0x1E00..=0x1F9F | 0x2180..=0x21FF)
}

pub(in crate::Graphics::Presentation::Dlss) fn is_turing_adapter_name(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    !upper.contains("ADA") && (upper.contains("RTX 20") || upper.contains("GTX 16"))
}

pub(in crate::Graphics::Presentation::Dlss) fn is_ampere_rtx30(vendor_id: u32, device_id: u32) -> bool {
    vendor_id == PCI_VENDOR_NVIDIA && matches!(device_id, 0x2200..=0x223F | 0x2400..=0x25FF)
}

pub(in crate::Graphics::Presentation::Dlss) fn is_ampere_adapter_name(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    !upper.contains("ADA") && upper.contains("RTX 30")
}

pub(in crate::Graphics::Presentation::Dlss) fn is_ampere_cnn_preferred(device_id: u32, adapter_name: Option<&str>) -> bool {
    if let Some(name) = adapter_name {
        let upper = name.to_ascii_uppercase();
        if upper.contains("LAPTOP")
            || upper.contains("MOBILE")
            || upper.contains("MAX-Q")
            || upper.contains("RTX 3050")
            || upper.contains("RTX 3060")
        {
            return true;
        }
    }

    matches!(device_id, 0x249C..=0x24DF | 0x2500..=0x25FF)
}

pub(in crate::Graphics::Presentation::Dlss) fn default_preset_for(
    env_raw: Option<&str>,
    vendor_id: u32,
    device_id: u32,
    adapter_name: Option<&str>,
) -> (u32, &'static str) {
    if let Some(p) = env_raw.and_then(parse_preset) {
        return (
            p,
            "explicit env override",
        );
    }
    let turing_by_id = is_turing_rtx20(vendor_id, device_id);
    let turing_by_name = (vendor_id == 0 || vendor_id == PCI_VENDOR_NVIDIA)
        && adapter_name.is_some_and(is_turing_adapter_name);
    if turing_by_id || turing_by_name {
        return (
            PRESET_E,
            "Turing RTX 20 auto-default CNN preset",
        );
    }
    let ampere_by_id = is_ampere_rtx30(vendor_id, device_id);
    let ampere_by_name = (vendor_id == 0 || vendor_id == PCI_VENDOR_NVIDIA)
        && adapter_name.is_some_and(is_ampere_adapter_name);
    if ampere_by_id || ampere_by_name {
        if is_ampere_cnn_preferred(device_id, adapter_name) {
            return (
                PRESET_E,
                "Ampere RTX 30 Laptop/entry auto-default CNN preset",
            );
        }
        return (
            PRESET_K,
            "Ampere RTX 30 auto-default Transformer Gen 1 preset K",
        );
    }
    (DEFAULT_PRESET, "default Transformer Gen 2 preset")
}

pub(in crate::Graphics::Presentation::Dlss) static ASKED_PRESET: AtomicU32 = AtomicU32::new(u32::MAX);

pub fn ask_preset(preset: Option<u32>) {
    ASKED_PRESET.store(preset.filter(|&p| p <= 15).unwrap_or(u32::MAX), Relaxed);
}

pub fn active_preset() -> u32 {
    match ASKED_PRESET.load(Relaxed) {
        u32::MAX => NGX.get().map_or_else(preset, |ngx| ngx.preset),
        p => p,
    }
}

pub(in crate::Graphics::Presentation::Dlss) fn fast_record() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        env_var(Some(crate::System::LaunchOptions::LaunchOption::DlssFastRecord)).is_some_and(|v| v.trim() == "1")
    })
}

pub(in crate::Graphics::Presentation::Dlss) fn auto_exposure_override() -> Option<bool> {
    static OVERRIDE: OnceLock<Option<bool>> = OnceLock::new();
    *OVERRIDE.get_or_init(|| {
        parse_auto_exposure(
            None::<String>.as_deref(),
        )
    })
}

pub(in crate::Graphics::Presentation::Dlss) fn parse_auto_exposure(val: Option<&str>) -> Option<bool> {
    match val.map(str::trim) {
        Some("0") => Some(false),
        Some("1") => Some(true),
        _ => None,
    }
}

pub(in crate::Graphics::Presentation::Dlss) fn reactive_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        parse_reactive_enabled(None::<String>.as_deref())
    })
}

pub(in crate::Graphics::Presentation::Dlss) fn parse_reactive_enabled(val: Option<&str>) -> bool {
    !val.map(str::trim).is_some_and(|v| {
        v == "0" || v.eq_ignore_ascii_case("off") || v.eq_ignore_ascii_case("false")
    })
}

pub(in crate::Graphics::Presentation::Dlss) fn effective_exposure(auto_exposure: bool, exposure: Option<*mut c_void>) -> *mut c_void {
    if auto_exposure {
        std::ptr::null_mut()
    } else {
        exposure.unwrap_or(std::ptr::null_mut())
    }
}

pub(in crate::Graphics::Presentation::Dlss) fn ffx_legacy_state(state: u32) -> u32 {
    const MAP: [(u32, u32); 9] = [
        (crate::Graphics::Ffx::STATE_UNORDERED_ACCESS, 0x8),
        (crate::Graphics::Ffx::STATE_COMPUTE_READ, 0x40),
        (1 << 3, 0x80),
        (1 << 4, 0x800),
        (1 << 5, 0x400),
        (1 << 6, 0x200),
        (1 << 8, 0x4),
        (1 << 9, 0x10),
        (1 << 0, 0),
    ];
    MAP.iter()
        .filter(|(bit, _)| state & bit != 0)
        .fold(0, |s, (_, legacy)| s | legacy)
}

pub(crate) fn succeeded(result: u32) -> bool {
    result & 0xFFF0_0000 != 0xBAD0_0000
}

pub(in crate::Graphics::Presentation::Dlss) type InitProjectId = unsafe extern "C" fn(
    project: *const u8,
    engine: i32,
    engine_version: *const u8,
    data_path: *const u16,
    device: *mut c_void,
    version: u32,
    info: *const CommonInfo,
) -> u32;

pub(crate) type GetParams = unsafe extern "C" fn(out: *mut *mut Params) -> u32;

pub(crate) type DestroyParams = unsafe extern "C" fn(params: *mut Params) -> u32;

pub(crate) type CreateFeature = unsafe extern "C" fn(
    list: *mut c_void,
    feature: i32,
    params: *mut Params,
    handle: *mut *mut c_void,
) -> u32;

pub(crate) type EvaluateFeature = unsafe extern "C" fn(
    list: *mut c_void,
    handle: *const c_void,
    params: *const Params,
    progress: *const c_void,
) -> u32;

pub(crate) type ReleaseFeature = unsafe extern "C" fn(handle: *mut c_void) -> u32;

pub(in crate::Graphics::Presentation::Dlss) type LogCallback = unsafe extern "C" fn(message: *const u8, level: u32, feature: i32);

#[repr(C)]
pub(in crate::Graphics::Presentation::Dlss) struct CommonInfo {
    pub(in crate::Graphics::Presentation::Dlss) paths: *const *const u16,
    pub(in crate::Graphics::Presentation::Dlss) path_count: u32,
    pub(in crate::Graphics::Presentation::Dlss) internal: *mut c_void,
    pub(in crate::Graphics::Presentation::Dlss) log: Option<LogCallback>,
    pub(in crate::Graphics::Presentation::Dlss) log_level: u32,
    pub(in crate::Graphics::Presentation::Dlss) other_sinks_off: bool,
}

#[repr(C)]
pub(crate) struct Params {
    pub(in crate::Graphics::Presentation::Dlss) vtable: *const usize,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Layout {
    pub(in crate::Graphics::Presentation::Dlss) set_u32: usize,
    pub(in crate::Graphics::Presentation::Dlss) set_i32: usize,
    pub(in crate::Graphics::Presentation::Dlss) set_f32: usize,
    pub(in crate::Graphics::Presentation::Dlss) set_d3d12: usize,
    pub(in crate::Graphics::Presentation::Dlss) set_pointer: usize,
    pub(in crate::Graphics::Presentation::Dlss) get_u32: usize,
    pub(in crate::Graphics::Presentation::Dlss) get_i32: usize,
    pub(in crate::Graphics::Presentation::Dlss) get_f32: usize,
    pub(in crate::Graphics::Presentation::Dlss) name: &'static str,
}

pub(in crate::Graphics::Presentation::Dlss) const LAYOUTS: [Layout; 2] = [
    Layout {
        set_u32: 4,
        set_i32: 3,
        set_f32: 6,
        set_d3d12: 1,
        set_pointer: 0,
        get_u32: 12,
        get_i32: 11,
        get_f32: 14,
        name: "overloads in reverse order",
    },
    Layout {
        set_u32: 3,
        set_i32: 4,
        set_f32: 1,
        set_d3d12: 6,
        set_pointer: 7,
        get_u32: 11,
        get_i32: 12,
        get_f32: 9,
        name: "overloads in declared order",
    },
];

#[derive(Clone, Copy)]
pub(crate) struct Map {
    pub(crate) params: *mut Params,
    pub(crate) layout: Layout,
}
