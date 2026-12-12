use super::*;

pub(in crate::Runtime::Modules::Apu) const E_NOTIMPL: HRESULT = 0x8000_4001_u32 as i32;

pub(in crate::Runtime::Modules::Apu) const E_OUTOFMEMORY: HRESULT = 0x8007_000E_u32 as i32;

pub(in crate::Runtime::Modules::Apu) const QUEUE_FULL: HRESULT = 0x8AC8_1000_u32 as i32;


pub(crate) const PENDING_RESULTS: HRESULT = 0x8AC8_1001_u32 as i32;

pub(in crate::Runtime::Modules::Apu) const INVALID_COMMAND: HRESULT = 0x8AC8_1002_u32 as i32;

pub(in crate::Runtime::Modules::Apu) const INVALID_STREAM: HRESULT = 0x8AC8_1003_u32 as i32;

pub(in crate::Runtime::Modules::Apu) const ALREADY_ACTIVE: HRESULT = 0x8AC8_1005_u32 as i32;

pub(in crate::Runtime::Modules::Apu) const BAD_PACKET: HRESULT = 0x8AC8_1008_u32 as i32;


pub(in crate::Runtime::Modules::Apu) const DECODE_OPUS: u32 = 1;

pub(in crate::Runtime::Modules::Apu) const DECODE_CONVERT_OPUS: u32 = 2;

pub(in crate::Runtime::Modules::Apu) const CONVERT_PCM: u32 = 3;


pub(in crate::Runtime::Modules::Apu) const ACTIVATE: u32 = 1;

pub(in crate::Runtime::Modules::Apu) const DEACTIVATE: u32 = 2;

pub(in crate::Runtime::Modules::Apu) const PROCESS: u32 = 3;

pub(in crate::Runtime::Modules::Apu) const NOTIFY: u32 = 4;

pub(in crate::Runtime::Modules::Apu) const RESET: u32 = 5;


pub(in crate::Runtime::Modules::Apu) const SIGNAL: u32 = 1;

pub(in crate::Runtime::Modules::Apu) const FLUSH: u32 = 2;

pub(in crate::Runtime::Modules::Apu) const RESET_DECODER: u32 = 4;


pub(in crate::Runtime::Modules::Apu) const DEINTERLEAVED_INPUT: u32 = 2;

pub(in crate::Runtime::Modules::Apu) const DEINTERLEAVED_OUTPUT: u32 = 4;

pub(in crate::Runtime::Modules::Apu) const RESULT_EVENT: u32 = 8;


pub(in crate::Runtime::Modules::Apu) const MAX_FRAMES: usize = 5760;


pub(in crate::Runtime::Modules::Apu) const SPARE_STREAM_CAP: usize = 64;


#[repr(C)]
pub struct ConnectInput {
    pub(in crate::Runtime::Modules::Apu) process: u32,
    pub(in crate::Runtime::Modules::Apu) streams: u32,
    pub(in crate::Runtime::Modules::Apu) commands_per_stream: u32,
    pub(in crate::Runtime::Modules::Apu) memory: u32,
    pub(in crate::Runtime::Modules::Apu) frames_per_output: u32,
    pub(in crate::Runtime::Modules::Apu) options: u32,
}


#[repr(C)]
pub struct ConnectOutput {
    pub(in crate::Runtime::Modules::Apu) memory: *mut c_void,
    pub(in crate::Runtime::Modules::Apu) result_event: HANDLE,
}


#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct CommandId {
    pub(in crate::Runtime::Modules::Apu) kind: u32,
    pub(in crate::Runtime::Modules::Apu) stream: u32,
    pub(in crate::Runtime::Modules::Apu) sequence: u32,
    pub(in crate::Runtime::Modules::Apu) options: u32,
    pub(in crate::Runtime::Modules::Apu) context: u64,
}


#[repr(C, packed)]
#[derive(Clone, Copy)]
pub(in crate::Runtime::Modules::Apu) struct Activate {
    pub(in crate::Runtime::Modules::Apu) id: CommandId,
    pub(in crate::Runtime::Modules::Apu) channels: u32,
    pub(in crate::Runtime::Modules::Apu) init_length: u32,
    pub(in crate::Runtime::Modules::Apu) init: *const c_void,
    pub(in crate::Runtime::Modules::Apu) start_pitch: f32,
    pub(in crate::Runtime::Modules::Apu) processing_length: u32,
    pub(in crate::Runtime::Modules::Apu) processing: *mut c_void,
}


#[repr(C, packed)]
#[derive(Clone, Copy)]
pub(in crate::Runtime::Modules::Apu) struct Process {
    pub(in crate::Runtime::Modules::Apu) id: CommandId,
    pub(in crate::Runtime::Modules::Apu) pitch_ramp: f32,
    pub(in crate::Runtime::Modules::Apu) target_pitch: f32,
    pub(in crate::Runtime::Modules::Apu) first_frame: u32,
    pub(in crate::Runtime::Modules::Apu) frame_count: u32,
    pub(in crate::Runtime::Modules::Apu) input_length: u32,
    pub(in crate::Runtime::Modules::Apu) input: *const u8,
    pub(in crate::Runtime::Modules::Apu) output_length: u32,
    pub(in crate::Runtime::Modules::Apu) output: *mut u8,
}


#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct ApuResult {
    pub(in crate::Runtime::Modules::Apu) id: CommandId,
    pub(in crate::Runtime::Modules::Apu) state: u32,
    pub(in crate::Runtime::Modules::Apu) state_data: u64,
    pub(in crate::Runtime::Modules::Apu) usec: u64,
    pub(in crate::Runtime::Modules::Apu) error: HRESULT,
    pub(in crate::Runtime::Modules::Apu) frames: u32,
    pub(in crate::Runtime::Modules::Apu) output_length: u32,
    pub(in crate::Runtime::Modules::Apu) output: *mut u8,
    pub(in crate::Runtime::Modules::Apu) pitch: f32,
    pub(in crate::Runtime::Modules::Apu) input_length: u32,
    pub(in crate::Runtime::Modules::Apu) input: *const u8,
}


// SAFETY: the raw pointers are title addresses carried through, never

unsafe impl Send for ApuResult {}


#[inline]
pub(in crate::Runtime::Modules::Apu) fn pack_counts(dequeued: u32, pending: usize) -> u64 {
    (u64::from(dequeued) << 32) | u64::from(pending as u32)
}


pub struct Connection {
    pub(in crate::Runtime::Modules::Apu) memory: *mut u8,
    pub(in crate::Runtime::Modules::Apu) layout: Layout,
    pub(in crate::Runtime::Modules::Apu) event: HANDLE,
    pub(in crate::Runtime::Modules::Apu) options: u32,
    pub(in crate::Runtime::Modules::Apu) per_stream: u32,

    pub(in crate::Runtime::Modules::Apu) process: u32,
    pub(in crate::Runtime::Modules::Apu) chunk: usize,

    pub(in crate::Runtime::Modules::Apu) counts: AtomicU64,
    pub(in crate::Runtime::Modules::Apu) stream_count: usize,
    pub(in crate::Runtime::Modules::Apu) state: Mutex<State>,
    /// The decoders: taken by whoever runs the commands (the worker when
    /// apu async is on, else the title's thread in the call).
    pub(in crate::Runtime::Modules::Apu) work: Mutex<Work>,
    /// Wakes the worker when a command is queued or the connection ends.
    pub(in crate::Runtime::Modules::Apu) wake: Condvar,
    pub(in crate::Runtime::Modules::Apu) worker: Mutex<Option<std::thread::JoinHandle<()>>>,
}


pub(in crate::Runtime::Modules::Apu) struct State {
    pub(in crate::Runtime::Modules::Apu) queued: Vec<u32>,
    pub(in crate::Runtime::Modules::Apu) results: VecDeque<ApuResult>,
    pub(in crate::Runtime::Modules::Apu) commands: u32,
    pub(in crate::Runtime::Modules::Apu) dequeued: u32,
    /// Commands taken but not run yet (asynchronous mode).
    pub(in crate::Runtime::Modules::Apu) pending: VecDeque<Cmd>,
    pub(in crate::Runtime::Modules::Apu) stop: bool,
}


pub(in crate::Runtime::Modules::Apu) struct Work {
    pub(in crate::Runtime::Modules::Apu) streams: Vec<Option<Stream>>,
    pub(in crate::Runtime::Modules::Apu) spare: Vec<Stream>,
    pub(in crate::Runtime::Modules::Apu) pcm_scratch: Vec<f32>,
}


/// A command as the title gave it, copied at the call (the hardware reads it
/// then too); the buffers it names stay the title's until their result.
#[derive(Clone, Copy)]
pub(in crate::Runtime::Modules::Apu) enum Cmd {
    Activate(Activate),
    Process(Process),
    Other(CommandId),
}


// SAFETY: title addresses carried through, used as the hardware would.
unsafe impl Send for Cmd {}


impl Cmd {
    pub(in crate::Runtime::Modules::Apu) fn id(&self) -> CommandId {
        match self {
            Cmd::Activate(a) => a.id,
            Cmd::Process(p) => p.id,
            Cmd::Other(id) => *id,
        }
    }
}


pub(in crate::Runtime::Modules::Apu) fn lock(c: &Connection) -> std::sync::MutexGuard<'_, State> {
    c.state.lock().unwrap_or_else(|e| e.into_inner())
}


pub(in crate::Runtime::Modules::Apu) fn lock_work(c: &Connection) -> std::sync::MutexGuard<'_, Work> {
    c.work.lock().unwrap_or_else(|e| e.into_inner())
}


pub(in crate::Runtime::Modules::Apu) struct Shared(pub(in crate::Runtime::Modules::Apu) *const Connection);

// SAFETY: the connection outlives its worker (joined before it is freed).
unsafe impl Send for Shared {}


pub(in crate::Runtime::Modules::Apu) fn worker(shared: Shared) {
    // Denormals flushed to zero on this thread of ours alone: the decoders'
    // filters decay into them on quiet streams, where each costs about a
    // hundred cycles; far below anything audible.
    // SAFETY: MXCSR of this thread; FTZ (bit 15) and DAZ (bit 6).
    #[allow(deprecated)]
    unsafe {
        use std::arch::x86_64::{_mm_getcsr, _mm_setcsr};
        _mm_setcsr(_mm_getcsr() | 0x8040);
    }
    // SAFETY: see `Shared`.
    let connection = unsafe { &*shared.0 };
    loop {
        let cmd = {
            let mut state = lock(connection);
            loop {
                if let Some(cmd) = state.pending.pop_front() {
                    break cmd;
                }
                if state.stop {
                    return;
                }
                state = connection
                    .wake
                    .wait(state)
                    .unwrap_or_else(|e| e.into_inner());
            }
        };
        let (result, dropped) = {
            let mut work = lock_work(connection);
            run(connection, &mut work, &cmd)
        };
        finish(connection, result);
        drop(dropped);
    }
}


/// Runs one command on the decoders; the stream it let go, if any, is
/// returned to be dropped outside the locks.
pub(in crate::Runtime::Modules::Apu) fn run(connection: &Connection, work: &mut Work, cmd: &Cmd) -> (ApuResult, Option<Stream>) {
    let id = cmd.id();
    let stream = id.stream as usize;
    let mut result = ApuResult {
        id,
        state: 0,
        state_data: 0,
        usec: 0,
        error: S_OK,
        frames: 0,
        output_length: 0,
        output: std::ptr::null_mut(),
        pitch: 1.0,
        input_length: 0,
        input: std::ptr::null(),
    };
    let Work {
        streams,
        spare,
        pcm_scratch,
    } = work;
    let slot = &mut streams[stream];
    let mut dropped_stream: Option<Stream> = None;
    match (id.kind, cmd) {
        (ACTIVATE, Cmd::Activate(activate)) => {
            let (channels, start_pitch) = (activate.channels, activate.start_pitch);
            tracing::debug!(
                stream,
                channels,
                process = connection.process,
                "audio stream activated"
            );
            result.error = if slot.is_some() {
                ALREADY_ACTIVE
            } else if let Some(at) = spare
                .iter()
                .rposition(|s| s.channels() == channels as usize)
            {
                let mut s = spare.swap_remove(at);
                s.restart(start_pitch);
                *slot = Some(s);
                S_OK
            } else {
                match Stream::new(connection.process, channels, start_pitch) {
                    Some(s) => {
                        *slot = Some(s);
                        S_OK
                    }
                    None => {
                        tracing::warn!(
                            stream,
                            channels,
                            process = connection.process,
                            "audio decoder: a stream of these channels is not taken"
                        );
                        E_INVALIDARG
                    }
                }
            };
        }
        (DEACTIVATE, _) => {
            if let Some(s) = slot.take() {
                if spare.len() < SPARE_STREAM_CAP {
                    spare.push(s);
                } else {
                    dropped_stream = Some(s);
                }
            }
        }
        (RESET, _) => {
            if let Some(s) = slot {
                s.reset(id.options & RESET_DECODER != 0);
            }
        }
        (PROCESS, Cmd::Process(command)) => {
            match slot {
                Some(Stream {
                    decoder: Some(d),
                    converter: None,
                    ..
                }) => {
                    process(d, connection.options, command, &mut result, pcm_scratch);
                }
                Some(s) => s.convert(connection, command, &mut result, pcm_scratch),
                None => result.error = INVALID_STREAM,
            }
        }
        _ => {}
    }
    report(&id, connection.process, &result);
    (result, dropped_stream)
}


/// Publishes a command's result and signals it when asked.
pub(in crate::Runtime::Modules::Apu) fn finish(connection: &Connection, result: ApuResult) {
    let signal = result.id.options & SIGNAL != 0;
    {
        let mut state = lock(connection);
        state.results.push_back(result);
        connection
            .counts
            .store(pack_counts(state.dequeued, state.results.len()), Ordering::Release);
    }
    if signal && !connection.event.is_null() {
        // SAFETY: our event.
        unsafe { SetEvent(connection.event) };
    }
}


pub extern "system" fn XApuConnect(
    input: *const ConnectInput,
    output: *mut ConnectOutput,
    handle: *mut *mut Connection,
) -> HRESULT {
    if input.is_null() || output.is_null() || handle.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: checked non-null.
    let input = unsafe { &*input };
    if !(1..=500).contains(&input.streams)
        || !(1..=16).contains(&input.commands_per_stream)
        || input.memory == 0
    {
        return E_INVALIDARG;
    }

    match (input.process, input.frames_per_output) {
        (DECODE_OPUS, 0) => {}
        (DECODE_CONVERT_OPUS | CONVERT_PCM, 256 | 480 | 512 | 960 | 1024) => {}
        (DECODE_OPUS | DECODE_CONVERT_OPUS | CONVERT_PCM, _) => return E_INVALIDARG,
        (process, _) => {
            tracing::warn!(process, "audio decoder: unknown processing kind");
            return E_NOTIMPL;
        }
    }
    let Ok(layout) = Layout::from_size_align(input.memory as usize, 16) else {
        return E_INVALIDARG;
    };
    // SAFETY: non-zero size.
    let memory = unsafe { std::alloc::alloc_zeroed(layout) };
    if memory.is_null() {
        return E_OUTOFMEMORY;
    }
    let event = if input.options & RESULT_EVENT != 0 {
        // SAFETY: plain auto-reset event, no name.
        let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) };
        if event.is_null() {
            // SAFETY: allocated above with `layout`.
            unsafe { std::alloc::dealloc(memory, layout) };
            return E_OUTOFMEMORY;
        }
        event
    } else {
        std::ptr::null_mut()
    };
    let streams = input.streams as usize;
    tracing::info!(
        streams,
        memory = input.memory,
        options = input.options,
        "audio decoder connected"
    );
    let connection = Box::new(Connection {
        memory,
        layout,
        event,
        options: input.options,
        per_stream: input.commands_per_stream,
        process: input.process,
        chunk: input.frames_per_output as usize,
        counts: AtomicU64::new(0),
        stream_count: streams,
        state: Mutex::new(State {
            queued: vec![0; streams],
            results: VecDeque::with_capacity(streams * input.commands_per_stream as usize),
            commands: 0,
            dequeued: 0,
            pending: VecDeque::new(),
            stop: false,
        }),
        work: Mutex::new(Work {
            streams: (0..streams).map(|_| None).collect(),
            spare: Vec::with_capacity(streams.min(SPARE_STREAM_CAP)),
            pcm_scratch: if input.process == CONVERT_PCM {
                Vec::new()
            } else {
                vec![0f32; MAX_FRAMES * 2]
            },
        }),
        wake: Condvar::new(),
        worker: Mutex::new(None),
    });
    let raw: *const Connection = &*connection;
    // The decoder's commands run on a worker of their own, as on the console's
    // audio processor (Opus decoding was about a fifth of the title's busiest
    // thread in its call); without a worker they run in the call.
    let shared = Shared(raw);
    match std::thread::Builder::new()
        .name("SeriesEmuApu".into())
        .spawn(move || worker(shared))
    {
        Ok(h) => *connection.worker.lock().unwrap_or_else(|e| e.into_inner()) = Some(h),
        Err(error) => tracing::warn!(%error, "audio decoder: no worker, commands run in the call"),
    }
    // SAFETY: checked non-null.
    unsafe {
        output.write(ConnectOutput {
            memory: memory.cast(),
            result_event: event,
        });
        handle.write(Box::into_raw(connection));
    }
    S_OK
}


pub extern "system" fn XApuDisconnect(handle: *mut Connection) -> HRESULT {
    if handle.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: made by `XApuConnect`; disconnected once.
    let connection = unsafe { Box::from_raw(handle) };
    lock(&connection).stop = true;
    connection.wake.notify_all();
    let worker = connection.worker.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(worker) = worker {
        let _ = worker.join();
    }
    if !connection.event.is_null() {
        // SAFETY: our event.
        unsafe { CloseHandle(connection.event) };
    }
    // SAFETY: allocated in `XApuConnect` with this layout.
    unsafe { std::alloc::dealloc(connection.memory, connection.layout) };
    S_OK
}


pub extern "system" fn XApuEnqueueCommand(
    handle: *mut Connection,
    command: *const CommandId,
    total: *mut u32,
) -> HRESULT {
    if handle.is_null() || command.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: a connection from `XApuConnect`; every command starts with an id.
    let (connection, id) = unsafe { (&*handle, command.read_unaligned()) };
    let stream = id.stream as usize;
    if stream >= connection.stream_count {
        return INVALID_STREAM;
    }
    let cmd = match id.kind {
        // SAFETY: an activate command is this struct.
        ACTIVATE => Cmd::Activate(unsafe { command.cast::<Activate>().read_unaligned() }),
        // SAFETY: a process command is this struct.
        PROCESS => Cmd::Process(unsafe { command.cast::<Process>().read_unaligned() }),
        DEACTIVATE | RESET | NOTIFY => Cmd::Other(id),
        _ => return INVALID_COMMAND,
    };
    let on_worker = connection
        .worker
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_some();
    let total_commands = {
        let mut state = lock(connection);
        if state.queued[stream] >= connection.per_stream {
            return QUEUE_FULL;
        }
        state.queued[stream] += 1;
        state.commands = state.commands.wrapping_add(1);
        if on_worker {
            state.pending.push_back(cmd);
        }
        state.commands
    };
    if on_worker {
        connection.wake.notify_one();
    } else {
        let (result, dropped) = {
            let mut work = lock_work(connection);
            run(connection, &mut work, &cmd)
        };
        finish(connection, result);
        drop(dropped);
    }
    if !total.is_null() {
        // SAFETY: optional out parameter.
        unsafe { total.write(total_commands) };
    }
    S_OK
}


pub(in crate::Runtime::Modules::Apu) fn report(id: &CommandId, process: u32, result: &ApuResult) {
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    static DECODED: AtomicBool = AtomicBool::new(false);
    static REFUSED: AtomicU32 = AtomicU32::new(0);
    let (kind, stream, error) = (id.kind, id.stream, result.error);
    let (frames, bytes, input) = (result.frames, result.input_length, result.input);
    if error == S_OK {
        if kind == PROCESS && frames > 0 && !DECODED.swap(true, Ordering::Relaxed) {
            tracing::info!(
                process,
                frames,
                bytes,
                "audio decoder: first packet decoded"
            );
        }
        return;
    }
    if REFUSED.fetch_add(1, Ordering::Relaxed) >= 16 {
        return;
    }
    let head: Vec<u8> = if input.is_null() || bytes == 0 {
        Vec::new()
    } else {
        // SAFETY: app input in its connection memory, as decoded above.
        unsafe { std::slice::from_raw_parts(input, (bytes as usize).min(8)) }.to_vec()
    };
    tracing::warn!(
        kind,
        stream,
        process,
        error = format_args!("{error:#x}"),
        bytes,
        head = format_args!("{head:02x?}"),
        "audio decoder: command refused (the first 16 are logged)"
    );
}

