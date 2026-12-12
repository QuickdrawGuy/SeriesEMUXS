//! One-time copy of the previous application folder's files into the
//! SeriesEmu layout (`sys::AppPaths`).
//!
//! The old folder is only read: files are copied, never moved or deleted.
//! Saves come from `data\<title id>\` (without settings.ini, which no longer
//! exists); launcher and controller config go to `config\`. Every copied file
//! is checked against its source (size and BLAKE3 hash). Any failure is an
//! error, so the caller stops instead of starting with empty saves.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::System::AppPaths;

/// The previous application folder under `%LOCALAPPDATA%`; read once, here.
const LEGACY_DIR_NAME: &str = "dmtr-emulator";

/// Header of Xbox icon backups written before the rename; still accepted.
pub const LEGACY_ICON_MAGIC: &[u8; 8] = b"DMTRICO1";

/// Written into `config\` when the migration is done (or was not needed).
const DONE_MARKER: &str = "Migrated.txt";

/// Old config file name -> new name in `config\`.
const CONFIG_FILES: &[(&str, &str)] = &[
    ("launcher.toml", "launcher.toml"),
    ("controls.txt", "controls.txt"),
    ("bindings.ini", "bindings.ini"),
    ("dmtr.toml", "Options.toml"),
    ("dmtr-xbox-icons.bak", "XboxIcons.bak"),
];

/// What a finished migration did.
pub struct MigrationReport
{
    pub copiedFiles: usize,
    pub legacyDir: PathBuf,
}

/// Runs the migration if it has not run yet. `Ok(None)`: nothing to do.
pub fn Run() -> Result<Option<MigrationReport>>
{
    let (Some(local), Some(configDir), Some(savesDir)) =
        (AppPaths::LocalAppData(), AppPaths::ConfigDir(), AppPaths::SavesDir())
    else
    {
        return Ok(None);
    };
    let legacyDir = local.join(LEGACY_DIR_NAME);
    let marker = configDir.join(DONE_MARKER);
    if marker.is_file() || !legacyDir.is_dir()
    {
        return Ok(None);
    }
    std::fs::create_dir_all(&configDir).with_context(|| format!("creating {}", configDir.display()))?;
    std::fs::create_dir_all(&savesDir).with_context(|| format!("creating {}", savesDir.display()))?;
    if configDir.join("launcher.toml").is_file() || HasEntries(&savesDir)
    {
        // SeriesEmu was already used: keep what is there.
        WriteMarker(&marker, "already in use, nothing copied")?;
        return Ok(None);
    }

    let mut copied: Vec<(PathBuf, PathBuf)> = Vec::new();
    for (oldName, newName) in CONFIG_FILES
    {
        let source = legacyDir.join(oldName);
        if source.is_file()
        {
            let target = configDir.join(newName);
            CopyFile(&source, &target)?;
            copied.push((source, target));
        }
    }
    let legacySaves = legacyDir.join("data");
    if legacySaves.is_dir()
    {
        CopyTree(&legacySaves, &savesDir, &mut copied)?;
    }
    for (source, target) in &copied
    {
        Verify(source, target)?;
    }
    WriteMarker(&marker, &format!("{} files copied from {}", copied.len(), legacyDir.display()))?;
    Ok(Some(MigrationReport { copiedFiles: copied.len(), legacyDir }))
}

fn HasEntries(dir: &Path) -> bool
{
    std::fs::read_dir(dir).is_ok_and(|mut entries| entries.next().is_some())
}

fn WriteMarker(marker: &Path, text: &str) -> Result<()>
{
    std::fs::write(marker, format!("{text}\n")).with_context(|| format!("writing {}", marker.display()))
}

fn CopyFile(source: &Path, target: &Path) -> Result<()>
{
    if let Some(parent) = target.parent()
    {
        std::fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    }
    std::fs::copy(source, target)
        .with_context(|| format!("copying {} to {}", source.display(), target.display()))?;
    Ok(())
}

/// Copies `from` into `to` recursively, leaving out every settings.ini.
fn CopyTree(from: &Path, to: &Path, copied: &mut Vec<(PathBuf, PathBuf)>) -> Result<()>
{
    std::fs::create_dir_all(to).with_context(|| format!("creating {}", to.display()))?;
    let entries = std::fs::read_dir(from).with_context(|| format!("reading {}", from.display()))?;
    for entry in entries
    {
        let entry = entry.with_context(|| format!("reading {}", from.display()))?;
        let source = entry.path();
        let target = to.join(entry.file_name());
        let kind = entry.file_type().with_context(|| format!("reading {}", source.display()))?;
        if kind.is_dir()
        {
            CopyTree(&source, &target, copied)?;
        }
        else if kind.is_file()
        {
            if entry.file_name().to_string_lossy().eq_ignore_ascii_case("settings.ini")
            {
                continue;
            }
            CopyFile(&source, &target)?;
            copied.push((source, target));
        }
    }
    Ok(())
}

fn Verify(source: &Path, target: &Path) -> Result<()>
{
    if HashFile(source)? != HashFile(target)?
    {
        bail!("{} does not match its source {} after copying", target.display(), source.display());
    }
    Ok(())
}

/// Size and BLAKE3 hash of a file, read in a stream (saves can be large).
fn HashFile(path: &Path) -> Result<(u64, blake3::Hash)>
{
    let mut file = std::fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let mut hasher = blake3::Hasher::new();
    hasher.update_reader(&mut file).with_context(|| format!("reading {}", path.display()))?;
    let size = file.metadata().with_context(|| format!("reading {}", path.display()))?.len();
    Ok((size, hasher.finalize()))
}
