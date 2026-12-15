use super::*;

pub(in crate::Runtime::Modules::DirectStorage) fn queue(this: QueueRef, command: Command) {
    // SAFETY: a queue we created and the title still holds.
    let id = unsafe { &*this }.state.id;
    let Some(scheduler) = scheduler() else {
        return;
    };
    let mut lanes = scheduler.lock();
    loop {
        let Some(lane) = lanes.lanes.get(&id).filter(|l| !l.closed) else {
            return;
        };

        if lane.entries() + 1 < lane.capacity.max(2) {
            break;
        }

        if !lane.unsubmitted.is_empty() {
            let added = lanes.submit(id);
            scheduler.wake_workers(added, lanes.idle_workers);
            continue;
        }
        lanes.finished_waiters += 1;
        lanes = scheduler
            .finished
            .wait(lanes)
            .unwrap_or_else(|e| e.into_inner());
        lanes.finished_waiters -= 1;
    }
    let Lanes {
        lanes: queues,
        destinations,
        ..
    } = &mut *lanes;
    let Some(lane) = queues.get_mut(&id) else {
        return;
    };
    if let Command::Read(r, _) = &command {
        destinations.add(r.address_destination());
    }
    lane.unsubmitted.push(command);
}

pub(in crate::Runtime::Modules::DirectStorage) extern "system" fn submit(this: QueueRef) {
    let _zone = crate::Profiling::zone!("dstorage: the title submits");
    // SAFETY: as above.
    let id = unsafe { &*this }.state.id;
    let Some(scheduler) = scheduler() else {
        return;
    };
    let (added, idle) = {
        let mut lanes = scheduler.lock();
        let pending = lanes.lanes.get(&id).map_or(0, |l| l.unsubmitted.len());
        tracing::trace!(commands = pending, "dstorage: submit");
        let added = lanes.submit(id);
        (added, lanes.idle_workers)
    };
    scheduler.wake_workers(added, idle);
}

pub(in crate::Runtime::Modules::DirectStorage) extern "system" fn close(this: QueueRef) {
    // SAFETY: as above.
    close_lane(unsafe { &*this }.state.id);
}

pub(in crate::Runtime::Modules::DirectStorage) fn fail(request: &Request, hr: HRESULT, why: &str) -> HRESULT {
    tracing::warn!(
        options = format_args!("{:#x}", request.options),
        offset = request.offset,
        source_size = request.source_size,
        destination_size = request.destination_size,
        intermediate_size = request.intermediate_size,
        tag = request.tag,
        name = text(request.name),
        hr = format_args!("{:#010x}", hr as u32),
        "dstorage: request failed: {why}"
    );
    if crate::System::DebugMode::is_enabled() {
        crate::System::DebugMode::log_storage_error(
            why,
            &format!(
                "hr={:#010x} options={:#x} src={} dst={} name={:?}",
                hr as u32,
                request.options,
                request.source_size,
                request.destination_size,
                text(request.name)
            ),
        );
    }
    hr
}

pub(in crate::Runtime::Modules::DirectStorage) fn execute(request: &Request, into: Option<&Destination>) -> Result<Served, HRESULT> {
    let _zone = crate::Profiling::zone!("dstorage: request", "{} B", request.destination_size);
    let options = request.options;
    let fail = |hr: HRESULT, why: &str| fail(request, hr, why);
    if options & PAGE_DESTINATION != 0 {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::error!(
                options = format_args!("{options:#x}"),
                destination_size = request.destination_size,
                name = text(request.name),
                "dstorage: requests that name their destination by physical pages are not supported: they fail \
                 with their destinations unwritten"
            );
        });
        return Err(E_NOTIMPL);
    }
    if options & !(ZLIB | BCPACK | MEMORY_SOURCE) != 0 {
        return Err(fail(E_NOTIMPL, "unsupported options"));
    }
    if request.source.is_null() || request.destination.is_null() {
        return Err(fail(E_INVALIDARG, "no source or destination"));
    }
    let bc = ((options & BCPACK) >> 1) as u8;
    let size = request.destination_size as usize;
    if options & (ZLIB | BCPACK) == 0 {
        if request.source_size > request.destination_size {
            return Err(fail(E_INVALIDARG, "source larger than destination"));
        }
        let size = request.source_size as usize;

        let bounce = options & MEMORY_SOURCE == 0;
        if bounce {
            let mut data = BufferPool::PooledBuf::take(size);
            read_into(request, &mut data).map_err(|hr| fail(hr, "reading the source"))?;
            return Stats::timed(Phase::Write, || {
                into_destination(request, into, size, |out| {
                    out.copy_from_slice(&data);
                    Ok(size)
                })
            })
            .map(|()| Served::Plain)
            .map_err(|hr| fail(hr, "copying"));
        }
        return Stats::timed(Phase::Write, || {
            into_destination(request, into, size, |out| {
                read_into(request, out).map(|()| size)
            })
        })
        .map(|()| Served::Plain)
        .map_err(|hr| fail(hr, "copying"));
    }
    let use_fast_bcpack = bc != 0 && bcpack_fast_enabled();
    let tables = if bc != 0 && !use_fast_bcpack {
        Some(bcpack_tables()?)
    } else {
        None
    };
    let fast_tables = if use_fast_bcpack {
        Some(fast_bcpack_tables()?)
    } else {
        None
    };

    let wanted = Store::wanted(request, file_id(request));
    let stored = wanted
        .as_ref()
        .and_then(|w| Stats::timed(Phase::Store, || w.get()));
    if let (Some(wanted), Some(stored)) = (&wanted, stored) {
        let bytes = stored.bytes();
        if Store::check() {
            let mut decoded = vec![0; size];
            let n = unpacked_source(request, bc)
                .and_then(|source| unpack(request, bc, tables, fast_tables, &source, &mut decoded))
                .ok();
            wanted.checked(request, bytes, n.map(|n| &decoded[..n]));
        }
        let n = bytes.len().min(size);
        Stats::timed(Phase::Write, || {
            into_destination(request, into, size, |out| {
                out[..n].copy_from_slice(&bytes[..n]);
                Ok(n)
            })
        })?;
        return Ok(Served::Stored);
    }
    let source = unpacked_source(request, bc)?;
    let mut kept = None;
    Stats::timed(Phase::Write, || {
        into_destination(request, into, size, |out| {
            let n = unpack(request, bc, tables, fast_tables, &source, out)?;
            if let Some(wanted) = &wanted {
                kept = Stats::timed(Phase::Store, || wanted.keep(&out[..n]));
            }
            Ok(n)
        })
    })?;
    if let (Some(wanted), Some(kept)) = (wanted, kept) {
        wanted.put(kept);
    }
    tracing::trace!(
        options = format_args!("{options:#x}"),
        offset = request.offset,
        size,
        "dstorage: request done"
    );
    Ok(Served::Decoded)
}

pub(in crate::Runtime::Modules::DirectStorage) fn file_id(request: &Request) -> Option<&Store::FileId> {
    if request.options & MEMORY_SOURCE != 0 {
        return None;
    }
    // SAFETY: a file object we created; the title keeps it open until the

    unsafe { &*request.source.cast::<Instance<File>>() }
        .state
        .id
        .as_ref()
}

pub(in crate::Runtime::Modules::DirectStorage) fn unpacked_source(request: &Request, bc: u8) -> Result<SourceBytes, HRESULT> {
    let source = read_source(request).map_err(|hr| fail(request, hr, "reading the source"))?;
    if bc != 0 && request.options & ZLIB != 0 {
        let mut packed = BufferPool::PooledBuf::take(request.intermediate_size as usize);
        let n = inflate(&source, &mut packed).map_err(|hr| fail(request, hr, "zlib"))?;
        packed.truncate(n);
        return Ok(SourceBytes::Pooled(packed));
    }
    Ok(source)
}

pub(in crate::Runtime::Modules::DirectStorage) fn unpack(
    request: &Request,
    bc: u8,
    tables: Option<&Tables>,
    fast_tables: Option<&BcPack::Fast::Tables>,
    source: &[u8],
    out: &mut [u8],
) -> Result<usize, HRESULT> {
    if let Some(ft) = fast_tables {
        let _zone = crate::Profiling::zone!("dstorage: bcpack");
        let block_bytes = if matches!(bc, 1 | 4) { 8 } else { 16 };
        let use_pipeline = out.len() / block_bytes >= BcPack::Fast::PIPELINE_MIN_BLOCKS;
        let res = Stats::timed(Phase::Unpack, || {
            if use_pipeline {
                BcPack::Fast::decode_pipelined(
                    bc,
                    source,
                    out,
                    ft,
                    BcPack::Fast::PIPELINE_MIN_BLOCKS,
                    try_dispatch_strip,
                )
            } else {
                BcPack::Fast::decode(bc, source, out, ft)
            }
        });
        return res
            .map(|()| out.len())
            .map_err(|e| fail(request, INVALID_DATA, &e.to_string()));
    }
    match tables {
        Some(tables) => {
            let _zone = crate::Profiling::zone!("dstorage: bcpack");
            Stats::timed(Phase::Unpack, || BcPack::decode(bc, source, out, tables))
                .map(|()| out.len())
                .map_err(|e| fail(request, INVALID_DATA, &e.to_string()))
        }
        None => inflate(source, out).map_err(|hr| fail(request, hr, "zlib")),
    }
}

pub(in crate::Runtime::Modules::DirectStorage) fn inflate(source: &[u8], out: &mut [u8]) -> Result<usize, HRESULT> {
    let _zone = crate::Profiling::zone!("dstorage: inflate");
    Stats::timed(Phase::Inflate, || inflate_into(source, out))
}

pub(in crate::Runtime::Modules::DirectStorage) fn inflate_into(source: &[u8], out: &mut [u8]) -> Result<usize, HRESULT> {
    thread_local! {
        static INFLATE: std::cell::RefCell<zlib_rs::Inflate> =
            std::cell::RefCell::new(zlib_rs::Inflate::new(true, 15));
    }
    INFLATE.with_borrow_mut(|state| {
        state.reset(true);

        let out_len = out.len();
        let mut scratch = [0u8; 1];
        let dest = if out_len == 0 { &mut scratch[..] } else { out };
        let (mut in_pos, mut out_pos) = (0usize, 0usize);
        let status = loop {
            match state.decompress(
                &source[in_pos..],
                &mut dest[out_pos..],
                zlib_rs::InflateFlush::Finish,
            ) {
                Ok(zlib_rs::Status::StreamEnd) => break Ok(zlib_rs::Status::StreamEnd),
                Ok(zlib_rs::Status::Ok) => {
                    let next_in = state.total_in() as usize;
                    let next_out = state.total_out() as usize;
                    if next_in == in_pos && next_out == out_pos {
                        break Ok(zlib_rs::Status::BufError);
                    }
                    in_pos = next_in;
                    out_pos = next_out;
                }
                other => break other,
            }
        };
        let written = state.total_out() as usize;
        match status {
            Ok(zlib_rs::Status::StreamEnd) if written <= out_len => Ok(written),
            other => {
                tracing::debug!(?other, "dstorage: zlib stream");
                Err(INVALID_DATA)
            }
        }
    })
}

pub(in crate::Runtime::Modules::DirectStorage) fn bcpack_tables() -> Result<&'static Tables, HRESULT> {
    static TABLES: OnceLock<Result<Tables, String>> = OnceLock::new();
    static WARNED: AtomicBool = AtomicBool::new(false);
    match TABLES.get_or_init(load_bcpack_tables) {
        Ok(tables) => Ok(tables),
        Err(why) if !WARNED.swap(true, Ordering::Relaxed) => {
            tracing::warn!("dstorage: BCPack requests fail: {why}");
            Err(E_NOTIMPL)
        }
        Err(_) => {
            tracing::trace!("dstorage: BCPack request failed: no tables");
            Err(E_NOTIMPL)
        }
    }
}

pub(in crate::Runtime::Modules::DirectStorage) fn load_bcpack_tables() -> Result<Tables, String> {
    Tables::builtin().map_err(|e| format!("the built-in BCPack tables: {e}"))
}

pub(in crate::Runtime::Modules::DirectStorage) fn fast_bcpack_tables() -> Result<&'static BcPack::Fast::Tables, HRESULT> {
    static TABLES: OnceLock<Result<BcPack::Fast::Tables, String>> = OnceLock::new();
    static WARNED: AtomicBool = AtomicBool::new(false);
    match TABLES.get_or_init(|| {
        tracing::info!(
            avx2 = BcPack::Fast::vector_lanes(),
            "dstorage: fast BCPack tables loaded"
        );
        BcPack::Fast::Tables::builtin().map_err(|e| format!("the built-in fast BCPack tables: {e}"))
    }) {
        Ok(tables) => Ok(tables),
        Err(why) if !WARNED.swap(true, Ordering::Relaxed) => {
            tracing::warn!("dstorage: fast BCPack requests fail: {why}");
            Err(E_NOTIMPL)
        }
        Err(_) => {
            tracing::trace!("dstorage: fast BCPack request failed: no tables");
            Err(E_NOTIMPL)
        }
    }
}

pub(in crate::Runtime::Modules::DirectStorage) fn read_source(request: &Request) -> Result<SourceBytes, HRESULT> {
    let _zone = crate::Profiling::zone!("dstorage: read the source");
    let size = request.source_size as usize;
    if request.options & MEMORY_SOURCE != 0 {
        // SAFETY: app source holds `size` bytes until completion.
        let bytes = unsafe { std::slice::from_raw_parts(request.source.cast(), size) };
        return Ok(SourceBytes::Borrowed(bytes));
    }
    let mut bytes = BufferPool::PooledBuf::take(size);
    read_into(request, &mut bytes)?;
    Ok(SourceBytes::Pooled(bytes))
}

pub(in crate::Runtime::Modules::DirectStorage) fn read_into(request: &Request, out: &mut [u8]) -> Result<(), HRESULT> {
    let _zone = crate::Profiling::zone!("dstorage: read");
    Stats::timed(Phase::Read, || read_from(request, out))
}

pub(in crate::Runtime::Modules::DirectStorage) struct OverlappedEvent(pub(in crate::Runtime::Modules::DirectStorage) windows_sys::Win32::Foundation::HANDLE);

impl OverlappedEvent {
    pub(in crate::Runtime::Modules::DirectStorage) fn new() -> std::io::Result<Self> {
        // SAFETY: manual-reset, initially non-signaled anonymous event.
        let handle = unsafe {
            windows_sys::Win32::System::Threading::CreateEventW(
                std::ptr::null(),
                1,
                0,
                std::ptr::null(),
            )
        };
        if handle.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        Ok(Self(handle))
    }
}

impl Drop for OverlappedEvent {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: event handle owned by this thread-local wrapper.
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.0);
            }
        }
    }
}

pub(in crate::Runtime::Modules::DirectStorage) fn read_overlapped(file: &std::fs::File, out: &mut [u8], offset: u64) -> std::io::Result<usize> {
    use windows_sys::Win32::Foundation::{ERROR_HANDLE_EOF, ERROR_IO_PENDING, GetLastError};
    use windows_sys::Win32::Storage::FileSystem::ReadFile;
    use windows_sys::Win32::System::IO::{
        GetOverlappedResult, OVERLAPPED, OVERLAPPED_0, OVERLAPPED_0_0,
    };

    if out.is_empty() {
        return Ok(0);
    }
    thread_local! {
        static EVENT: std::cell::OnceCell<OverlappedEvent> = const { std::cell::OnceCell::new() };
    }
    let event = EVENT.with(
        |cell| -> std::io::Result<windows_sys::Win32::Foundation::HANDLE> {
            if let Some(ev) = cell.get() {
                return Ok(ev.0);
            }
            let ev = OverlappedEvent::new()?;
            let raw = ev.0;
            let _ = cell.set(ev);
            Ok(raw)
        },
    )?;

    let to_read = out.len().min(64 << 20) as u32;
    let mut ov = OVERLAPPED {
        Internal: 0,
        InternalHigh: 0,
        Anonymous: OVERLAPPED_0 {
            Anonymous: OVERLAPPED_0_0 {
                Offset: offset as u32,
                OffsetHigh: (offset >> 32) as u32,
            },
        },
        hEvent: event,
    };
    let handle = file.as_raw_handle() as windows_sys::Win32::Foundation::HANDLE;
    let mut transferred: u32 = 0;
    // SAFETY: `handle` is a live `FILE_FLAG_OVERLAPPED` file handle, `out` has

    let ok = unsafe {
        ReadFile(
            handle,
            out.as_mut_ptr(),
            to_read,
            std::ptr::null_mut(),
            &mut ov,
        )
    };
    if ok == 0 {
        let err = unsafe { GetLastError() };
        if err == ERROR_HANDLE_EOF {
            return Ok(0);
        }
        if err != ERROR_IO_PENDING {
            return Err(std::io::Error::from_raw_os_error(err as i32));
        }
    }
    // SAFETY: `ov` was just submitted to `ReadFile` on `handle`; blocking wait

    let done = unsafe { GetOverlappedResult(handle, &ov, &mut transferred, 1) };
    if done == 0 {
        let err = unsafe { GetLastError() };
        if err == ERROR_HANDLE_EOF {
            return Ok(transferred as usize);
        }
        return Err(std::io::Error::from_raw_os_error(err as i32));
    }
    Ok(transferred as usize)
}

pub(in crate::Runtime::Modules::DirectStorage) fn read_from(request: &Request, out: &mut [u8]) -> Result<(), HRESULT> {
    if request.options & MEMORY_SOURCE != 0 {
        // SAFETY: app source holds `out.len()` bytes until completion.
        out.copy_from_slice(unsafe {
            std::slice::from_raw_parts(request.source.cast(), out.len())
        });
        return Ok(());
    }
    // SAFETY: a file object we created; the title keeps it open.
    let file = &unsafe { &*request.source.cast::<Instance<File>>() }
        .state
        .file;
    let mut done = 0;
    loop {
        if done == out.len() {
            break Ok(());
        }
        match read_overlapped(file, &mut out[done..], request.offset + done as u64) {
            Ok(0) => break Err(END_OF_FILE),
            Ok(n) => done += n,
            Err(error) => break Err(from_win32(&error)),
        }
    }
}

pub(in crate::Runtime::Modules::DirectStorage) fn into_destination(
    request: &Request,
    into: Option<&Destination>,
    len: usize,
    fill: impl FnOnce(&mut [u8]) -> Result<usize, HRESULT>,
) -> Result<(), HRESULT> {
    let _zone = crate::Profiling::zone!("dstorage: into the destination");
    match into {
        Some(Destination::Title) => {}
        Some(Destination::Buffer(_)) => {
            // SAFETY: the buffer holds the request's `destination_size`

            let out =
                unsafe { std::slice::from_raw_parts_mut(request.destination.cast::<u8>(), len) };
            return fill(out).map(drop);
        }

        Some(Destination::Refused) | None => return Err(E_INVALIDARG),
    }

    crate::Graphics::kernel_write_begins(request.destination as usize, len);
    // SAFETY: app destination holds `destination_size` bytes, at

    let out = unsafe { std::slice::from_raw_parts_mut(request.destination.cast::<u8>(), len) };
    let done = fill(out);

    crate::Graphics::kernel_wrote(request.destination as usize, len);
    done.map(drop)
}

pub(in crate::Runtime::Modules::DirectStorage) static QUEUE_VTABLE: Methods<12> = Methods([
    missing::<0> as *const (),
    add_ref_instance::<Queue> as *const (),
    release::<Queue> as *const (),
    enqueue_request as *const (),
    enqueue_status as *const (),
    missing::<5> as *const (),
    submit as *const (),
    missing::<7> as *const (),
    close as *const (),
    missing::<9> as *const (),
    missing::<10> as *const (),
    missing::<11> as *const (),
]);

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "dstorage",
        dlls: &["xcrdapi.dll"],
        exports: vec![hle_export!(DStorageGetFactory)],
    }
}
