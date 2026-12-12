use super::*;

fn temp_save_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "SeriesEmu-xgamesave-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn corrupt_newest_manifest_falls_back_to_valid_older_version() {
    let root = temp_save_dir("recover");
    let dir = container_dir(&root, "slot0");
    std::fs::create_dir_all(&dir).unwrap();

    commit(&dir, 0, "slot0", "Slot 0", &[("save", Source::Data(b"v0"))]).unwrap();
    commit(
        &dir,
        1,
        "slot0",
        "Slot 0",
        &[("save", Source::Data(b"v1-good"))],
    )
    .unwrap();
    commit(
        &dir,
        2,
        "slot0",
        "Slot 0",
        &[("save", Source::Data(b"v2-partial"))],
    )
    .unwrap();

    std::fs::write(dir.join("v2").join(MANIFEST), b"\xFF\xFF\xFF").unwrap();

    let recovered = current(&dir)
        .expect("current must recover v1")
        .expect("v1 must exist");
    assert_eq!(recovered.number, 1);
    assert_eq!(recovered.highest, 2);
    assert_eq!(recovered.dir, dir.join("v1"));
    assert_eq!(std::fs::read(recovered.blob(0)).unwrap(), b"v1-good");

    assert!(!dir.join("v0").exists());
    assert!(dir.join("v1").is_dir());
    assert!(dir.join("v2").is_dir());

    let update = Update {
        name: "slot0".into(),
        dir: dir.clone(),
        display: Some("Slot 0".into()),
        changes: vec![("save".into(), Some(b"v3-fresh".to_vec()))],
    };
    assert_eq!(update.submit(), S_OK);
    assert!(dir.join("v3").is_dir());

    let latest = current(&dir).unwrap().unwrap();
    assert_eq!(latest.number, 3);
    assert_eq!(latest.highest, 3);
    assert_eq!(std::fs::read(latest.blob(0)).unwrap(), b"v3-fresh");
    assert!(!dir.join("v2").exists());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn all_corrupt_manifests_leave_directories_untouched() {
    let root = temp_save_dir("all-corrupt");
    let dir = container_dir(&root, "slot1");
    std::fs::create_dir_all(&dir).unwrap();

    commit(&dir, 1, "slot1", "Slot 1", &[("save", Source::Data(b"v1"))]).unwrap();
    commit(&dir, 2, "slot1", "Slot 1", &[("save", Source::Data(b"v2"))]).unwrap();
    std::fs::write(dir.join("v1").join(MANIFEST), b"bad").unwrap();
    std::fs::write(dir.join("v2").join(MANIFEST), b"bad").unwrap();

    assert!(current(&dir).is_err());
    assert!(dir.join("v1").is_dir());
    assert!(dir.join("v2").is_dir());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn missing_blob_file_rejected_and_falls_back_to_older_version() {
    let root = temp_save_dir("missing-blob");
    let dir = container_dir(&root, "slot-blob");
    std::fs::create_dir_all(&dir).unwrap();

    commit(
        &dir,
        1,
        "slot-blob",
        "Slot Blob",
        &[("a", Source::Data(b"v1-a")), ("b", Source::Data(b"v1-b"))],
    )
    .unwrap();
    commit(
        &dir,
        2,
        "slot-blob",
        "Slot Blob",
        &[("a", Source::Data(b"v2-a")), ("b", Source::Data(b"v2-b"))],
    )
    .unwrap();

    std::fs::remove_file(dir.join("v2").join("1")).unwrap();

    let recovered = current(&dir)
        .expect("current must fall back to v1")
        .expect("v1 must exist");
    assert_eq!(recovered.number, 1);
    assert_eq!(recovered.highest, 2);
    assert_eq!(std::fs::read(recovered.blob(0)).unwrap(), b"v1-a");
    assert_eq!(std::fs::read(recovered.blob(1)).unwrap(), b"v1-b");

    std::fs::remove_file(dir.join("v1").join("0")).unwrap();
    std::fs::create_dir(dir.join("v1").join("0")).unwrap();
    match current(&dir) {
        Err(e) => assert_eq!(e.kind(), std::io::ErrorKind::InvalidData),
        Ok(_) => panic!("expected InvalidData when every version has missing/non-file blobs"),
    }

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn all_corrupt_slot_cleanly_overwritten_via_submit() {
    let root = temp_save_dir("submit-recover");
    let dir = container_dir(&root, "slot-broken");
    std::fs::create_dir_all(&dir).unwrap();

    commit(
        &dir,
        1,
        "slot-broken",
        "Broken",
        &[("save", Source::Data(b"v1"))],
    )
    .unwrap();
    commit(
        &dir,
        2,
        "slot-broken",
        "Broken",
        &[("save", Source::Data(b"v2"))],
    )
    .unwrap();
    std::fs::write(dir.join("v1").join(MANIFEST), b"corrupt").unwrap();
    std::fs::remove_file(dir.join("v2").join(MANIFEST)).unwrap();

    match current(&dir) {
        Err(e) => assert_eq!(e.kind(), std::io::ErrorKind::InvalidData),
        Ok(_) => panic!("expected InvalidData for all-corrupt slot"),
    }

    let update = Update {
        name: "slot-broken".into(),
        dir: dir.clone(),
        display: Some("Recovered".into()),
        changes: vec![("save".into(), Some(b"v3-recovered".to_vec()))],
    };
    assert_eq!(update.submit(), S_OK);
    assert!(dir.join("v3").is_dir());

    let latest = current(&dir).unwrap().unwrap();
    assert_eq!(latest.number, 3);
    assert_eq!(latest.highest, 3);
    assert_eq!(latest.display, "Recovered");
    assert_eq!(std::fs::read(latest.blob(0)).unwrap(), b"v3-recovered");
    assert!(!dir.join("v1").exists());
    assert!(!dir.join("v2").exists());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn non_canonical_leading_zero_version_names_ignored() {
    assert_eq!(version_number("v0"), Some(0));
    assert_eq!(version_number("v1"), Some(1));
    assert_eq!(version_number("v10"), Some(10));
    assert_eq!(version_number("v00"), None);
    assert_eq!(version_number("v09"), None);
    assert_eq!(version_number("v+1"), None);
    assert_eq!(version_number("v"), None);
    assert_eq!(version_number("V1"), None);

    let root = temp_save_dir("leading-zero");
    let dir = container_dir(&root, "slot-lz");
    std::fs::create_dir_all(&dir).unwrap();

    commit(
        &dir,
        1,
        "slot-lz",
        "Slot LZ",
        &[("save", Source::Data(b"v1-good"))],
    )
    .unwrap();

    let rogue = dir.join("v09");
    std::fs::create_dir_all(&rogue).unwrap();
    std::fs::write(rogue.join("0"), b"v09-rogue").unwrap();
    std::fs::write(
        rogue.join(MANIFEST),
        manifest("slot-lz", "Rogue", &["save"]),
    )
    .unwrap();

    let latest = current(&dir).unwrap().unwrap();
    assert_eq!(latest.number, 1);
    assert_eq!(latest.highest, 1);
    assert_eq!(std::fs::read(latest.blob(0)).unwrap(), b"v1-good");
    assert!(rogue.is_dir());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn gone_path_preserves_dots_in_container_path() {
    let dotted = PathBuf::from("saves").join("slot.bak~0123456789abcdef");
    assert_eq!(
        gone_path(&dotted),
        PathBuf::from("saves").join("slot.bak~0123456789abcdef.gone")
    );
    let multi = PathBuf::from("saves").join("a.b.c");
    assert_eq!(gone_path(&multi), PathBuf::from("saves").join("a.b.c.gone"));
}

#[test]
fn mismatched_folder_name_does_not_prune_older_versions() {
    let root = temp_save_dir("mismatch-folder");
    let dir = root.join("unexpected-folder");
    std::fs::create_dir_all(&dir).unwrap();

    commit(&dir, 1, "slot0", "Slot 0", &[("save", Source::Data(b"v1"))]).unwrap();
    commit(&dir, 2, "slot0", "Slot 0", &[("save", Source::Data(b"v2"))]).unwrap();

    let latest = current(&dir).unwrap().unwrap();
    assert_eq!(latest.number, 2);

    assert!(dir.join("v1").is_dir());

    let _ = std::fs::remove_dir_all(&root);
}
