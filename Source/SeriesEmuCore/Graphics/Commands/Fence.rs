#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use crate::Graphics::ComObjects::{self, FENCE, HRESULT, Iid, Object, S_OK, Table, This, guid};
use crate::Graphics::Resource::PAGEABLE_IIDS;

pub(crate) const FENCE_IIDS: [Iid; 4] = [
    guid(
        0x0a753dcf,
        0xc4d8,
        0x4b91,
        [0xad, 0xf6, 0xbe, 0x5a, 0x60, 0xd9, 0x5a, 0x76],
    ),
    PAGEABLE_IIDS[0],
    PAGEABLE_IIDS[1],
    PAGEABLE_IIDS[2],
];

#[repr(C)]
struct Fence {
    object: Object,

    value: AtomicU64,
    flags: u32,
    blocking_waiters: AtomicU32,
    has_waiters: AtomicBool,

    waiters: Mutex<Vec<(u64, usize)>>,
}

fn fence<'a>(this: This) -> &'a Fence {
    // SAFETY: called from fence methods only.
    unsafe { &*this.cast::<Fence>() }
}

pub(crate) extern "system" fn create(
    _: This,
    initial: u64,
    flags: u32,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    tracing::debug!(initial, flags, "fence: made");
    let fence = Box::new(Fence {
        object: Object::new(&FUNCTIONS),
        value: AtomicU64::new(initial),
        flags,
        blocking_waiters: AtomicU32::new(0),
        has_waiters: AtomicBool::new(false),
        waiters: Mutex::new(Vec::new()),
    });
    ComObjects::hand_out(FENCE, fence, iid, &FENCE_IIDS, out)
}

fn set_event(event: usize) {
    // SAFETY: the title passed an event handle.
    unsafe { windows_sys::Win32::System::Threading::SetEvent(event as *mut c_void) };
}

extern "system" fn query(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    ComObjects::answer(
        FENCE,
        iid,
        ComObjects::is(iid, &FENCE_IIDS).then_some(this),
        out,
    )
}
extern "system" fn release(this: This) -> u32 {
    ComObjects::release_boxed::<Fence>(this)
}

extern "system" fn completed(this: This) -> u64 {
    let _zone = crate::Profiling::zone_fine!("fence: completed value");
    fence(this).value.load(Ordering::Acquire)
}

pub(crate) fn value(this: This) -> u64 {
    fence(this).value.load(Ordering::Acquire)
}
extern "system" fn set_event_on_completion(this: This, value: u64, event: *mut c_void) -> HRESULT {
    let _zone = crate::Profiling::zone!("fence: SetEventOnCompletion");
    let fence = fence(this);
    if fence.value.load(Ordering::Acquire) >= value {
        if !event.is_null() {
            set_event(event as usize);
        }
        return S_OK;
    }
    let mut waiters = fence.waiters.lock().unwrap_or_else(|e| e.into_inner());
    waiters.push((value, event as usize));
    fence.has_waiters.store(true, Ordering::SeqCst);
    if fence.value.load(Ordering::SeqCst) >= value {
        waiters.pop();
        if waiters.is_empty() {
            fence.has_waiters.store(false, Ordering::Release);
        }
        drop(waiters);
        if !event.is_null() {
            set_event(event as usize);
        }
        return S_OK;
    }
    if event.is_null() {
        waiters.pop();
        if waiters.is_empty() {
            fence.has_waiters.store(false, Ordering::Release);
        }
        drop(waiters);
        if crate::Graphics::Host::late() {
            crate::Graphics::Host::settle_for_fence();
            if fence.value.load(Ordering::Acquire) >= value {
                return S_OK;
            }
        }
        // Low-overhead WaitOnAddress blocking wait on the fence value itself,
        // waking periodically to settle late submissions so it cannot deadlock.
        fence.blocking_waiters.fetch_add(1, Ordering::SeqCst);
        loop {
            let current = fence.value.load(Ordering::Acquire);
            if current >= value {
                break;
            }
            if crate::Graphics::Host::late() {
                crate::Graphics::Host::settle_for_fence();
                if fence.value.load(Ordering::Acquire) >= value {
                    break;
                }
            }
            let mut observed = current;
            // SAFETY: `&fence.value` and `&observed` are valid 8-byte aligned u64 locations.
            unsafe {
                windows_sys::Win32::System::Threading::WaitOnAddress(
                    (&raw const fence.value).cast(),
                    (&raw mut observed).cast(),
                    std::mem::size_of::<u64>(),
                    200,
                );
            }
        }
        fence.blocking_waiters.fetch_sub(1, Ordering::Release);
        return S_OK;
    }
    S_OK
}

pub(crate) fn set(this: This, value: u64) {
    let fence = fence(this);
    fence.value.store(value, Ordering::SeqCst);
    crate::Graphics::FrameWaits::reached(this as usize, value);
    if fence.blocking_waiters.load(Ordering::SeqCst) > 0 {
        // SAFETY: `&fence.value` is a live address waited on by `WaitOnAddress`.
        unsafe {
            windows_sys::Win32::System::Threading::WakeByAddressAll(
                (&raw const fence.value).cast(),
            );
        }
    }
    if !fence.has_waiters.load(Ordering::SeqCst) {
        return;
    }
    let mut waiters = fence.waiters.lock().unwrap_or_else(|e| e.into_inner());
    waiters.retain(|&(wanted, event)| {
        let reached = wanted <= value;
        if reached {
            set_event(event);
        }
        !reached
    });
    if waiters.is_empty() {
        fence.has_waiters.store(false, Ordering::Release);
    }
}
pub(crate) extern "system" fn signal(this: This, value: u64) -> HRESULT {
    set(this, value);

    crate::Graphics::Queue::release_held(false, crate::Graphics::Queue::Releaser::Fence);
    S_OK
}

extern "system" fn creation_flags(this: This) -> u32 {
    fence(this).flags
}

extern "system" fn gpu_address(this: This) -> u64 {
    (&raw const fence(this).value) as u64
}

static FUNCTIONS: Table<24> = {
    let mut f = ComObjects::d3d12_object(ComObjects::missing_table::<FENCE, 24>());
    f[0] = query as *const ();
    f[2] = release as *const ();
    f[7] = ComObjects::parent_device as *const ();
    f[8] = completed as *const ();
    f[9] = set_event_on_completion as *const ();
    f[10] = signal as *const ();
    f[11] = creation_flags as *const ();
    f[12] = gpu_address as *const ();
    Table(f)
};
