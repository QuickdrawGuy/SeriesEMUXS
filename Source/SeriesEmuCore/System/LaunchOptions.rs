//! The launcher's choices for this run. The launcher fills them in before the
//! game starts; nothing else sets them, and nothing is read from the
//! environment except `LOCALAPPDATA` (see `System::AppPaths`).

use std::collections::HashMap;
use std::ffi::OsString;
use std::sync::RwLock;

/// One launcher setting.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum LaunchOption
{
    GameDir,
    DlssPath,
    DisplayMode,
    Resolution,
    Upscaler,
    UpscalerScale,
    DlssPreset,
    DlssFastRecord,
    FsrUpscaler,
    AmdSdkDir,
    FrameGenerator,
    FrameGeneration,
    FrameGenOn,
    FrameGenMultiplier,
    FrameGenNo8GbCap,
    HardwareRayTracing,
    WindowsBarMb,
    RtPositionsMb,
    MouseSensitivity,
    /// Frames drawn per second at most: 30 or 60, or 0 for no cap.
    FpsCap,
    /// NVIDIA Reflex: "1" on (the default), "0" off. Frame generation keeps it on.
    Reflex,
    /// Sharpening of the upscaled picture, 0 (off) to 1.
    Sharpening,
    /// Toggleable Debug & Diagnostics Mode: "1" on, "0" off (default).
    DebugMode,
    /// Optional D3D12 GPU-Based Validation (Slow): "1" on, "0" off (default).
    GpuBasedValidation,
}

static TABLE: RwLock<Option<HashMap<LaunchOption, String>>> = RwLock::new(None);

/// Sets one launcher setting; a later value replaces the earlier one.
pub fn Set(option: LaunchOption, value: &str)
{
    let mut table = TABLE.write().unwrap_or_else(|e| e.into_inner());
    table.get_or_insert_with(HashMap::new).insert(option, value.to_owned());
}

/// The launcher setting, when the launcher gave one.
pub fn Get(option: LaunchOption) -> Option<String>
{
    let table = TABLE.read().unwrap_or_else(|e| e.into_inner());
    table.as_ref().and_then(|t| t.get(&option).cloned())
}

/// The launcher setting in the shape `std::env::var` gives.
pub fn Var(option: LaunchOption) -> Result<String, std::env::VarError>
{
    Get(option).ok_or(std::env::VarError::NotPresent)
}

/// The launcher setting in the shape `std::env::var_os` gives.
pub fn VarOs(option: LaunchOption) -> Option<OsString>
{
    Get(option).map(OsString::from)
}

/// `LOCALAPPDATA`, the one value read from the real environment.
pub fn LocalAppData() -> Option<OsString>
{
    std::env::var_os("LOCALAPPDATA")
}

/// Snapshot of all configured launch options for diagnostics.
pub fn Snapshot() -> Vec<(String, String)>
{
    let table = TABLE.read().unwrap_or_else(|e| e.into_inner());
    let mut rows: Vec<(String, String)> = table
        .as_ref()
        .map(|t| t.iter().map(|(k, v)| (format!("{k:?}"), v.clone())).collect())
        .unwrap_or_default();
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    rows
}
