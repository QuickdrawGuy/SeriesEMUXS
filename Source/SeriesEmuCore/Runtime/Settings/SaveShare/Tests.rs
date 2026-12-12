use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

static SEQ: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "SeriesEmu-save-share-{label}-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn write_file(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[test]
fn normalize_save_entry_handles_xuid_scid_container_and_rejects_bad_paths() {
    let user = default_user();
    let scid = scid_for_title(DEFAULT_TITLE_ID);
    let want = PathBuf::from(format!("saves/{user}/{scid}/Player~333dc56ddffd8ea0/v4/0"));

    assert_eq!(
        normalize_save_entry(&format!("saves/{user}/{scid}/Player~333dc56ddffd8ea0/v4/0")),
        Some(want.clone())
    );
    assert_eq!(
        normalize_save_entry(&format!(
            "backup-wrap\\Saves\\0009000000000ABC\\{scid}\\Player~333dc56ddffd8ea0\\v4\\0"
        )),
        Some(want.clone())
    );

    assert_eq!(
        normalize_save_entry(&format!("{user}/{scid}/Player~333dc56ddffd8ea0/v4/0")),
        Some(want.clone())
    );
    assert_eq!(
        normalize_save_entry(&format!(
            "0009000000000ABC/{scid}/Player~333dc56ddffd8ea0/v4/0"
        )),
        Some(want.clone())
    );
    assert_eq!(
        normalize_save_entry(&format!("{scid}/Player~333dc56ddffd8ea0/v4/0")),
        Some(want.clone())
    );
    assert_eq!(
        normalize_save_entry("Player~333dc56ddffd8ea0/v4/0"),
        Some(want.clone())
    );
    assert_eq!(
        normalize_save_entry("wrapped/Player~333dc56ddffd8ea0/v4/0"),
        Some(want)
    );

    assert_eq!(
        normalize_save_entry("outer/STORAGE/settings/a"),
        Some(PathBuf::from("storage/settings/a"))
    );

    assert_eq!(
        normalize_save_entry(&format!(
            "saves/{user}/{scid}/SettingsProfileSettings~0b4e25fca06268d0/v1/0"
        )),
        None
    );
    assert_eq!(normalize_save_entry("saves/../../evil.dll"), None);
    assert_eq!(normalize_save_entry("saves/C:/evil"), None);
    assert_eq!(normalize_save_entry("saves"), None);
    assert_eq!(
        normalize_save_entry(
            "00000000-0000-0000-0000-000012345678/Player~333dc56ddffd8ea0/v1/0"
        ),
        None
    );
    assert_eq!(normalize_save_entry("readme.txt"), None);
}

#[test]
fn apply_pending_import_swaps_saves_preserves_settings_and_backs_up() {
    let root = TempDir::new("apply");
    let data_dir = root.path();
    let title_id = DEFAULT_TITLE_ID;
    let title_dir = data_dir.join(title_id);
    let user = default_user();
    let scid = scid_for_title(title_id);

    assert_eq!(apply_pending_import(data_dir, title_id), Ok(None));

    let live_slot = title_dir
        .join("saves")
        .join(&user)
        .join(&scid)
        .join("Player~333dc56ddffd8ea0/v10/0");
    let live_old_slot = title_dir
        .join("saves")
        .join(&user)
        .join(&scid)
        .join("SARC0000~f3a9b4e1a0576c96/v1/0");
    let live_settings = title_dir
        .join("saves")
        .join(&user)
        .join(&scid)
        .join("SettingsProfileSettings~0b4e25fca06268d0/v3/0");
    write_file(&live_slot, "old progress");
    write_file(&live_old_slot, "old extra slot");
    write_file(&live_settings, "my display and audio settings");

    let pending_slot = title_dir
        .join(PENDING)
        .join("saves")
        .join(&user)
        .join(&scid)
        .join("Player~333dc56ddffd8ea0/v4/0");
    let pending_settings = title_dir
        .join(PENDING)
        .join("saves")
        .join(&user)
        .join(&scid)
        .join("SettingsProfileSettings~0b4e25fca06268d0/v1/0");
    write_file(&pending_slot, "imported progress");
    write_file(&pending_settings, "foreign settings must be ignored");

    let msg = apply_pending_import(data_dir, title_id)
        .unwrap()
        .expect("expected pending import to be applied");
    assert!(msg.contains("saves"), "unexpected message: {msg}");

    assert_eq!(
        std::fs::read_to_string(
            title_dir
                .join("saves")
                .join(&user)
                .join(&scid)
                .join("Player~333dc56ddffd8ea0/v4/0")
        )
        .unwrap(),
        "imported progress"
    );
    assert!(!live_slot.exists(), "old version should not linger");
    assert!(
        !live_old_slot.exists(),
        "old save container should be replaced"
    );
    assert_eq!(
        std::fs::read_to_string(&live_settings).unwrap(),
        "my display and audio settings"
    );
    assert!(
        !title_dir.join(PENDING).exists(),
        "import-pending should be removed after applying"
    );

    let backups: Vec<PathBuf> = std::fs::read_dir(title_dir.join(BACKUPS))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "zip"))
        .collect();
    assert_eq!(backups.len(), 1, "expected 1 backup zip: {backups:?}");
    let backup_bytes = std::fs::read(&backups[0]).unwrap();
    let backup_entries = read_zip_bytes(&backup_bytes).unwrap();
    assert!(
        backup_entries
            .iter()
            .any(|(k, v)| k.ends_with("Player~333dc56ddffd8ea0/v10/0")
                && v == b"old progress"),
        "backup should contain replaced progress"
    );
    assert!(
        !backup_entries
            .iter()
            .any(|(k, _)| k.contains(SETTINGS_PREFIX)),
        "backup should not include SettingsProfileSettings"
    );

    assert_eq!(apply_pending_import(data_dir, title_id), Ok(None));
}
