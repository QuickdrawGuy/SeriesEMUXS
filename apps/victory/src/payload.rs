use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Cursor, Read, Write},
    path::Path,
};

#[cfg(windows)]
mod bundled {
    include!(concat!(env!("OUT_DIR"), "/payload.rs"));
}

#[cfg(windows)]
pub fn install(root: &Path) -> Result<std::path::PathBuf> {
    install_files(
        root,
        bundled::ENGINE,
        bundled::ENGINE_SHA256,
        bundled::COMPANIONS,
    )?;
    Ok(root.join("SeriesEmu.exe"))
}

pub fn install_files(root: &Path, engine: &[u8], engine_sha: &str, archive: &[u8]) -> Result<()> {
    if format!("{:x}", Sha256::digest(engine)) != engine_sha {
        bail!("embedded SeriesEmu checksum mismatch");
    }
    let mut zip = zip::ZipArchive::new(Cursor::new(archive))
        .context("cannot open the pinned SeriesEmu companion bundle")?;
    let mut has_d3d12 = false;
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index)?;
        if entry.is_dir() {
            continue;
        }
        let enclosed = entry
            .enclosed_name()
            .context("unsafe path in SeriesEmu companion bundle")?;
        let relative = enclosed
            .strip_prefix("release")
            .context("unexpected SeriesEmu bundle layout")?;
        if relative == Path::new("SeriesEmu.exe") {
            continue;
        }
        if !["D3D12", "nvidia-sdk", "amd-sdk", "config"]
            .iter()
            .any(|name| relative.starts_with(name))
        {
            bail!(
                "unexpected file in SeriesEmu companion bundle: {}",
                relative.display()
            );
        }
        if relative == Path::new("D3D12/D3D12Core.dll") {
            has_d3d12 = true;
        }
        let destination = root.join(relative);
        // Preserve any SDK versions or overlay settings the user put beside
        // SeriesEmu, just as its standalone distribution does.
        if destination.is_file() {
            continue;
        }
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes)?;
        replace_file(&destination, &bytes)
            .with_context(|| format!("installing {}", destination.display()))?;
    }
    if !has_d3d12 {
        bail!("SeriesEmu companion bundle has no D3D12Core.dll");
    }
    let path = root.join("SeriesEmu.exe");
    let current = fs::read(&path)
        .ok()
        .map(|bytes| format!("{:x}", Sha256::digest(bytes)));
    if current.as_deref() != Some(engine_sha) {
        replace_file(&path, engine)
            .context("cannot update SeriesEmu.exe; close any SeriesEmu processes first")?;
    }
    Ok(())
}

pub fn replace_file(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().context("file has no parent folder")?;
    fs::create_dir_all(parent)?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos();
    let temp = parent.join(format!(".seriesemuxs-{}-{stamp}.tmp", std::process::id()));
    let result = (|| -> Result<()> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt;
            use windows_sys::Win32::Storage::FileSystem::{
                MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
            };
            let from: Vec<_> = temp.as_os_str().encode_wide().chain(Some(0)).collect();
            let to: Vec<_> = path.as_os_str().encode_wide().chain(Some(0)).collect();
            if unsafe {
                MoveFileExW(
                    from.as_ptr(),
                    to.as_ptr(),
                    MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
                )
            } == 0
            {
                return Err(std::io::Error::last_os_error())
                    .context("cannot atomically replace the file");
            }
        }
        #[cfg(not(windows))]
        fs::rename(&temp, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restores_missing_companions_without_replacing_user_settings_or_sdks() {
        let root = std::env::temp_dir().join(format!(
            "SeriesEMUXS bundle {} {}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in [
            ("release/SeriesEmu.exe", b"DO NOT RUN".as_slice()),
            ("release/D3D12/D3D12Core.dll", b"runtime"),
            ("release/config/SeriesEmu.toml", b"default overlay"),
            ("release/nvidia-sdk/nvngx_dlss.dll", b"default sdk"),
        ] {
            out.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            out.write_all(bytes).unwrap();
        }
        let zip = out.finish().unwrap().into_inner();
        let engine = b"source-built exe";
        let hash = format!("{:x}", Sha256::digest(engine));
        install_files(&root, engine, &hash, &zip).unwrap();
        assert_eq!(fs::read(root.join("SeriesEmu.exe")).unwrap(), engine);
        fs::write(root.join("config/SeriesEmu.toml"), b"user overlay").unwrap();
        fs::write(root.join("nvidia-sdk/nvngx_dlss.dll"), b"user sdk").unwrap();
        fs::remove_file(root.join("D3D12/D3D12Core.dll")).unwrap();
        install_files(&root, engine, &hash, &zip).unwrap();
        assert_eq!(
            fs::read(root.join("config/SeriesEmu.toml")).unwrap(),
            b"user overlay"
        );
        assert_eq!(
            fs::read(root.join("nvidia-sdk/nvngx_dlss.dll")).unwrap(),
            b"user sdk"
        );
        assert_eq!(
            fs::read(root.join("D3D12/D3D12Core.dll")).unwrap(),
            b"runtime"
        );
        fs::remove_dir_all(root).unwrap();
    }
}
