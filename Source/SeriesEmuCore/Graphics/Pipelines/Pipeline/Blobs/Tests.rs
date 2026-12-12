use super::*;

fn unique_temp_dir(label: &str) -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!(
        "SeriesEmu-blobs-{label}-{}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
        SEQ.fetch_add(1, Relaxed)
    ));
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

fn key_for(seed: u32) -> [u8; 16] {
    let hash = blake3::hash(&seed.to_le_bytes());
    let mut out = [0u8; 16];
    out.copy_from_slice(&hash.as_bytes()[..16]);
    out
}

fn payload_for(seed: u32, len: usize) -> Vec<u8> {
    (0..len)
        .map(|i| {
            ((i.wrapping_mul(31) ^ (seed as usize).wrapping_mul(17) ^ (i >> 5)) & 0xff) as u8
        })
        .collect()
}

#[test]
fn name_formula_and_hex16_roundtrip() {
    let n1 = name("graphics", b"root", &[b"vs_dxil", b"ps_dxil"], "state");
    let n2 = name("graphics", b"root", &[b"vs_dxil", b"ps_dxil"], "state");
    assert_eq!(n1, n2);
    assert_eq!(n1.len(), 32);
    let parsed = parse_hex16(&n1).expect("valid 32-hex");
    assert_eq!(format_hex16(&parsed), n1);
    assert!(parse_hex16("short").is_none());
    assert!(parse_hex16("zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz").is_none());
}

#[test]
fn pack_write_and_overlapped_concurrent_reads() {
    let dir = unique_temp_dir("ov-rw");
    {
        let store = Arc::new(PackStore::open(dir.clone()));
        let mut writers: [PackShardWriter; WRITER_SHARDS] =
            std::array::from_fn(|s| PackShardWriter::new(&dir, s));

        let mut expected: Vec<([u8; 16], String, Vec<u8>)> = Vec::new();
        let mut per_shard: [Vec<PendingEntry>; WRITER_SHARDS] =
            std::array::from_fn(|_| Vec::new());
        for i in 0..64u32 {
            let key = key_for(i);
            let hex = format_hex16(&key);
            let blob = payload_for(i, 64 + (i as usize) * 521);
            let rec = build_record(&blob);
            per_shard[pack_shard(&key)].push(PendingEntry {
                key,
                record: rec,
                replace: false,
            });
            expected.push((key, hex, blob));
        }
        for s in 0..WRITER_SHARDS {
            let (written, _) = writers[s]
                .write_batch_to(&store, &per_shard[s])
                .expect("write initial batch");
            assert_eq!(written as usize, per_shard[s].len());
        }

        for (key, hex, blob) in &expected[..8] {
            let found = store.read_disk(key, hex);
            assert_eq!(found.blob_slice(), Some(blob.as_slice()));
        }
        for i in 64..72u32 {
            let key = key_for(i);
            let hex = format_hex16(&key);
            let blob = payload_for(i, 4096 + (i as usize) * 19);
            let entry = PendingEntry {
                key,
                record: build_record(&blob),
                replace: false,
            };
            writers[pack_shard(&key)]
                .write_batch_to(&store, &[entry])
                .expect("append second batch");
            expected.push((key, hex, blob));
        }

        let expected = Arc::new(expected);
        std::thread::scope(|scope| {
            for tid in 0..8usize {
                let store = Arc::clone(&store);
                let expected = Arc::clone(&expected);
                scope.spawn(move || {
                    for round in 0..4usize {
                        for idx in 0..expected.len() {
                            let (key, hex, blob) =
                                &expected[(idx + tid * 7 + round * 3) % expected.len()];
                            let found = store.read_disk(key, hex);
                            assert_eq!(
                                found.blob_slice(),
                                Some(blob.as_slice()),
                                "overlapped read mismatch for key {hex}"
                            );
                        }
                    }
                });
            }
        });

        assert_eq!(count_blobs_in_dir(&dir), expected.len());
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pack_reloads_and_recovers_from_torn_pak_and_idx_tails() {
    let dir = unique_temp_dir("torn-tail");
    let mut shard0_items: Vec<([u8; 16], String, Vec<u8>)> = Vec::new();
    {
        let store = PackStore::open(dir.clone());
        let mut writer = PackShardWriter::new(&dir, 0);
        let mut batch = Vec::new();
        let mut seed = 0u32;
        while batch.len() < 12 {
            let key = key_for(seed);
            seed += 1;
            if pack_shard(&key) != 0 {
                continue;
            }
            let blob = payload_for(seed, 512 + batch.len() * 137);
            batch.push(PendingEntry {
                key,
                record: build_record(&blob),
                replace: false,
            });
            shard0_items.push((key, format_hex16(&key), blob));
        }
        let (written, _) = writer
            .write_batch_to(&store, &batch)
            .expect("write shard 0");
        assert_eq!(written, 12);
    }

    let pak_path = dir.join("blobs-0.pak");
    let idx_path = dir.join("blobs-0.idx");
    let pak_len = std::fs::metadata(&pak_path).unwrap().len();
    {
        let mut pak = std::fs::OpenOptions::new()
            .append(true)
            .open(&pak_path)
            .unwrap();
        pak.write_all(&[0xde; 19]).unwrap();
    }
    {
        let mut idx = std::fs::OpenOptions::new()
            .append(true)
            .open(&idx_path)
            .unwrap();
        let fake_key = key_for(999_999);
        idx.write_all(&fake_key).unwrap();
        idx.write_all(&(pak_len + 4096).to_le_bytes()).unwrap();
        idx.write_all(&128u32.to_le_bytes()).unwrap();
        idx.write_all(&0u32.to_le_bytes()).unwrap();

        idx.write_all(&[0xab; 13]).unwrap();
    }

    let extra_key;
    let extra_hex;
    let extra_blob;
    {
        let reloaded = PackStore::open(dir.clone());
        assert!(!reloaded.contains(&key_for(999_999)));
        for (key, hex, blob) in &shard0_items {
            assert_eq!(
                reloaded.read_disk(key, hex).blob_slice(),
                Some(blob.as_slice())
            );
        }

        let mut seed = 10_000u32;
        loop {
            let k = key_for(seed);
            seed += 1;
            if pack_shard(&k) == 0 {
                extra_key = k;
                break;
            }
        }
        extra_hex = format_hex16(&extra_key);
        extra_blob = payload_for(seed, 2048);
        let mut writer = PackShardWriter::new(&dir, 0);
        writer
            .write_batch_to(
                &reloaded,
                &[PendingEntry {
                    key: extra_key,
                    record: build_record(&extra_blob),
                    replace: false,
                }],
            )
            .expect("append after torn tail recovery");
    }

    {
        let final_store = PackStore::open(dir.clone());
        for (key, hex, blob) in &shard0_items {
            assert_eq!(
                final_store.read_disk(key, hex).blob_slice(),
                Some(blob.as_slice())
            );
        }
        assert_eq!(
            final_store.read_disk(&extra_key, &extra_hex).blob_slice(),
            Some(extra_blob.as_slice())
        );
        assert_eq!(count_blobs_in_dir(&dir), shard0_items.len() + 1);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pack_replacement_and_loose_fallback_and_damage_eviction() {
    let dir = unique_temp_dir("loose-fallback");
    let loose_key = key_for(42);
    let loose_hex = format_hex16(&loose_key);
    let loose_blob = payload_for(42, 777);
    let loose_path = path_of(&dir, &loose_hex);
    std::fs::create_dir_all(loose_path.parent().unwrap()).unwrap();
    std::fs::write(&loose_path, build_record(&loose_blob).as_ref()).unwrap();

    let pack_key = key_for(100);
    let pack_hex = format_hex16(&pack_key);
    let pack_v1 = payload_for(100, 300);
    let pack_v2 = payload_for(101, 450);

    {
        let store = PackStore::open(dir.clone());
        assert!(store.contains(&loose_key));
        assert_eq!(
            store.read_disk(&loose_key, &loose_hex).blob_slice(),
            Some(loose_blob.as_slice())
        );

        let mut w = PackShardWriter::new(&dir, pack_shard(&pack_key));
        w.write_batch_to(
            &store,
            &[PendingEntry {
                key: pack_key,
                record: build_record(&pack_v1),
                replace: false,
            }],
        )
        .unwrap();
        assert_eq!(
            store.read_disk(&pack_key, &pack_hex).blob_slice(),
            Some(pack_v1.as_slice())
        );

        w.write_batch_to(
            &store,
            &[PendingEntry {
                key: pack_key,
                record: build_record(&pack_v2),
                replace: true,
            }],
        )
        .unwrap();
        assert_eq!(
            store.read_disk(&pack_key, &pack_hex).blob_slice(),
            Some(pack_v2.as_slice())
        );
        assert_eq!(count_blobs_in_dir(&dir), 2);

        let mut bad = std::fs::read(&loose_path).unwrap();
        let last = bad.len() - 1;
        bad[last] ^= 0xff;
        std::fs::write(&loose_path, &bad).unwrap();
        assert!(matches!(
            store.read_disk(&loose_key, &loose_hex),
            Found::Damaged
        ));
        assert!(!store.has_loose_key(&loose_key));
    }

    {
        let reloaded = PackStore::open(dir.clone());
        assert_eq!(
            reloaded.read_disk(&pack_key, &pack_hex).blob_slice(),
            Some(pack_v2.as_slice())
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn warm_map_roundtrip_and_fingerprint_invalidation() {
    let dir = unique_temp_dir("warm-map");
    let path = dir.join(WARM_MAP_FILE);
    let fp1 = *blake3::hash(b"fingerprint-1").as_bytes();
    let fp2 = *blake3::hash(b"fingerprint-2").as_bytes();

    let map = WarmMap::load(path.clone(), fp1, true);
    assert!(!map.is_dirty());
    let pairs: Vec<([u8; 16], [u8; 16])> = (0..24u32)
        .map(|i| (key_for(i), key_for(i + 1000)))
        .collect();
    for &(pk, bk) in &pairs {
        map.note(pk, bk);
    }
    assert!(map.is_dirty());
    let saved = map.save().expect("save warm map");
    assert_eq!(saved, pairs.len());
    assert!(!map.is_dirty());

    let reloaded = WarmMap::load(path.clone(), fp1, true);
    for &(pk, bk) in &pairs {
        assert_eq!(reloaded.lookup(&pk), Some(bk));
    }

    for &(pk, bk) in &pairs {
        reloaded.note(pk, bk);
    }
    assert!(!reloaded.is_dirty());

    let wrong_fp = WarmMap::load(path.clone(), fp2, true);
    assert_eq!(wrong_fp.lookup(&pairs[0].0), None);

    let driver_changed_map = WarmMap::load(path.clone(), fp1, false);
    assert_eq!(driver_changed_map.lookup(&pairs[0].0), None);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn writer_channel_bound_scales_with_ram() {
    let gib = 1u64 << 30;
    assert_eq!(resolve_writer_channel_bound(Some(16 * gib)), 64);
    assert_eq!(resolve_writer_channel_bound(Some(19 * gib)), 64);
    assert_eq!(resolve_writer_channel_bound(Some(20 * gib)), 256);
    assert_eq!(resolve_writer_channel_bound(Some(32 * gib)), 256);
    assert_eq!(resolve_writer_channel_bound(Some(43 * gib)), 256);
    assert_eq!(resolve_writer_channel_bound(None), 256);
    assert_eq!(resolve_writer_channel_bound(Some(0)), 256);
    assert_eq!(resolve_writer_channel_bound(Some(44 * gib)), 512);
    assert_eq!(resolve_writer_channel_bound(Some(64 * gib)), 512);
}
