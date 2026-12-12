use super::*;

/// The manager seen by the last [`asking`], so [`hooked`] can zero the blur the
/// moment the layout is known even if no settings call follows.
pub(in crate::Runtime::Settings) static LIVE_MANAGER: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

/// Motion blur stays off whatever the title or its menu asks (every profile).
///
/// # Safety
///
/// `live_block` is the live `BLOCK_SIZE`-byte settings struct, on the thread
/// that owns it.
pub(in crate::Runtime::Settings) unsafe fn zero_blur(live_block: usize) {
    if live_block == 0 {
        return;
    }
    let live_block = live_block as *mut u8;
    // SAFETY: the live settings struct, by the caller.
    unsafe {
        let mb = live_block.add(0x56C);
        if mb.read() != 0 {
            mb.write(0);
        }
        let limit = live_block.add(0x570).cast::<f32>();
        if limit.read_unaligned() != 0.0 {
            limit.write_unaligned(0.0);
        }
        let scale = live_block.add(0x574).cast::<f32>();
        if scale.read_unaligned() != 0.0 {
            scale.write_unaligned(0.0);
        }
    }
}

pub unsafe fn asking(manager: usize) {
    // Motion blur stays off whatever the title or its menu asks (every profile),
    // on the first call and on every one after, whether or not the layout was
    // registered before this manager arrived.
    if manager != 0 {
        LIVE_MANAGER.store(manager, Ordering::Release);
        let mut cur_off = LIVE_CURRENT_AT.load(Ordering::Acquire);
        if cur_off == usize::MAX
            && let Some(m) = state().as_ref().and_then(|s| s.manager)
        {
            cur_off = m.current_at;
            LIVE_CURRENT_AT.store(cur_off, Ordering::Release);
        }
        if cur_off != usize::MAX {
            // SAFETY: the live settings struct on the settings thread.
            unsafe { zero_blur(manager + cur_off) };
        }
    }
    if !QUEUED.load(Ordering::Acquire) {
        return;
    }
    let mut guard = state();
    let Some(s) = guard.as_mut() else { return };
    let Some(m) = s.manager else { return };
    // SAFETY: the manager's flag bytes (the caller; offsets of the table).
    let busy = unsafe {
        ((manager + m.pending_flag_at) as *const u8).read() != 0
            || ((manager + m.restart_flag_at) as *const u8).read() != 0
    };
    if busy {
        return;
    }
    let mut copy = vec![0u128; BLOCK_SIZE.div_ceil(16)];
    let block = copy.as_mut_ptr().cast::<u8>();
    // SAFETY: the manager's current block, BLOCK_SIZE bytes; written only on this thread.
    unsafe {
        std::ptr::copy_nonoverlapping((manager + m.current_at) as *const u8, block, BLOCK_SIZE)
    };
    let mut given = Vec::new();
    for o in &mut s.opts {
        let Some(pick) = o.queued.take() else {
            continue;
        };
        o.running = pick;
        if o.def.target.in_block()
            && let Some(v) = pick.map(|i| o.def.choices[i].value).or(o.title)
        {
            let title_v = if o.def.key == "frame_rate" && v >= 1000.0 {
                59.0
            } else {
                v
            };
            // SAFETY: our copy, BLOCK_SIZE bytes.
            unsafe { put(block, o.def.target, title_v) };
            given.push(format!("{}={}", o.def.key, o.number(v)));
        }
    }
    QUEUED.store(false, Ordering::Release);
    drop(guard);
    if given.is_empty() {
        return;
    }
    // An apply would write the title's own blur back; our copy keeps it at zero.
    // SAFETY: our copy, BLOCK_SIZE bytes.
    unsafe { zero_blur(block as usize) };
    // SAFETY: the manager's vtable and its set slot (the table).
    let changed = unsafe {
        let vtable = *(manager as *const usize);
        let set: extern "system" fn(usize, usize) -> u8 =
            std::mem::transmute(*((vtable + m.set_slot) as *const usize));
        set(manager, block as usize)
    };
    println!(
        "settings       given at once to app settings manager ({}): {}{}",
        thread(),
        given.join(", "),
        if changed & 1 != 0 {
            ""
        } else {
            "; it took no change"
        }
    );
    drop(copy);
}

pub(in crate::Runtime::Settings) fn thread() -> String {
    // SAFETY: a plain query.
    let id = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
    format!("thread {id}")
}
