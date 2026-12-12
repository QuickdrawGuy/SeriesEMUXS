use super::*;
use crate::Binary::SectionInfo;

const SCN_MEM_EXECUTE: u32 = 0x2000_0000;

fn fake_image() -> LoadedImage {
    LoadedImage {
        module: 0x1_0000_0000usize as HMODULE,
        path: PathBuf::new(),
        info: ImageInfo {
            machine: crate::Binary::MACHINE_AMD64,
            characteristics: 0,
            timestamp: 0,
            subsystem: 0,
            dll_characteristics: 0,
            image_base: 0x1_0000_0000,
            size_of_image: 0x3000,
            entry_rva: 0x1000,
            stack_reserve: 0,
            stack_commit: 0,
            sections: vec![
                SectionInfo {
                    name: ".text".into(),
                    rva: 0x1000,
                    virtual_size: 0x1000,
                    file_offset: 0x400,
                    file_size: 0x1000,
                    characteristics: SCN_MEM_EXECUTE,
                },
                SectionInfo {
                    name: ".rdata".into(),
                    rva: 0x2000,
                    virtual_size: 0x1000,
                    file_offset: 0x1400,
                    file_size: 0x1000,
                    characteristics: 0,
                },
            ],
            imports: Vec::new(),
            delay_imports: Vec::new(),
            exports: Vec::new(),
            tls: None,
            has_relocations: false,
            has_exception_table: false,
            has_load_config: false,
            codeview: None,
        },
    }
}

#[test]
fn slot_checks_enforce_bounds_alignment_and_section_kind() {
    let img = fake_image();
    assert_eq!(img.code_address(0x1000).unwrap(), 0x1_0000_1000);
    assert!(matches!(
        img.code_address(0x2000),
        Err(SlotError::NotCode { .. })
    ));
    assert!(matches!(
        img.code_address(0x3000),
        Err(SlotError::OutsideImage { .. })
    ));

    assert_eq!(img.pointer_slot(0x2008).unwrap() as usize, 0x1_0000_2008);
    assert!(matches!(
        img.pointer_slot(0x2004),
        Err(SlotError::Misaligned { .. })
    ));
    assert!(matches!(
        img.pointer_slot(0x1008),
        Err(SlotError::NotData { .. })
    ));
    assert!(matches!(
        img.pointer_slot(0x2FF9),
        Err(SlotError::OutsideImage { .. })
    ));
    assert!(matches!(
        img.pointer_slot(0x3000),
        Err(SlotError::OutsideImage { .. })
    ));
    std::mem::forget(img);
}

#[test]
fn write_if_changed_uses_unique_staging_and_cleans_up() {
    let dir = std::env::temp_dir().join(format!("semu_win_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("prepared.dll");
    let bytes = b"prepared image bytes".to_vec();

    let (p1, p2) = (path.clone(), path.clone());
    let (b1, b2) = (bytes.clone(), bytes.clone());
    let t1 = std::thread::spawn(move || write_if_changed(&p1, &b1));
    let t2 = std::thread::spawn(move || write_if_changed(&p2, &b2));
    t1.join().unwrap().unwrap();
    t2.join().unwrap().unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), bytes);

    let leftovers: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.path() != path)
        .collect();
    assert!(
        leftovers.is_empty(),
        "leftover staging files: {leftovers:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
