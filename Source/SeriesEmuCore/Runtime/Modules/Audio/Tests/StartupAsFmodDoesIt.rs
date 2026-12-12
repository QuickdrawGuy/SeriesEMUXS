use super::*;

#[test]
pub(in crate::Runtime::Modules::Audio::Tests) fn startup_as_fmod_does_it() {
    let _serial = lock(&CONTEXT_TESTS);

    let mut request = ShapeContexts {
        counts: [0x200, 0, 0, 0x400, 0x200, 0],
        arrays: [std::ptr::null_mut(); 6],
        apu: [0; 6],
    };
    assert_eq!(size_of::<ShapeContexts>(), 0x60);
    assert_eq!(AcpHalAllocateShapeContexts(&mut request), S_OK);
    let arrays = request.arrays;
    assert!(!arrays[0].is_null() && !arrays[3].is_null() && !arrays[4].is_null());
    assert!(arrays[1].is_null());
    // SAFETY: 0x200 rate-conversion contexts of 32 bytes were allocated.
    unsafe { arrays[0].cast::<u8>().write_bytes(0, 0x200 << 5) };

    let mut acp = std::ptr::null_mut();
    assert_eq!(AcpHalCreate(&mut acp), S_OK);
    // SAFETY: just created.
    let m = unsafe { (*acp).vtable };
    assert_eq!((m.connect)(acp, 0x804, 0x804), S_OK);
    let mask = 0xfe_u32;
    let data = (&raw const mask).cast();
    assert_eq!(
        (m.submit)(acp, REGISTER_MESSAGES, 1, u32::MAX, data, 0),
        S_OK
    );
    let mut message = Message {
        kind: 0,
        dropped: 0,
        usec: 0,
        data: [0; 16],
    };
    assert!((m.pop_message)(acp, &mut message));
    let (kind, dropped) = (message.kind, message.dropped);
    assert_eq!((kind, dropped), (COMMAND_COMPLETED, 0));
    assert_eq!(
        u64::from_le_bytes(message.data[4..12].try_into().unwrap()),
        1
    );
    assert!(!(m.pop_message)(acp, &mut message));
    assert_eq!((m.disconnect)(acp), S_OK);
    assert_eq!((m.message_count)(acp), 1, "disconnected");
    (m.release)(acp);
    assert_eq!(AcpHalReleaseShapeContexts(), S_OK);
}

#[test]
pub(in crate::Runtime::Modules::Audio::Tests) fn xma_priority_defaults_to_normal_and_honors_overrides() {
    assert_eq!(parse_xma_priority(None), 0);
    assert_eq!(parse_xma_priority(Some("")), 0);
    assert_eq!(parse_xma_priority(Some("not-a-number")), 0);
    assert_eq!(parse_xma_priority(Some("1")), 1);
    assert_eq!(parse_xma_priority(Some(" -1 ")), -1);
    assert_eq!(parse_xma_priority(Some("99")), 2);
    assert_eq!(parse_xma_priority(Some("-99")), -2);
}

#[test]
pub(in crate::Runtime::Modules::Audio::Tests) fn drain_pcm_block_handles_wrapped_slices_and_short_tail() {
    let mut pcm = VecDeque::with_capacity(SAMPLES_PER_BLOCK + 16);
    let expected: Vec<i16> = (0..SAMPLES_PER_BLOCK as i16)
        .map(|i| if i % 2 == 0 { i * 10 } else { -(i * 10) })
        .collect();
    for &s in expected[..40].iter().rev() {
        pcm.push_front(s);
    }
    pcm.extend(&expected[40..]);
    pcm.push_back(42);
    let (front, back) = pcm.as_slices();
    assert!(
        !front.is_empty() && !back.is_empty(),
        "expected wrapped ring"
    );

    let mut out = [0xAAu8; BLOCK_BYTES];
    let mut peak = 0i16;
    drain_pcm_block(&mut pcm, &mut out, &mut peak);
    assert_eq!(pcm.len(), 1);
    assert_eq!(pcm[0], 42);
    assert_eq!(peak, 1270);
    let got: Vec<i16> = out
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| i16::from_le_bytes(*pair))
        .collect();
    assert_eq!(got, expected);

    out.fill(0xFF);
    drain_pcm_block(&mut pcm, &mut out, &mut peak);
    assert!(pcm.is_empty());
    assert_eq!(peak, 1270);
    assert_eq!(i16::from_le_bytes([out[0], out[1]]), 42);
    assert!(out[2..].iter().all(|&b| b == 0));
}

#[test]
pub(in crate::Runtime::Modules::Audio::Tests) fn voice_buffers_are_pooled_across_enable_and_disable() {
    let _serial = lock(&CONTEXT_TESTS);
    let mut request = ShapeContexts {
        counts: [0, 0, 0, 0, 4, 0],
        arrays: [std::ptr::null_mut(); 6],
        apu: [0; 6],
    };
    assert_eq!(AcpHalAllocateShapeContexts(&mut request), S_OK);
    let before = lock(&BUFFERS).len();
    assert!(before >= 4);

    xma().enable(0);
    assert_eq!(lock(&BUFFERS).len(), before - 1);
    {
        let guard = xma();
        let slot = lock(&guard.voices[0]);
        let voice = slot.as_ref().expect("voice enabled");
        assert!(voice.pcm.capacity() >= 2 * VOICE_SAMPLES);
        assert!(voice.frame_buf.capacity() >= VOICE_FRAME_BYTES);
    }

    xma().enable(0);
    assert_eq!(lock(&BUFFERS).len(), before - 1);

    xma().disable(0);
    assert_eq!(lock(&BUFFERS).len(), before);
    assert_eq!(AcpHalReleaseShapeContexts(), S_OK);
}
