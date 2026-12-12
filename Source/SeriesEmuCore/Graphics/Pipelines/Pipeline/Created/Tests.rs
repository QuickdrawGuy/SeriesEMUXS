use super::*;

#[test]
fn listed_shaders_share_live_creations_and_ignore_a_torn_last_record() {
    let data = b"synthetic listed shader";
    let mut file = SHADERS_TAG.to_vec();
    file.extend_from_slice(&(data.len() as u32).to_le_bytes());
    file.extend_from_slice(data);
    let whole = file.len();
    file.extend_from_slice(&12u32.to_le_bytes());
    file.push(9);
    let mut count = 0;
    assert_eq!(visit_shaders(&file, |_, _| count += 1), whole as u64);
    assert_eq!(count, 1);
    let live = super::super::shader("pixel", data);
    let mut stored = ListedShaders::new(&file);
    assert!(stored.resolve("pixel", "not in the file").is_none());
    for _ in 0..2 {
        assert!(Arc::ptr_eq(
            &live,
            &stored.resolve("pixel", &live.hash).unwrap()
        ));
    }
}

#[test]
fn parallel_visit_shaders_preserves_order_and_hashes() {
    let mut file = SHADERS_TAG.to_vec();
    let payloads: Vec<Vec<u8>> = (0..96u32)
        .map(|i| vec![(i & 0xff) as u8; 64 + (i as usize) * 17])
        .collect();
    for p in &payloads {
        file.extend_from_slice(&(p.len() as u32).to_le_bytes());
        file.extend_from_slice(p);
    }
    let whole = file.len() as u64;

    file.extend_from_slice(&500u32.to_le_bytes());
    file.extend_from_slice(&[0xaa; 7]);

    let mut seen = Vec::new();
    let scanned_whole = visit_shaders(&file, |hash, slice| {
        seen.push((hash, slice.to_vec()));
    });
    assert_eq!(scanned_whole, whole);
    assert_eq!(seen.len(), payloads.len());
    for (i, ((hash, slice), want)) in seen.iter().zip(&payloads).enumerate() {
        assert_eq!(slice, want, "payload mismatch at index {i}");
        assert_eq!(*hash, blake3::hash(want), "hash mismatch at index {i}");
    }
}

#[test]
fn parse_zero_copy_subobjects_and_torn_tail() {
    let mut rec = Record::new(true);
    let shader = super::super::shader("vertex", b"synthetic vs container");
    rec.shader(&shader);

    let mut sub_mask = [0u8; 8];
    sub_mask[0..4].copy_from_slice(&9u32.to_le_bytes());
    sub_mask[4..8].copy_from_slice(&0x1234_5678u32.to_le_bytes());
    // SAFETY: valid 8-byte subobject for kind 9.
    unsafe { rec.subobject(9, sub_mask.as_ptr(), sub_mask.len()) };

    let body = rec.body();
    let mut file = TAG.to_vec();
    file.extend_from_slice(&(body.len() as u32).to_le_bytes());
    file.extend_from_slice(&body);
    let whole = file.len() as u64;

    file.extend_from_slice(&64u32.to_le_bytes());
    file.extend_from_slice(&[1, 2, 3]);

    let (records, parsed_whole) = parse(Arc::from(file.clone()));
    assert_eq!(parsed_whole, whole);
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].shaders, vec![("vertex", shader.hash.clone())]);
    let g = records[0]
        .graphics()
        .expect("stream record has graphics state");
    assert!(g.describe_str().contains("305419896"));

    let tmp =
        std::env::temp_dir().join(format!("SeriesEmu-created-lazy-{}.bin", std::process::id()));
    std::fs::write(&tmp, &file).expect("write temp pipelines bin");
    let mut f = std::fs::File::open(&tmp).expect("open temp pipelines bin");
    let lazy = read_listed_at(&mut f, records[0].body_offset, records[0].body_len)
        .expect("lazy read single record");
    assert_eq!(lazy.shaders, records[0].shaders);
    assert_eq!(lazy.key(), records[0].key());
    drop(f);
    let _ = std::fs::remove_file(&tmp);
}

#[test]
fn shader_disk_index_resolves_lazy_without_holding_full_buffer() {
    let payload = b"lazy tier2 shader container payload 0123456789";
    let mut file = SHADERS_TAG.to_vec();
    file.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    file.extend_from_slice(payload);

    let stored = ListedShaders::new(&file);
    let expected_hash = blake3::hash(payload).to_hex()[..16].to_owned();
    assert!(stored.contains(&expected_hash));
    let index = stored.into_disk_index();
    assert!(!index.is_empty());

    let tmp =
        std::env::temp_dir().join(format!("SeriesEmu-shaders-lazy-{}.bin", std::process::id()));
    std::fs::write(&tmp, &file).expect("write temp shaders bin");
    let mut handle = Some(std::fs::File::open(&tmp).expect("open temp shaders bin"));
    let resolved = index
        .resolve_lazy(&mut handle, "pixel", &expected_hash)
        .expect("lazy resolve shader");
    assert_eq!(resolved.hash, expected_hash);
    assert_eq!(resolved.container_len(), payload.len());
    drop(handle);
    let _ = std::fs::remove_file(&tmp);
}

#[test]
#[ignore = "offline timing: list bench dir is a private, populated pipeline cache"]
fn compare_listed_shader_resolution() {
    use std::time::Instant;
    let Some(dir) = None::<std::ffi::OsString>.map(std::path::PathBuf::from)
    else {
        return;
    };
    let recipes = parse(Arc::from(std::fs::read(dir.join(FILE)).unwrap())).0;
    let bytes = std::fs::read(dir.join(SHADERS_FILE)).unwrap();
    let mut expected = None;
    for fast in [false, true, true, false] {
        let began = Instant::now();
        let mut stored = ListedShaders::new(&bytes);
        let mut used = 0;
        let mut fingerprint = blake3::Hasher::new();
        for r in &recipes {
            for (stage, short) in &r.shaders {
                let s = if fast {
                    stored.resolve(stage, short).unwrap()
                } else {
                    super::super::shader(stage, stored.0.get(short).unwrap().1)
                };
                fingerprint.update(s.stage.as_bytes());
                fingerprint.update(s.hash.as_bytes());
                used += 1;
            }
        }
        let digest = fingerprint.finalize();
        assert_eq!(expected.get_or_insert(digest), &digest);
        println!(
            "listed resolver cached={fast} records={} references={used} containers={} ms={:.2}",
            recipes.len(),
            stored.0.len(),
            began.elapsed().as_secs_f64() * 1000.0
        );
    }
}
