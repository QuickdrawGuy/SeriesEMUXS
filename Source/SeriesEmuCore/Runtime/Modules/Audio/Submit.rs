use super::*;

pub(in crate::Runtime::Modules::Audio) static ACP_METHODS: AcpMethods = AcpMethods {
    connect,
    disconnect,
    submit,
    pop_message,
    message_count,
    release,
    spare: [
        beyond::<0x30>,
        beyond::<0x38>,
        beyond::<0x40>,
        beyond::<0x48>,
        beyond::<0x50>,
        beyond::<0x58>,
        beyond::<0x60>,
        beyond::<0x68>,
    ],
};

pub(in crate::Runtime::Modules::Audio) fn state(this: *mut Acp) -> MutexGuard<'static, State> {
    // SAFETY: title code calls methods on the object `AcpHalCreate` made,

    lock(unsafe { &(*this).state })
}

pub(in crate::Runtime::Modules::Audio) extern "system" fn connect(this: *mut Acp, commands: u32, messages: u32) -> HRESULT {
    if commands == 0 {
        return E_INVALIDARG;
    }
    let mut state = state(this);
    state.connected = true;
    state.capacity = messages as usize;
    S_OK
}

pub(in crate::Runtime::Modules::Audio) extern "system" fn disconnect(this: *mut Acp) -> HRESULT {
    let mut state = state(this);
    if !state.connected {
        return E_FAIL;
    }
    state.post(DISCONNECTED, &[]);
    state.connected = false;
    // SAFETY: valid Acp pointer for the duration of this call.
    unsafe {
        (*this)
            .msg_count
            .store(state.messages.len() as u32, Ordering::Release)
    };
    S_OK
}

pub(in crate::Runtime::Modules::Audio) extern "system" fn submit(
    this: *mut Acp,
    command: u32,
    id: u64,
    _frame: u32,
    data: *const c_void,
    notification: u32,
) -> HRESULT {
    static SEEN: AtomicU64 = AtomicU64::new(0);
    if command < 64 {
        let bit = 1u64 << command;
        if SEEN.load(Ordering::Relaxed) & bit == 0
            && SEEN.fetch_or(bit, Ordering::Relaxed) & bit == 0
        {
            tracing::info!(command, "first coprocessor command of this kind");
        }
    }
    let word = |at: usize| -> Option<u32> {
        // SAFETY: the command's data starts with these u32 fields.
        (!data.is_null()).then(|| unsafe { data.cast::<u32>().add(at).read_unaligned() })
    };
    let is_acp_state_cmd = matches!(
        command,
        REGISTER_MESSAGES | UNREGISTER_MESSAGES | LOAD_FLOWGRAPH
    );
    if !is_acp_state_cmd {
        let _ = xma_command(command, word);
    }
    if is_acp_state_cmd || id != 0 {
        let mut state = state(this);
        match command {
            REGISTER_MESSAGES => state.mask |= word(0).unwrap_or(0),
            UNREGISTER_MESSAGES => state.mask &= !word(0).unwrap_or(0),
            LOAD_FLOWGRAPH => {
                let flowgraph = word(1).unwrap_or(0);
                state.post(FLOWGRAPH_COMPLETED, &flowgraph.to_le_bytes());
            }
            _ => {}
        }
        if id != 0 {
            let mut done = [0u8; 16];
            done[..4].copy_from_slice(&command.to_le_bytes());
            done[4..12].copy_from_slice(&id.to_le_bytes());
            done[12..].copy_from_slice(&state.frame().to_le_bytes());
            state.post(COMMAND_COMPLETED, &done);
        }
        let len = state.messages.len() as u32;
        // SAFETY: valid Acp pointer; updated under `state` lock to preserve

        unsafe { (*this).msg_count.store(len, Ordering::Release) };
        drop(state);
    }
    if notification != 0
        && let Some(word) = heap_unmap(notification)
    {
        // SAFETY: a u32 in a heap block, which the title reads as volatile.
        unsafe { word.cast::<u32>().write_volatile(1) };
    }
    S_OK
}

pub(in crate::Runtime::Modules::Audio) extern "system" fn pop_message(this: *mut Acp, out: *mut Message) -> bool {
    // SAFETY: valid Acp pointer for the duration of this call.
    if unsafe { (*this).msg_count.load(Ordering::Acquire) } == 0 {
        return false;
    }
    let mut st = state(this);
    let Some(message) = st.messages.pop_front() else {
        // SAFETY: valid Acp pointer; updated under `state` lock.
        unsafe { (*this).msg_count.store(0, Ordering::Release) };
        return false;
    };
    let len = st.messages.len() as u32;
    // SAFETY: valid Acp pointer; updated under `state` lock before releasing it.
    unsafe { (*this).msg_count.store(len, Ordering::Release) };
    drop(st);
    if !out.is_null() {
        // SAFETY: the title passes room for one message.
        unsafe { out.write_unaligned(message) };
    }
    true
}

pub(in crate::Runtime::Modules::Audio) extern "system" fn message_count(this: *mut Acp) -> u32 {
    // SAFETY: valid Acp pointer for the duration of this call.
    unsafe { (*this).msg_count.load(Ordering::Acquire) }
}

pub(in crate::Runtime::Modules::Audio) extern "system" fn release(this: *mut Acp) {
    // SAFETY: made by `AcpHalCreate` with `Box::into_raw`; released once.
    drop(unsafe { Box::from_raw(this) });
}

pub extern "system" fn AcpHalCreate(out: *mut *mut Acp) -> HRESULT {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let acp = Box::new(Acp {
        vtable: &ACP_METHODS,
        state: Mutex::new(State {
            connected: false,
            mask: 0,
            messages: VecDeque::new(),
            capacity: 0,
            dropped: 0,
            since: Instant::now(),
        }),
        msg_count: AtomicU32::new(0),
    });
    // SAFETY: checked non-null.
    unsafe { out.write(Box::into_raw(acp)) };
    S_OK
}

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "audio",
        dlls: &["acphal.dll"],
        exports: vec![
            hle_export!(AcpHalAllocateShapeContexts),
            hle_export!(AcpHalReleaseShapeContexts),
            hle_export!(AcpHalCreate),
            hle_export!(ApuAlloc),
            hle_export!(ApuCreateHeap),
            hle_export!(ApuFree),
            hle_export!(ApuHeapGetState),
            hle_export!(ApuIsVirtualAddressValid),
            hle_export!(ApuMapApuAddress),
            hle_export!(ApuMapVirtualAddress),
        ],
    }
}

#[cfg(test)]
pub(in crate::Runtime::Modules::Audio) mod Abi {
    use super::*;

    #[test]
    fn layouts_match_the_console() {
        assert_layout!(ShapeContexts, 96, { counts: 0, arrays: 24, apu: 72 });
        assert_layout!(Message, 28, { kind: 0, dropped: 4, usec: 8, data: 12 });
    }
}
