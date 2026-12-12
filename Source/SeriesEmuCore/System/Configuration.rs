//! The folders a run uses: `cache\`, `saves\` and `crash\` under
//! `%LOCALAPPDATA%\SeriesEmu`, and the game's folder from the launcher.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::System::LaunchOptions::{self, LaunchOption};
use crate::System::Policy::{ensure_outside_repo, is_within};

#[derive(Debug, Default, Clone)]
pub struct Config
{
    pub game_dir: Option<PathBuf>,

    pub cache_dir: PathBuf,

    pub data_dir: PathBuf,

    pub logs_dir: PathBuf,
}

impl Config
{
    pub fn load() -> Result<Self>
    {
        let root = crate::System::AppPaths::Root().context("LOCALAPPDATA is not set; SeriesEmu keeps its files there")?;
        let cache_dir = root.join("cache");
        let data_dir = root.join("saves");
        let logs_dir = root.join("crash");
        if is_within(&data_dir, &cache_dir)?
        {
            anyhow::bail!(
                "data_dir ({}) must not be the cache_dir ({}) or inside it: the cache may be deleted at any time",
                data_dir.display(),
                cache_dir.display()
            );
        }
        let game_dir = LaunchOptions::Get(LaunchOption::GameDir).filter(|v| !v.is_empty()).map(PathBuf::from);
        Ok(Config { game_dir, cache_dir, data_dir, logs_dir })
    }

    pub fn cache_subdir(&self, sub: &str) -> Result<PathBuf>
    {
        subdir(&self.cache_dir, sub)
    }

    pub fn data_subdir(&self, sub: &str) -> Result<PathBuf>
    {
        subdir(&self.data_dir, sub)
    }
}

fn subdir(root: &Path, sub: &str) -> Result<PathBuf>
{
    let dir = root.join(sub);
    ensure_outside_repo(&dir)?;
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    Ok(dir)
}
