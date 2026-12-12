use super::*;

pub(in crate::Runtime::Modules::Audio) static XMA: RwLock<Xma> = RwLock::new(Xma::EMPTY);

pub(in crate::Runtime::Modules::Audio) static BUFFERS: Mutex<Vec<(VecDeque<i16>, Vec<u8>)>> = Mutex::new(Vec::new());

pub(in crate::Runtime::Modules::Audio) const VOICE_SAMPLES: usize = 2 * (XmaCodec::FRAME_SAMPLES + SAMPLES_PER_BLOCK);

pub(in crate::Runtime::Modules::Audio) const VOICE_FRAME_BYTES: usize = 512;

pub(in crate::Runtime::Modules::Audio) fn take_buffers() -> (VecDeque<i16>, Vec<u8>) {
    lock(&BUFFERS).pop().unwrap_or_else(|| {
        (
            VecDeque::with_capacity(2 * VOICE_SAMPLES),
            Vec::with_capacity(VOICE_FRAME_BYTES),
        )
    })
}

pub(in crate::Runtime::Modules::Audio) fn give_buffers(mut pcm: VecDeque<i16>, mut frame_buf: Vec<u8>) {
    pcm.clear();
    frame_buf.clear();
    let mut spare = lock(&BUFFERS);

    if spare.len() < spare.capacity() {
        spare.push((pcm, frame_buf));
    } else {
        drop(spare);
        drop((pcm, frame_buf));
    }
}

pub(in crate::Runtime::Modules::Audio) fn xma() -> RwLockReadGuard<'static, Xma> {
    XMA.read().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone, Copy)]
pub(in crate::Runtime::Modules::Audio) struct Context(pub(in crate::Runtime::Modules::Audio) *mut u32);

impl Context {
    pub(in crate::Runtime::Modules::Audio) fn get(self, word: usize) -> u32 {
        // SAFETY: inside the context array; the title reads and writes it

        unsafe { self.0.add(word).read_volatile() }
    }

    pub(in crate::Runtime::Modules::Audio) fn set(self, word: usize, value: u32) {
        // SAFETY: as above.
        unsafe { self.0.add(word).write_volatile(value) }
    }

    pub(in crate::Runtime::Modules::Audio) fn field(self, word: usize, shift: u32, bits: u32) -> u32 {
        (self.get(word) >> shift) & ((1 << bits) - 1)
    }

    pub(in crate::Runtime::Modules::Audio) fn set_field(self, word: usize, shift: u32, bits: u32, value: u32) {
        let mask = ((1u32 << bits) - 1) << shift;
        self.set(word, (self.get(word) & !mask) | ((value << shift) & mask));
    }

    pub(in crate::Runtime::Modules::Audio) fn channels(self) -> usize {
        1 + self.field(1, 29, 1) as usize
    }
}

impl Xma {
    pub(in crate::Runtime::Modules::Audio) fn context(&self, index: u32) -> Option<Context> {
        ((index as usize) < self.voices.len() && self.array != 0)
            .then(|| Context((self.array + index as usize * 64) as *mut u32))
    }

    pub(in crate::Runtime::Modules::Audio) fn enable(&self, index: u32) {
        let Some(context) = self.context(index) else {
            return;
        };
        let mut slot = lock(&self.voices[index as usize]);
        context.set_field(2, 26, 6, 0);
        tracing::debug!(
            index,
            words = ?(0..10).map(|w| format!("{:08x}", context.get(w))).collect::<Vec<_>>(),
            "XMA voice enabled"
        );

        let decoder = resume_carry(context, context.channels(), rate(context));
        if decoder.is_some() {
            tracing::debug!(index, "XMA voice goes on from its overlap buffer");
        }

        let (pcm, frame_buf) = match slot.take() {
            Some(mut old) => {
                old.pcm.clear();
                old.frame_buf.clear();
                (old.pcm, old.frame_buf)
            }
            None => take_buffers(),
        };
        *slot = Some(Voice {
            decoder,
            pcm,
            frame_buf,
            skip: context.field(1, 24, 3) as usize * XmaCodec::SUBFRAME_SAMPLES,
            ended: false,
            trace: Trace {
                since: Instant::now(),
                produced: 0,
                taken: 0,
                takes: 0,
                partial_takes: 0,
                frames: 0,
                bad_frames: 0,
                peak: 0,
                ended_ms: None,
            },
        });
        self.set_active(index as usize, true);
        drop(slot);
        wake_decoder();
    }

    pub(in crate::Runtime::Modules::Audio) fn disable(&self, index: u32) {
        let Some(context) = self.context(index) else {
            return;
        };
        let mut slot = lock(&self.voices[index as usize]);
        let Some(voice) = slot.take() else {
            return;
        };
        self.set_active(index as usize, false);
        drop(slot);
        let t = &voice.trace;
        tracing::debug!(
            index,
            ms = t.since.elapsed().as_millis(),
            produced = t.produced,
            taken = t.taken * SAMPLES_PER_BLOCK / context.channels(),
            takes = t.takes,
            partial_takes = t.partial_takes,
            frames = t.frames,
            bad_frames = t.bad_frames,
            peak = t.peak,
            input_ended_ms = ?t.ended_ms,
            read_bit = context.field(2, 0, 26),
            input_bits = context.field(0, 0, 12) * XmaCodec::PACKET_BYTES as u32 * 8,
            "XMA voice disabled"
        );
        give_buffers(voice.pcm, voice.frame_buf);
    }

    pub(in crate::Runtime::Modules::Audio) fn advance_read(&self, index: u32, blocks: u32) {
        let Some(context) = self.context(index) else {
            return;
        };

        let mut slot = lock(&self.voices[index as usize]);
        let size = context.field(0, 22, 5).max(1);

        let read = (context.field(9, 0, 5) + blocks % size) % size;
        context.set_field(9, 0, 5, read);
        if blocks > 0 {
            context.set_field(1, 31, 1, 1);
        }
        if let Some(voice) = &mut *slot {
            let t = &mut voice.trace;
            t.taken += blocks as usize;
            t.takes += 1;
            t.partial_takes += u32::from(blocks < size);
        }
        drop(slot);
        wake_decoder();
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(in crate::Runtime::Modules::Audio) fn pump(&self) {
        let mut decode_buf = Vec::new();
        self.pump_with(&mut decode_buf);
    }

    pub(in crate::Runtime::Modules::Audio) fn pump_with(&self, decode_buf: &mut Vec<i16>) -> bool {
        let start = Instant::now();
        let mut active = 0usize;
        for (word_idx, atomic) in self.active_mask.iter().enumerate() {
            let mut bits = atomic.load(Ordering::Acquire);
            while bits != 0 {
                let tz = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                let index = (word_idx << 6) + tz;
                if let (Some(context), Some(slot)) =
                    (self.context(index as u32), self.voices.get(index))
                    && let Some(voice) = &mut *lock(slot)
                {
                    pump(context, voice, decode_buf);
                    active += 1;
                }
            }
        }
        let took = start.elapsed();
        if took.as_millis() >= 4 {
            tracing::debug!(active, ms = took.as_millis(), "slow XMA decoding pass");
        }
        active > 0
    }
}

pub(in crate::Runtime::Modules::Audio) fn drain_pcm_block(pcm: &mut VecDeque<i16>, out: &mut [u8], peak: &mut i16) {
    debug_assert_eq!(out.len(), BLOCK_BYTES);
    let avail = pcm.len().min(SAMPLES_PER_BLOCK);
    let (front, back) = pcm.as_slices();
    let n0 = front.len().min(avail);
    let n1 = avail - n0;
    let mut max_peak = *peak;
    for &s in &front[..n0] {
        max_peak = max_peak.max(s.saturating_abs());
    }
    for &s in &back[..n1] {
        max_peak = max_peak.max(s.saturating_abs());
    }
    *peak = max_peak;
    #[cfg(target_endian = "little")]
    {
        if n0 > 0 {
            // SAFETY: `front[..n0]` holds `n0` initialized `i16` values (`n0 * 2` bytes)

            let bytes = unsafe { std::slice::from_raw_parts(front.as_ptr().cast::<u8>(), n0 * 2) };
            out[..n0 * 2].copy_from_slice(bytes);
        }
        if n1 > 0 {
            // SAFETY: `back[..n1]` holds `n1` initialized `i16` values (`n1 * 2` bytes)

            let bytes = unsafe { std::slice::from_raw_parts(back.as_ptr().cast::<u8>(), n1 * 2) };
            out[n0 * 2..avail * 2].copy_from_slice(bytes);
        }
    }
    #[cfg(not(target_endian = "little"))]
    {
        let (chunks, _) = out.as_chunks_mut::<2>();
        for (dst, &sample) in chunks[..n0].iter_mut().zip(&front[..n0]) {
            *dst = sample.to_le_bytes();
        }
        for (dst, &sample) in chunks[n0..avail].iter_mut().zip(&back[..n1]) {
            *dst = sample.to_le_bytes();
        }
    }
    if avail < SAMPLES_PER_BLOCK {
        out[avail * 2..].fill(0);
    }
    pcm.drain(..avail);
}

pub(in crate::Runtime::Modules::Audio) fn pump(context: Context, voice: &mut Voice, decode_buf: &mut Vec<i16>) {
    let size = context.field(0, 22, 5);
    if size == 0 || context.field(1, 31, 1) != 1 {
        return;
    }
    let ring_base = context.get(7);
    let ring = heap_bytes(ring_base, size as usize * BLOCK_BYTES);
    while context.field(1, 31, 1) == 1 {
        for _ in 0..8 {
            if voice.pcm.len() >= SAMPLES_PER_BLOCK || !decode(context, voice, decode_buf) {
                break;
            }
        }
        if voice.pcm.is_empty() || (voice.pcm.len() < SAMPLES_PER_BLOCK && !voice.ended) {
            return;
        }

        let write = context.field(0, 27, 5) % size;
        let out = if let Some(ring_buf) = ring.as_deref() {
            let off = write as usize * BLOCK_BYTES;
            // SAFETY: `ring_buf` is a live heap slice of `size * BLOCK_BYTES` bytes

            unsafe {
                std::slice::from_raw_parts_mut(ring_buf.as_ptr().add(off) as *mut u8, BLOCK_BYTES)
            }
        } else {
            let address = ring_base as usize + write as usize * BLOCK_BYTES;
            let Some(out) = heap_bytes(address as u32, BLOCK_BYTES) else {
                return;
            };
            out
        };
        drain_pcm_block(&mut voice.pcm, out, &mut voice.trace.peak);
        voice.trace.produced += SAMPLES_PER_BLOCK / context.channels();
        let write = (write + 1) % size;
        context.set_field(0, 27, 5, write);

        if write == context.field(9, 0, 5) % size {
            context.set_field(1, 31, 1, 0);
        }
    }
}

pub(in crate::Runtime::Modules::Audio) fn decode(context: Context, voice: &mut Voice, pcm: &mut Vec<i16>) -> bool {
    let valid = context.field(0, 20, 2);
    if voice.ended {
        if valid == 0 {
            return false;
        }
        voice.ended = false;
        if context.field(2, 26, 5) == INPUT_INVALID {
            context.set_field(2, 26, 6, 0);
        }
    }
    let channels = context.channels();
    let mut current = context.field(4, 31, 1);
    if valid & (1 << current) == 0 {
        if valid & (1 << (1 - current)) == 0 {
            if let Some(decoder) = &mut voice.decoder
                && !save_carry(context, decoder)
            {
                pcm.clear();
                decoder.flush(pcm);
                voice.pcm.extend(&*pcm);
            }
            voice.ended = true;
            voice.trace.ended_ms = Some(voice.trace.since.elapsed().as_millis());
            context.set_field(2, 26, 5, INPUT_INVALID);
            context.set_field(2, 31, 1, 1);
            return !voice.pcm.is_empty();
        }
        current = 1 - current;
        context.set_field(4, 31, 1, current);
        context.set_field(2, 0, 26, 0);
    }
    let (address, packets) = match current {
        0 => (context.get(5), context.field(0, 0, 12)),
        _ => (context.get(6), context.field(1, 0, 12)),
    };
    let Some(data) = heap_bytes(address & !0x7ff, packets as usize * XmaCodec::PACKET_BYTES) else {
        context.set_field(0, 20 + current, 1, 0);
        return true;
    };
    let mut at = context.field(2, 0, 26) as usize;
    if at < 32 {
        at = 32 + XmaCodec::packet(data, 0).map_or(0, |p| p.first_frame_bit as usize);
    }
    let Some(frame) = XmaCodec::read_frame_into(data, at, &mut voice.frame_buf) else {
        context.set_field(0, 20 + current, 1, 0);
        return true;
    };
    let decoder = voice
        .decoder
        .get_or_insert_with(|| XmaCodec::Decoder::new(channels, rate(context)));
    pcm.clear();
    let needed = XmaCodec::FRAME_SAMPLES * channels;
    pcm.reserve(needed);
    voice.trace.frames += 1;
    if let Err(e) = decoder.decode(&voice.frame_buf, frame.bits, pcm) {
        voice.trace.bad_frames += 1;
        if voice.trace.bad_frames <= 2 {
            tracing::debug!(
                at,
                bits = frame.bits,
                head = ?&voice.frame_buf[..voice.frame_buf.len().min(8)],
                %e,
                "XMA frame did not decode"
            );
        }
    }
    let mut next = frame.next.unwrap_or(0);
    let loops = context.field(0, 12, 8);
    let loop_end = context.field(4, 0, 26) as usize;
    let ends_loop = loop_end != 0
        && (frame.start == loop_end
            || (frame.start < loop_end && frame.next.is_none_or(|n| loop_end < n)));
    let looping = loops > 0 && ends_loop;
    if looping {
        let keep = (context.field(1, 12, 2) as usize + 1) * XmaCodec::SUBFRAME_SAMPLES * channels;
        pcm.truncate(keep);
        next = context.field(3, 0, 26) as usize;
        if loops != 255 {
            context.set_field(0, 12, 8, loops - 1);
        }
    }

    let skip = (voice.skip * channels).min(pcm.len());
    voice.skip -= skip / channels;
    voice.pcm.extend(&pcm[skip..]);
    if looping {
        voice.skip = context.field(1, 17, 3) as usize * XmaCodec::SUBFRAME_SAMPLES;
    }
    if next == 0 {
        context.set_field(0, 20 + current, 1, 0);
    }
    context.set_field(2, 0, 26, next as u32);
    true
}

pub(in crate::Runtime::Modules::Audio) fn parse_xma_priority(raw: Option<&str>) -> i32 {
    raw.and_then(|v| v.trim().parse::<i32>().ok())
        .map_or(0, |p| p.clamp(-2, 2))
}

pub(in crate::Runtime::Modules::Audio) fn wake_decoder() {
    static DECODER: OnceLock<std::thread::Thread> = OnceLock::new();
    DECODER
        .get_or_init(|| {
            let raw = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
                
                .ok();
            let priority = parse_xma_priority(raw.as_deref());
            tracing::info!(
                priority,
                "XMA decoder: thread"
            );
            std::thread::Builder::new()
                .name("SeriesEmu-xma-decoder".into())
                .spawn(move || {
                    super::super::Placement::enable_ftz_daz();
                    #[cfg(windows)]
                    if priority != 0 {
                        use windows_sys::Win32::System::Threading::{
                            GetCurrentThread, SetThreadPriority,
                        };
                        // SAFETY: this thread's own priority.
                        unsafe { SetThreadPriority(GetCurrentThread(), priority) };
                    }
                    let mut decode_buf = Vec::with_capacity(XmaCodec::FRAME_SAMPLES * 2);
                    loop {
                        let active = {
                            let guard = xma();
                            guard.pump_with(&mut decode_buf) || guard.any_active()
                        };

                        let delay = if active {
                            std::time::Duration::from_millis(2)
                        } else {
                            std::time::Duration::from_millis(10)
                        };
                        std::thread::park_timeout(delay);
                    }
                })
                .map_or_else(|_| std::thread::current(), |h| h.thread().clone())
        })
        .unpark();
}

pub(in crate::Runtime::Modules::Audio) fn xma_command(command: u32, word: impl Fn(usize) -> Option<u32>) -> bool {
    let xma = xma();
    match command {
        ENABLE_XMA => xma.enable(word(0).unwrap_or(u32::MAX)),
        DISABLE_XMA => xma.disable(word(0).unwrap_or(u32::MAX)),
        ENABLE_XMAS | DISABLE_XMAS => {
            for i in 0..xma.voices.len() as u32 {
                if word(i as usize / 32).unwrap_or(0) & (1 << (i % 32)) != 0 {
                    match command {
                        ENABLE_XMAS => xma.enable(i),
                        _ => xma.disable(i),
                    }
                }
            }
        }
        ADVANCE_XMA_READ => xma.advance_read(word(0).unwrap_or(u32::MAX), word(1).unwrap_or(0)),
        _ => return false,
    }
    true
}

pub(in crate::Runtime::Modules::Audio) const LOAD_FLOWGRAPH: u32 = 1;

pub(in crate::Runtime::Modules::Audio) const REGISTER_MESSAGES: u32 = 2;

pub(in crate::Runtime::Modules::Audio) const UNREGISTER_MESSAGES: u32 = 3;

pub(in crate::Runtime::Modules::Audio) const FLOWGRAPH_COMPLETED: u32 = 0x02;

pub(in crate::Runtime::Modules::Audio) const COMMAND_COMPLETED: u32 = 0x10;

pub(in crate::Runtime::Modules::Audio) const DISCONNECTED: u32 = 0x80;

pub(in crate::Runtime::Modules::Audio) const FRAMES_PER_SECOND: u64 = 375;

#[repr(C, packed)]
#[derive(Clone, Copy)]
pub(in crate::Runtime::Modules::Audio) struct Message {
    pub(in crate::Runtime::Modules::Audio) kind: u32,
    pub(in crate::Runtime::Modules::Audio) dropped: u32,
    pub(in crate::Runtime::Modules::Audio) usec: u32,
    pub(in crate::Runtime::Modules::Audio) data: [u8; 16],
}

pub(in crate::Runtime::Modules::Audio) struct State {
    pub(in crate::Runtime::Modules::Audio) connected: bool,

    pub(in crate::Runtime::Modules::Audio) mask: u32,
    pub(in crate::Runtime::Modules::Audio) messages: VecDeque<Message>,

    pub(in crate::Runtime::Modules::Audio) capacity: usize,

    pub(in crate::Runtime::Modules::Audio) dropped: u32,
    pub(in crate::Runtime::Modules::Audio) since: Instant,
}

impl State {
    pub(in crate::Runtime::Modules::Audio) fn usec(&self) -> u64 {
        self.since.elapsed().as_micros() as u64
    }

    pub(in crate::Runtime::Modules::Audio) fn frame(&self) -> u32 {
        (self.usec() * FRAMES_PER_SECOND / 1_000_000) as u32
    }

    pub(in crate::Runtime::Modules::Audio) fn post(&mut self, kind: u32, data: &[u8]) {
        if self.mask & kind == 0 {
            return;
        }
        if self.messages.len() >= self.capacity {
            self.dropped = self.dropped.saturating_add(1);
            tracing::debug!(kind, dropped = self.dropped, "coprocessor message dropped");
            return;
        }
        let mut message = Message {
            kind,
            dropped: std::mem::take(&mut self.dropped),
            usec: self.usec() as u32,
            data: [0; 16],
        };
        message.data[..data.len()].copy_from_slice(data);
        self.messages.push_back(message);
    }
}

#[repr(C)]
pub struct Acp {
    pub(in crate::Runtime::Modules::Audio) vtable: &'static AcpMethods,
    pub(in crate::Runtime::Modules::Audio) state: Mutex<State>,
    pub(in crate::Runtime::Modules::Audio) msg_count: AtomicU32,
}

pub(in crate::Runtime::Modules::Audio) extern "system" fn beyond<const SLOT: usize>(_: *mut Acp) -> HRESULT {
    tracing::warn!(
        slot = format_args!("{SLOT:#x}"),
        "audio coprocessor method not implemented"
    );
    E_NOTIMPL
}

#[repr(C)]
pub(in crate::Runtime::Modules::Audio) struct AcpMethods {
    pub(in crate::Runtime::Modules::Audio) connect: extern "system" fn(*mut Acp, u32, u32) -> HRESULT,
    pub(in crate::Runtime::Modules::Audio) disconnect: extern "system" fn(*mut Acp) -> HRESULT,
    pub(in crate::Runtime::Modules::Audio) submit: extern "system" fn(*mut Acp, u32, u64, u32, *const c_void, u32) -> HRESULT,
    pub(in crate::Runtime::Modules::Audio) pop_message: extern "system" fn(*mut Acp, *mut Message) -> bool,
    pub(in crate::Runtime::Modules::Audio) message_count: extern "system" fn(*mut Acp) -> u32,
    pub(in crate::Runtime::Modules::Audio) release: extern "system" fn(*mut Acp),

    pub(in crate::Runtime::Modules::Audio) spare: [extern "system" fn(*mut Acp) -> HRESULT; 8],
}
