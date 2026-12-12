use super::*;

pub(in crate::Runtime::Settings::SaveShare) fn unique_backup_path(backups_dir: &Path, stamp: &str) -> PathBuf {
    let base = format!("saves-backup-{stamp}");
    let first = backups_dir.join(format!("{base}.zip"));
    if !first.exists() {
        return first;
    }
    for n in 1..1000u32 {
        let cand = backups_dir.join(format!("{base}-{n}.zip"));
        if !cand.exists() {
            return cand;
        }
    }
    backups_dir.join(format!("{base}-{}.zip", std::process::id()))
}

pub fn backup_saves_zip(title_dir: &Path, backups_dir: &Path) -> io::Result<Option<PathBuf>> {
    let saves_dir = title_dir.join(NEEDED);
    if !saves_dir.is_dir() {
        return Ok(None);
    }
    let mut entries = Vec::new();
    collect_files(&saves_dir, Path::new(NEEDED), &mut entries)?;
    if entries.is_empty() {
        return Ok(None);
    }
    let compact_stamp = stamp().replace(' ', "_");
    let dest = unique_backup_path(backups_dir, &compact_stamp);
    write_zip(&dest, &entries)?;
    Ok(Some(dest))
}

pub fn apply_staged_dir(
    title_dir: &Path,
    staged_dir: &Path,
    backups_dir: Option<&Path>,
    keep_existing_settings: bool,
) -> Result<Option<AppliedImport>, String> {
    if !staged_dir.join(NEEDED).is_dir() {
        return Ok(None);
    }
    std::fs::create_dir_all(title_dir)
        .map_err(|e| format!("create title data dir {}: {e}", title_dir.display()))?;

    let parts: Vec<&str> = PARTS
        .into_iter()
        .filter(|&part| part == NEEDED || staged_dir.join(part).is_dir())
        .collect();
    let work = WorkDir::new_in(title_dir, ".import-apply-")
        .map_err(|e| format!("create apply work dir: {e}"))?;
    let prepared = work.path().join("prepared");
    let previous = work.path().join("previous");
    std::fs::create_dir(&prepared).map_err(|e| format!("create prepared dir: {e}"))?;
    std::fs::create_dir(&previous).map_err(|e| format!("create previous dir: {e}"))?;

    let mut originals: Vec<&str> = Vec::with_capacity(parts.len());
    for &part in &parts {
        let old = title_dir.join(part);
        let next = prepared.join(part);
        copy_dir(&staged_dir.join(part), &next, false)
            .map_err(|e| format!("prepare {part}: {e}"))?;
        match std::fs::metadata(&old) {
            Ok(meta) if meta.is_dir() => {
                if keep_existing_settings {
                    keep_settings(&old, &next)
                        .map_err(|e| format!("preserve settings in {part}: {e}"))?;
                }
                originals.push(part);
            }
            Ok(_) => {
                return Err(format!("{}: expected a save directory", old.display()));
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("inspect {}: {e}", old.display())),
        }
    }

    let backup = if let Some(bdir) = backups_dir {
        backup_saves_zip(title_dir, bdir).map_err(|e| format!("backup existing saves: {e}"))?
    } else {
        None
    };

    let mut moves: Vec<(PathBuf, PathBuf)> = Vec::with_capacity(2 * parts.len() + 1);
    let mut move_path = |from: PathBuf, to: PathBuf| -> io::Result<()> {
        std::fs::rename(&from, &to)?;
        moves.push((from, to));
        Ok(())
    };
    let applied = (|| -> io::Result<()> {
        for &part in &originals {
            move_path(title_dir.join(part), previous.join(part))?;
        }
        for &part in &parts {
            move_path(prepared.join(part), title_dir.join(part))?;
        }
        move_path(staged_dir.to_path_buf(), work.path().join("queued"))?;
        Ok(())
    })();

    if let Err(err) = applied {
        let mut restore_err = None;
        for (from, to) in moves.into_iter().rev() {
            if let Err(re) = std::fs::rename(&to, &from) {
                let _ = restore_err.get_or_insert(re);
            }
        }
        if let Some(re) = restore_err {
            let recovery = work.into_kept_path();
            return Err(format!(
                "could not apply save import ({err}); rollback failed ({re}); recovery files are at {}",
                recovery.display()
            ));
        }
        return Err(format!("could not apply save import ({err})"));
    }

    Ok(Some(AppliedImport {
        backup,
        parts: parts.into_iter().map(str::to_owned).collect(),
    }))
}

pub fn apply_pending_import(data_dir: &Path, title_id: &str) -> Result<Option<String>, String> {
    let title_dir = data_dir.join(title_id);
    let pending = title_dir.join(PENDING);
    let backups_dir = title_dir.join(BACKUPS);
    let Some(applied) = apply_staged_dir(&title_dir, &pending, Some(&backups_dir), true)?
    else {
        return Ok(None);
    };
    let parts_list = applied.parts.join(", ");
    let msg = match applied.backup {
        Some(backup) => format!(
            "applied pending save import ({parts_list}); previous saves backed up to {}",
            backup.display()
        ),
        None => format!("applied pending save import ({parts_list})"),
    };
    Ok(Some(msg))
}

pub(crate) fn export_save() -> Result<String, String> {
    let data = data_dir().ok_or_else(|| "save data folder unavailable".to_owned())?;
    let share = share_dir().ok_or_else(|| "Saves folder unavailable".to_owned())?;
    let mut entries = Vec::new();
    for part in PARTS {
        let dir = data.join(part);
        if dir.is_dir() {
            collect_files(&dir, Path::new(part), &mut entries)
                .map_err(|e| format!("read {part} failed: {e}"))?;
        }
    }
    if entries.is_empty() {
        return Err("no save files found yet".to_owned());
    }
    let file_name = format!("SeriesEmu Save {}.zip", stamp());
    let dest = share.join(&file_name);
    write_zip(&dest, &entries).map_err(|e| format!("write zip failed: {e}"))?;
    println!(
        "save_share     exported {} files -> {}",
        entries.len(),
        dest.display()
    );
    Ok(file_name)
}

pub(crate) fn list_imports() -> Vec<String> {
    let Some(share) = share_dir() else {
        return Vec::new();
    };
    let Ok(rd) = std::fs::read_dir(&share) else {
        return Vec::new();
    };
    let mut items: Vec<(SystemTime, String)> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_str()?.to_owned();
            let p = e.path();
            let is_zip = p.is_file()
                && p.extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"));
            if !is_zip && !p.is_dir() {
                return None;
            }
            let mtime = e
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(UNIX_EPOCH);
            Some((mtime, name))
        })
        .collect();
    items.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    items.into_iter().map(|(_, n)| n).collect()
}

pub(crate) fn stage_import(name: &str) -> Result<String, String> {
    let data = data_dir().ok_or_else(|| "save data folder unavailable".to_owned())?;
    let share = share_dir().ok_or_else(|| "Saves folder unavailable".to_owned())?;
    let src = share.join(name);
    if !src.exists() {
        return Err(format!("{name} not found in Saves"));
    }

    let raw_entries: Vec<(String, Vec<u8>)> = if src.is_file() {
        let bytes = std::fs::read(&src).map_err(|e| format!("read zip failed: {e}"))?;
        read_zip(&bytes).map_err(|e| format!("invalid zip: {e}"))?
    } else {
        let mut out = Vec::new();
        collect_files(&src, Path::new(""), &mut out)
            .map_err(|e| format!("read folder failed: {e}"))?;
        out
    };

    let title_id = current_title_id();
    let normalized: Vec<(PathBuf, Vec<u8>)> = raw_entries
        .into_iter()
        .filter_map(|(k, v)| normalize_save_entry_for_title(&k, &title_id).map(|p| (p, v)))
        .collect();
    let has_saves = normalized.iter().any(|(p, _)| {
        p.components()
            .next()
            .and_then(|c| c.as_os_str().to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case(NEEDED))
    });
    if !has_saves {
        return Err("archive contains no saves/ folder".to_owned());
    }

    let mut backup_entries = Vec::new();
    for part in PARTS {
        let dir = data.join(part);
        if dir.is_dir() {
            let _ = collect_files(&dir, Path::new(part), &mut backup_entries);
        }
    }
    if !backup_entries.is_empty() {
        let backup_path = share.join(format!("backup before import {}.zip", stamp()));
        let _ = write_zip(&backup_path, &backup_entries);
    }

    let pending = data.join(PENDING);
    if pending.exists() {
        let _ = std::fs::remove_dir_all(&pending);
    }
    std::fs::create_dir_all(&pending).map_err(|e| format!("create import-pending: {e}"))?;
    for (rel, bytes) in &normalized {
        let dst = pending.join(rel);
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("mkdir failed: {e}"))?;
        }
        std::fs::write(&dst, bytes).map_err(|e| format!("write failed: {e}"))?;
    }
    println!(
        "save_share     staged {} files from {} into {}",
        normalized.len(),
        name,
        pending.display()
    );
    Ok(format!(
        "Staged {name} ({} files) — applies on next start",
        normalized.len()
    ))
}
