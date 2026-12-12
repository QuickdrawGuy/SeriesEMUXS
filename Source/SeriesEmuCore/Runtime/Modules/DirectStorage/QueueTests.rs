use super::*;

fn queue_for_test() -> *mut Instance<Queue> {
    let desc = QueueDesc {
        source_type: 0,
        capacity: 8,
        priority: 0,
        name: std::ptr::null(),
        unknown: 1,
    };
    let mut raw = std::ptr::null_mut();
    assert_eq!(
        create_queue(std::ptr::null(), &desc, std::ptr::null(), &mut raw),
        S_OK
    );
    raw.cast()
}

#[test]
fn cancelling_a_queue_leaves_an_overlapping_running_read_protected() {
    let (a, b) = (queue_for_test(), queue_for_test());
    let mut bytes = [0u8; 96];
    let source = [1u8; 32];
    let at = bytes.as_ptr() as usize;
    let r = Request {
        options: MEMORY_SOURCE,
        destination: bytes.as_mut_ptr().cast(),
        _page_offset: 0,
        destination_size: 32,
        source: source.as_ptr().cast(),
        offset: 0,
        source_size: 32,
        intermediate_size: 0,
        tag: 0,
        name: std::ptr::null(),
    };
    enqueue_request(a, &r);
    enqueue_request(b, &r);
    enqueue_request(
        b,
        &Request {
            destination: bytes[64..].as_mut_ptr().cast(),
            ..r
        },
    );
    assert!(destination_in_flight(at + 64, 32));

    let scheduler = scheduler().unwrap();
    let job = {
        let mut lanes = scheduler.lock();
        // SAFETY: the test holds its newly created queue until `release`.
        let id = unsafe { (*a).state.id };
        lanes.submit(id);
        assert!(lanes.destinations.meets(at, 32));
        let job = lanes.start().expect("the submitted read");
        assert_eq!(job.lane, id);
        job
    };
    close(b);
    assert!(!destination_in_flight(at + 64, 32));
    assert!(destination_in_flight(at + 31, 1));
    scheduler.lock().finish(&job, Err(E_INVALIDARG));
    assert!(!destination_in_flight(at, 32));
    release(a);
    release(b);
}

#[test]
fn overlapped_concurrent_reads_match_bytes_and_eof() {
    use std::os::windows::fs::OpenOptionsExt;
    use std::sync::Arc;

    let path = std::env::temp_dir().join(format!(
        "SeriesEmu-dstorage-ov-test-{}-{}.bin",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    let len = 256 * 1024usize;
    let expected: Vec<u8> = (0..len)
        .map(|i| ((i.wrapping_mul(31) ^ (i >> 7)) & 0xff) as u8)
        .collect();
    std::fs::write(&path, &expected).expect("write test file");

    const FILE_FLAG_OVERLAPPED: u32 = 0x4000_0000;
    const FILE_FLAG_RANDOM_ACCESS: u32 = 0x1000_0000;
    let file = Arc::new(
        std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_OVERLAPPED | FILE_FLAG_RANDOM_ACCESS)
            .open(&path)
            .expect("open overlapped"),
    );

    let expected = Arc::new(expected);
    let handles: Vec<_> = (0..12usize)
        .map(|tid| {
            let file = Arc::clone(&file);
            let expected = Arc::clone(&expected);
            std::thread::spawn(move || {
                let mut buf = vec![0u8; 4096];
                for iter in 0..300usize {
                    let off = (tid * 13_337 + iter * 971) % (expected.len() - 4096);
                    let want = 1 + ((tid * 17 + iter * 53) % 4096);
                    let mut got = 0usize;
                    while got < want {
                        let n = read_overlapped(&file, &mut buf[got..want], (off + got) as u64)
                            .expect("overlapped read");
                        assert!(n > 0, "unexpected EOF at off={} got={}", off, got);
                        got += n;
                    }
                    assert_eq!(&buf[..want], &expected[off..off + want]);
                }
            })
        })
        .collect();
    for h in handles {
        h.join().expect("worker panicked");
    }

    let mut tail = [0u8; 64];
    assert_eq!(
        read_overlapped(&file, &mut tail, expected.len() as u64).unwrap(),
        0
    );

    let rem = read_overlapped(&file, &mut tail, (expected.len() - 17) as u64).unwrap();
    assert_eq!(rem, 17);
    assert_eq!(&tail[..17], &expected[expected.len() - 17..]);

    drop(file);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn staging_bytes_accounts_for_plain_bounce_and_two_stage_intermediate() {
    let base = Request {
        options: 0,
        destination: std::ptr::null_mut(),
        _page_offset: 0,
        destination_size: 8192,
        source: std::ptr::null(),
        offset: 0,
        source_size: 4096,
        intermediate_size: 6144,
        tag: 0,
        name: std::ptr::null(),
    };

    assert_eq!(staging_bytes(&base), 4096);

    assert_eq!(
        staging_bytes(&Request {
            options: MEMORY_SOURCE,
            ..base
        }),
        0
    );

    assert_eq!(
        staging_bytes(&Request {
            options: ZLIB,
            ..base
        }),
        4096
    );
    assert_eq!(
        staging_bytes(&Request {
            options: 7u64 << 1,
            ..base
        }),
        4096
    );

    assert_eq!(
        staging_bytes(&Request {
            options: ZLIB | (7u64 << 1),
            ..base
        }),
        4096 + 6144
    );

    assert_eq!(
        staging_bytes(&Request {
            options: MEMORY_SOURCE | ZLIB | (7u64 << 1),
            ..base
        }),
        6144
    );
}

struct StatusArrayGuard(Array);

impl StatusArrayGuard {
    fn new(capacity: u32) -> Self {
        let mut raw = std::ptr::null_mut();
        assert_eq!(
            create_status_array(
                std::ptr::null(),
                capacity,
                std::ptr::null(),
                std::ptr::null(),
                &mut raw,
            ),
            S_OK
        );
        Self(raw.cast())
    }
}

impl Drop for StatusArrayGuard {
    fn drop(&mut self) {
        release(self.0);
    }
}

fn test_lanes(lpt: bool) -> Lanes {
    Lanes {
        lanes: HashMap::new(),
        destinations: Default::default(),
        next_id: 0,
        next_seq: 0,
        staged: 0,
        staging: STAGING,
        starved: false,
        finished_waiters: 0,
        idle_workers: 0,
        clock: [0; 3],
        now: 0,
        lane_now: [0; 3],
        lpt,
    }
}

fn test_request(tag: u64, options: u64, source_size: u32, destination_size: u32) -> Request {
    Request {
        options,
        destination: std::ptr::null_mut(),
        _page_offset: 0,
        destination_size,
        source: std::ptr::null(),
        offset: 0,
        source_size,
        intermediate_size: 0,
        tag,
        name: std::ptr::null(),
    }
}

fn push_status(lane: &mut Lane, array: Array, index: u32) {
    // SAFETY: `array` is a valid test `StatusArray` with `index < capacity`.
    unsafe { &*array }.state.entries[index as usize].store(E_PENDING, Ordering::Release);
    add_ref_instance(array);
    lane.unsubmitted.push(Command::Status(Status {
        array,
        index,
        submitted: Stamp::now(),
    }));
}

#[test]
fn lpt_sorts_costliest_first_within_segment_and_respects_status_boundaries() {
    let statuses = StatusArrayGuard::new(3);
    let mut lanes = test_lanes(true);
    let mut lane = Lane::new(0, 64);

    lane.unsubmitted
        .push(Command::Read(test_request(1, 0, 4096, 4096), None));
    lane.unsubmitted
        .push(Command::Read(test_request(2, ZLIB, 32_768, 65_536), None));
    lane.unsubmitted.push(Command::Read(
        test_request(3, 7u64 << 1, 262_144, 524_288),
        None,
    ));
    lane.unsubmitted.push(Command::Read(
        test_request(4, 1u64 << 1, 65_536, 131_072),
        None,
    ));
    push_status(&mut lane, statuses.0, 0);

    lane.unsubmitted.push(Command::Read(
        test_request(5, MEMORY_SOURCE, 1024, 1024),
        None,
    ));
    lane.unsubmitted.push(Command::Read(
        test_request(6, ZLIB | (7u64 << 1), 524_288, 2_097_152),
        None,
    ));
    lane.unsubmitted.push(Command::Read(
        test_request(7, 5u64 << 1, 65_536, 131_072),
        None,
    ));
    push_status(&mut lane, statuses.0, 1);

    lane.unsubmitted
        .push(Command::Read(test_request(8, 0, 4096, 4096), None));
    lane.unsubmitted.push(Command::Read(
        test_request(9, 7u64 << 1, 131_072, 262_144),
        None,
    ));

    lanes.lanes.insert(1, lane);
    let added = lanes.submit(1);
    assert_eq!(added, 9);

    let queued_tags: Vec<u64> = lanes.lanes[&1]
        .reads
        .iter()
        .map(|(_, req, _, _)| req.tag)
        .collect();
    assert_eq!(queued_tags, vec![3, 4, 2, 1, 6, 7, 5, 9, 8]);

    for expected_tag in [3u64, 4, 2] {
        let job = lanes.start().expect("segment 1 read");
        assert_eq!(job.request.tag, expected_tag);
        lanes.finish(&job, Ok(()));
        assert_eq!(status_result(statuses.0, 0), E_PENDING);
        assert_eq!(status_result(statuses.0, 1), E_PENDING);
    }
    let last_seg1 = lanes.start().expect("final segment 1 read");
    assert_eq!(last_seg1.request.tag, 1);
    lanes.finish(&last_seg1, Ok(()));
    assert_eq!(status_result(statuses.0, 0), S_OK);
    assert_eq!(status_result(statuses.0, 1), E_PENDING);

    for expected_tag in [6u64, 7] {
        let job = lanes.start().expect("segment 2 read");
        assert_eq!(job.request.tag, expected_tag);
        lanes.finish(&job, Ok(()));
        assert_eq!(status_result(statuses.0, 1), E_PENDING);
    }
    let last_seg2 = lanes.start().expect("final segment 2 read");
    assert_eq!(last_seg2.request.tag, 5);
    lanes.finish(&last_seg2, Ok(()));
    assert_eq!(status_result(statuses.0, 1), S_OK);

    let seg3_first = lanes.start().expect("segment 3 first");
    let seg3_second = lanes.start().expect("segment 3 second");
    assert_eq!([seg3_first.request.tag, seg3_second.request.tag], [9, 8]);
    lanes.finish(&seg3_first, Ok(()));
    lanes.finish(&seg3_second, Ok(()));
}

#[test]
fn lpt_preserves_first_enqueue_error_order_within_segment() {
    let statuses = StatusArrayGuard::new(1);
    let mut lanes = test_lanes(true);
    let mut lane = Lane::new(0, 16);

    lane.unsubmitted
        .push(Command::Read(test_request(10, 0, 4096, 4096), None));
    lane.unsubmitted.push(Command::Read(
        test_request(20, 7u64 << 1, 262_144, 524_288),
        None,
    ));
    push_status(&mut lane, statuses.0, 0);

    lanes.lanes.insert(1, lane);
    assert_eq!(lanes.submit(1), 2);

    let big = lanes.start().expect("big BC7 read");
    let small = lanes.start().expect("small plain read");
    assert_eq!(big.request.tag, 20);
    assert_eq!(small.request.tag, 10);

    lanes.finish(&big, Err(INVALID_DATA));
    assert_eq!(status_result(statuses.0, 0), E_PENDING);
    lanes.finish(&small, Err(END_OF_FILE));
    assert_eq!(status_result(statuses.0, 0), END_OF_FILE);
}

#[test]
fn lpt_disabled_keeps_fifo_and_status_only_submit_returns_zero() {
    let statuses = StatusArrayGuard::new(2);
    let mut lanes = test_lanes(false);
    let mut lane = Lane::new(0, 16);

    lane.unsubmitted
        .push(Command::Read(test_request(1, 0, 4096, 4096), None));
    lane.unsubmitted.push(Command::Read(
        test_request(2, 7u64 << 1, 262_144, 524_288),
        None,
    ));
    push_status(&mut lane, statuses.0, 0);

    lanes.lanes.insert(1, lane);
    assert_eq!(lanes.submit(1), 2);
    let tags: Vec<u64> = lanes.lanes[&1]
        .reads
        .iter()
        .map(|(_, r, _, _)| r.tag)
        .collect();
    assert_eq!(tags, vec![1, 2]);

    for _ in 0..2 {
        let job = lanes.start().unwrap();
        lanes.finish(&job, Ok(()));
    }
    assert_eq!(status_result(statuses.0, 0), S_OK);

    push_status(lanes.lanes.get_mut(&1).unwrap(), statuses.0, 1);
    assert_eq!(lanes.submit(1), 0);
    assert_eq!(status_result(statuses.0, 1), S_OK);

    let mem_small = read_cost(&test_request(0, MEMORY_SOURCE, 4096, 4096));
    let mem_large = read_cost(&test_request(0, MEMORY_SOURCE, 65_536, 65_536));
    let file_plain = read_cost(&test_request(0, 0, 65_536, 65_536));
    let file_zlib = read_cost(&test_request(0, ZLIB, 65_536, 65_536));
    let file_bc1 = read_cost(&test_request(0, 1u64 << 1, 65_536, 65_536));
    let file_bc5 = read_cost(&test_request(0, 5u64 << 1, 65_536, 65_536));
    let file_bc7 = read_cost(&test_request(0, 7u64 << 1, 65_536, 65_536));
    let file_bc7_zlib = read_cost(&test_request(0, ZLIB | (7u64 << 1), 65_536, 65_536));
    assert!(mem_small < mem_large);
    assert!(mem_large < file_plain);
    assert!(file_plain < file_zlib);
    assert!(file_zlib < file_bc1);
    assert!(file_bc1 < file_bc5);
    assert!(file_bc5 < file_bc7);
    assert!(file_bc7 < file_bc7_zlib);
}
