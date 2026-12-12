use super::*;

pub(in crate::Runtime::Modules::Apu) struct Stream {
    pub(in crate::Runtime::Modules::Apu) decoder: Option<OpusDecoder>,
    pub(in crate::Runtime::Modules::Apu) converter: Option<Converter>,
}


impl Stream {
    pub(in crate::Runtime::Modules::Apu) fn new(process: u32, channels: u32, start_pitch: f32) -> Option<Stream> {
        if !(1..=2).contains(&channels) {
            return None;
        }
        let channels = channels as usize;
        let decoder = match process {
            CONVERT_PCM => None,
            _ => Some(OpusDecoder::new(48_000, channels).ok()?),
        };
        let converter = (process != DECODE_OPUS).then(|| Converter::new(channels, start_pitch));
        Some(Stream { decoder, converter })
    }

    pub(in crate::Runtime::Modules::Apu) fn channels(&self) -> usize {
        match (&self.decoder, &self.converter) {
            (Some(d), _) => d.channels(),
            (None, Some(c)) => c.channels,
            (None, None) => 0,
        }
    }

    pub(in crate::Runtime::Modules::Apu) fn restart(&mut self, start_pitch: f32) {
        if let Some(d) = &mut self.decoder {
            let _ = d.reset_state();
        }
        if let Some(c) = &mut self.converter {
            c.restart(start_pitch);
        }
    }

    pub(in crate::Runtime::Modules::Apu) fn reset(&mut self, decoder_only: bool) {
        if let Some(d) = &mut self.decoder {
            let _ = d.reset_state();
        }
        if let Some(c) = &mut self.converter
            && !decoder_only
        {
            c.reset();
        }
    }

    pub(in crate::Runtime::Modules::Apu) fn convert(
        &mut self,
        connection: &Connection,
        command: &Process,
        result: &mut ApuResult,
        pcm_scratch: &mut Vec<f32>,
    ) {
        let Some(converter) = &mut self.converter else {
            result.error = INVALID_STREAM;
            return;
        };
        let channels = converter.channels;
        let (input, input_length) = (command.input, command.input_length);
        let (output, output_length) = (command.output, command.output_length);
        (result.input, result.input_length, result.output) = (input, input_length, output);
        if input.is_null() || output.is_null() {
            result.error = E_INVALIDARG;
            return;
        }
        // SAFETY: app input in its connection memory.
        let bytes = unsafe { std::slice::from_raw_parts(input, input_length as usize) };
        let unconverted_before = converter.input.len() / channels;
        let added_frames = match &mut self.decoder {
            Some(decoder) => {
                let needed = MAX_FRAMES * channels;
                if pcm_scratch.len() < needed {
                    pcm_scratch.resize(needed, 0.0);
                }
                let Ok(decoded) = decoder.decode(bytes, MAX_FRAMES, &mut pcm_scratch[..needed])
                else {
                    result.error = BAD_PACKET;
                    return;
                };
                let first = (command.first_frame as usize).min(decoded);
                let count = (decoded - first).min(command.frame_count as usize);
                converter
                    .input
                    .extend_from_slice(&pcm_scratch[first * channels..(first + count) * channels]);
                count
            }
            None => {
                let chunks = bytes.as_chunks::<4>().0;
                let count = chunks.len() / channels;
                converter.input.reserve(count * channels);
                if connection.options & DEINTERLEAVED_INPUT != 0 && channels == 2 {
                    for i in 0..count {
                        converter.input.push(f32::from_le_bytes(chunks[i]));
                        converter.input.push(f32::from_le_bytes(chunks[count + i]));
                    }
                } else {
                    converter.input.extend(
                        chunks[..count * channels]
                            .iter()
                            .map(|b| f32::from_le_bytes(*b)),
                    );
                }
                count
            }
        };
        let used = converter.run(command.target_pitch, command.pitch_ramp);
        let used_here = used.min(unconverted_before + added_frames);

        let chunk = connection.chunk;
        let deinterleaved = connection.options & DEINTERLEAVED_OUTPUT != 0 && channels == 2;
        let ready = converter.output.len() / channels;
        let flush = command.id.options & FLUSH != 0;
        let mut give = if ready >= chunk {
            chunk
        } else if flush {
            ready
        } else {
            0
        };

        let room = output_length as usize / 4;
        give = give.min(if deinterleaved {
            room.saturating_sub(chunk).min(chunk)
        } else {
            room / channels
        });
        // SAFETY: inside app output buffer of `output_length` bytes

        let write = |at: usize, v: f32| unsafe {
            output
                .add(at * 4)
                .cast::<[u8; 4]>()
                .write_unaligned(v.to_le_bytes())
        };
        {
            let mut drain = converter.output.drain(..give * channels);
            if deinterleaved {
                for i in 0..give {
                    if let (Some(l), Some(r)) = (drain.next(), drain.next()) {
                        write(i, l);
                        write(chunk + i, r);
                    }
                }
            } else {
                for (idx, sample) in drain.enumerate() {
                    write(idx, sample);
                }
            }
        }
        let left = converter.output.len() / channels;
        result.frames = give as u32;
        result.output_length = match (give, deinterleaved) {
            (0, _) => 0,
            (_, true) => ((chunk + give) * 4) as u32,
            _ => (give * channels * 4) as u32,
        };
        result.pitch = converter.pitch;
        result.state = (u32::from(give > 0) * OUTPUT_READY)
            | if left >= chunk {
                MORE_OUTPUT_AVAILABLE
            } else {
                NEED_MORE_INPUT
            };

        let kept = (converter.input.len() / channels) as u64;
        result.state_data = (left as u64).min(0xffff)
            | (used_here as u64).min(0xffff) << 16
            | kept.min(0xffff) << 48;
    }
}


pub(in crate::Runtime::Modules::Apu) const OUTPUT_READY: u32 = 1;

pub(in crate::Runtime::Modules::Apu) const NEED_MORE_INPUT: u32 = 2;

pub(in crate::Runtime::Modules::Apu) const MORE_OUTPUT_AVAILABLE: u32 = 4;


pub(in crate::Runtime::Modules::Apu) const PITCHES: std::ops::RangeInclusive<f32> = 0.125..=8.0;


pub(in crate::Runtime::Modules::Apu) struct Converter {
    pub(in crate::Runtime::Modules::Apu) channels: usize,
    pub(in crate::Runtime::Modules::Apu) start_pitch: f32,
    pub(in crate::Runtime::Modules::Apu) pitch: f32,

    pub(in crate::Runtime::Modules::Apu) input: Vec<f32>,
    pub(in crate::Runtime::Modules::Apu) pos: f64,

    pub(in crate::Runtime::Modules::Apu) output: VecDeque<f32>,
}


pub(in crate::Runtime::Modules::Apu) fn clamp_pitch(pitch: f32) -> f32 {
    if pitch.is_finite() {
        pitch.clamp(*PITCHES.start(), *PITCHES.end())
    } else {
        1.0
    }
}


impl Converter {
    pub(in crate::Runtime::Modules::Apu) fn new(channels: usize, start_pitch: f32) -> Converter {
        let start_pitch = clamp_pitch(start_pitch);
        Converter {
            channels,
            start_pitch,
            pitch: start_pitch,
            input: Vec::new(),
            pos: 0.0,
            output: VecDeque::new(),
        }
    }

    pub(in crate::Runtime::Modules::Apu) fn reset(&mut self) {
        self.restart(self.start_pitch);
    }

    pub(in crate::Runtime::Modules::Apu) fn restart(&mut self, start_pitch: f32) {
        let start_pitch = clamp_pitch(start_pitch);
        self.start_pitch = start_pitch;
        self.pitch = start_pitch;
        self.pos = 0.0;
        self.input.clear();
        self.output.clear();
    }

    pub(in crate::Runtime::Modules::Apu) fn run(&mut self, target: f32, ramp: f32) -> usize {
        let channels = self.channels;
        let frames = self.input.len() / channels;
        let target = if target.is_finite() {
            target.clamp(*PITCHES.start(), *PITCHES.end())
        } else {
            self.pitch
        };
        let ramp = ramp.abs();
        while (self.pos as usize) + 1 < frames {
            let i = self.pos as usize;
            let t = (self.pos - i as f64) as f32;
            for c in 0..channels {
                let (a, b) = (
                    self.input[i * channels + c],
                    self.input[(i + 1) * channels + c],
                );
                self.output.push_back(a + (b - a) * t);
            }
            self.pos += f64::from(self.pitch);

            self.pitch = if ramp == 0.0 {
                target
            } else if self.pitch < target {
                (self.pitch + ramp).min(target)
            } else {
                (self.pitch - ramp).max(target)
            };
        }
        let used = (self.pos as usize).min(frames);
        self.input.drain(..used * channels);
        self.pos -= used as f64;
        used
    }
}



pub(in crate::Runtime::Modules::Apu) fn process(
    decoder: &mut OpusDecoder,
    options: u32,
    command: &Process,
    result: &mut ApuResult,
    pcm_scratch: &mut Vec<f32>,
) {
    let channels = decoder.channels();
    let (input, input_length) = (command.input, command.input_length);
    let (output, output_length) = (command.output, command.output_length);
    result.input = input;
    result.input_length = input_length;
    result.output = output;
    if input.is_null() || output.is_null() || input_length == 0 {
        result.error = E_INVALIDARG;
        return;
    }
    // SAFETY: app packet in its connection memory.
    let packet = unsafe { std::slice::from_raw_parts(input, input_length as usize) };
    let needed = MAX_FRAMES * channels;
    if pcm_scratch.len() < needed {
        pcm_scratch.resize(needed, 0.0);
    }
    let decoded = match decoder.decode(packet, MAX_FRAMES, &mut pcm_scratch[..needed]) {
        Ok(n) => n,
        Err(_) => {
            result.error = BAD_PACKET;
            return;
        }
    };
    let first = (command.first_frame as usize).min(decoded);
    let frames = (decoded - first)
        .min(command.frame_count as usize)
        .min(output_length as usize / (4 * channels));
    let kept = &pcm_scratch[first * channels..(first + frames) * channels];
    let bytes = frames * channels * 4;
    if bytes > 0 {
        // SAFETY: `output` is non-null and holds at least `bytes <= output_length` bytes;

        let out = unsafe { std::slice::from_raw_parts_mut(output, bytes) };
        if options & DEINTERLEAVED_OUTPUT != 0 && channels == 2 {
            let (left, right) = out.split_at_mut(frames * 4);
            let (left, _) = left.as_chunks_mut::<4>();
            let (right, _) = right.as_chunks_mut::<4>();
            for (i, frame) in kept.as_chunks::<2>().0.iter().enumerate() {
                left[i] = frame[0].to_le_bytes();
                right[i] = frame[1].to_le_bytes();
            }
        } else {
            for (dst, &sample) in out.as_chunks_mut::<4>().0.iter_mut().zip(kept) {
                *dst = sample.to_le_bytes();
            }
        }
    }
    result.frames = frames as u32;
    result.output_length = bytes as u32;
}


pub extern "system" fn XApuDequeueResult(handle: *mut Connection, out: *mut ApuResult) -> HRESULT {
    if handle.is_null() || out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: a connection from `XApuConnect`.
    let connection = unsafe { &*handle };
    if (connection.counts.load(Ordering::Acquire) as u32) == 0 {
        return PENDING_RESULTS;
    }
    let mut state = lock(connection);
    let Some(result) = state.results.pop_front() else {
        return PENDING_RESULTS;
    };
    let stream = result.id.stream as usize;
    state.queued[stream] -= 1;
    state.dequeued = state.dequeued.wrapping_add(1);
    connection.counts.store(
        pack_counts(state.dequeued, state.results.len()),
        Ordering::Release,
    );
    drop(state);
    // SAFETY: the title passes room for one result.
    unsafe { out.write_unaligned(result) };
    S_OK
}


pub extern "system" fn XApuGetResultCount(handle: *mut Connection, total: *mut u32) -> u32 {
    if handle.is_null() {
        return 0;
    }
    // SAFETY: a connection from `XApuConnect`.
    let connection = unsafe { &*handle };
    let packed = connection.counts.load(Ordering::Acquire);
    if !total.is_null() {
        // SAFETY: optional out parameter.
        unsafe { total.write((packed >> 32) as u32) };
    }
    packed as u32
}


pub(crate) fn module() -> HleModule {
    HleModule {
        name: "apu",
        dlls: &["xapu.dll"],
        exports: vec![
            hle_export!(XApuConnect),
            hle_export!(XApuDisconnect),
            hle_export!(XApuEnqueueCommand),
            hle_export!(XApuDequeueResult),
            hle_export!(XApuGetResultCount),
        ],
    }
}


#[cfg(test)]
pub(in crate::Runtime::Modules::Apu) mod Abi {
    use super::*;

    #[test]
    fn layouts_match_the_console() {
        assert_layout!(ConnectInput, 24, {
            process: 0, streams: 4, commands_per_stream: 8, memory: 12, frames_per_output: 16, options: 20,
        });
        assert_layout!(ConnectOutput, 16, { memory: 0, result_event: 8 });
        assert_layout!(CommandId, 24, { kind: 0, stream: 4, sequence: 8, options: 12, context: 16 });
        assert_layout!(Activate, 56, {
            id: 0, channels: 24, init_length: 28, init: 32, start_pitch: 40, processing_length: 44,
            processing: 48,
        });
        assert_layout!(Process, 64, {
            id: 0, pitch_ramp: 24, target_pitch: 28, first_frame: 32, frame_count: 36,
            input_length: 40, input: 44, output_length: 52, output: 56,
        });
        assert_layout!(ApuResult, 80, {
            id: 0, state: 24, state_data: 28, usec: 36, error: 44, frames: 48, output_length: 52,
            output: 56, pitch: 64, input_length: 68, input: 72,
        });
    }
}
