//! Where SeriesEmu keeps its files: `%LOCALAPPDATA%\SeriesEmu`.
//!
//! ```text
//! SeriesEmu\
//!   config\   launcher settings (incl. graphics profile), controller/input bindings
//!   cache\    shaders\, pipelines\, storage\, images\ (safe to delete)
//!   saves\    <title id>\ (title storage and temp)
//!   crash\    crash reports
//! ```

use std::path::PathBuf;

/// Folder name under `%LOCALAPPDATA%`.
pub const APP_DIR_NAME: &str = "SeriesEmu";

/// `%LOCALAPPDATA%` (the one environment value SeriesEmu reads).
pub fn LocalAppData() -> Option<PathBuf>
{
    std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// `%LOCALAPPDATA%\SeriesEmu`.
pub fn Root() -> Option<PathBuf>
{
    LocalAppData().map(|local| local.join(APP_DIR_NAME))
}

/// `config\`: launcher settings and controller/input bindings.
pub fn ConfigDir() -> Option<PathBuf>
{
    Root().map(|root| root.join("config"))
}

/// `cache\`: shader, pipeline, storage and image caches.
pub fn CacheDir() -> Option<PathBuf>
{
    Root().map(|root| root.join("cache"))
}

/// `saves\`: one folder per title id.
pub fn SavesDir() -> Option<PathBuf>
{
    Root().map(|root| root.join("saves"))
}

/// `crash\`: crash reports.
pub fn CrashDir() -> Option<PathBuf>
{
    Root().map(|root| root.join("crash"))
}

/// `logs\`: debug & diagnostics session folders.
pub fn LogsDir() -> Option<PathBuf>
{
    Root().map(|root| root.join("logs"))
}

/// A file in `config\`.
pub fn ConfigFile(name: &str) -> Option<PathBuf>
{
    ConfigDir().map(|dir| dir.join(name))
}
