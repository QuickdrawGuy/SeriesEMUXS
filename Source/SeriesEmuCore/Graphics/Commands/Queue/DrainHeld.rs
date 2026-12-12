use super::*;

use std::mem::MaybeUninit;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

struct PrefixDrain<'a> {
    vec: &'a mut Vec<Held>,
    consumed: usize,
}

impl Drop for PrefixDrain<'_> {
    #[inline]
    fn drop(&mut self) {
        if self.consumed >= self.vec.len() {
            self.vec.clear();
        } else if self.consumed > 0 {
            self.vec.drain(..self.consumed);
        }
    }
}

#[cold]
#[inline(never)]
fn log_unmet_value_at_present(q: usize, wait: &crate::Graphics::List::ValueWait) {
    static SEEN: AtomicU64 = AtomicU64::new(0);
    if SEEN.load(Ordering::Relaxed) < 16 && SEEN.fetch_add(1, Ordering::Relaxed) < 16 {
        tracing::warn!(
            queue = format_args!("{q:#x}"),
            ?wait,
            "queues: a wait for a memory value was not met at a present; the queue runs on"
        );
    }
}

#[cold]
#[inline(never)]
fn log_held_submission_at_present() {
    static ONCE: AtomicBool = AtomicBool::new(false);
    if !ONCE.load(Ordering::Relaxed) && !ONCE.swap(true, Ordering::Relaxed) {
        tracing::warn!(
            "queues: a queue still held a submission at a present; its fence was not reached"
        );
    }
}

#[cold]
#[inline(never)]
fn log_execute_without_host(count: u32) {
    static ONCE: AtomicBool = AtomicBool::new(false);
    if !ONCE.load(Ordering::Relaxed) && !ONCE.swap(true, Ordering::Relaxed) {
        tracing::warn!(
            count,
            "queues: command lists submitted with no host device to run them"
        );
    }
}

#[cold]
#[inline(never)]
fn log_wait_call(kind: u32, now: u64, value: u64) {
    static CALLS: AtomicU64 = AtomicU64::new(0);
    if CALLS.load(Ordering::Relaxed) < 8 && CALLS.fetch_add(1, Ordering::Relaxed) < 8 {
        tracing::debug!(kind, now, value, "queues: a queue is told to wait for a fence");
    }
}

#[cold]
#[inline(never)]
fn log_wait_unreached(kind: u32, now: u64, value: u64) {
    static SEEN: AtomicU64 = AtomicU64::new(0);
    if SEEN.load(Ordering::Relaxed) < 8 && SEEN.fetch_add(1, Ordering::Relaxed) < 8 {
        tracing::debug!(
            kind,
            now,
            value,
            "queues: a queue waits for a fence not reached yet"
        );
    }
}

/// Drains ready held operations across all waiting queues while the caller holds [`RELEASING`].
pub(in crate::Graphics::Commands::Queue) fn drain_held(all: bool) {
    let mut stack_queues = [0usize; 8];
    let mut heap_queues: Vec<usize> = Vec::new();
    let mut at_value;

    loop {
        at_value = false;
        let queue_count = {
            let waiting = lock(&WAITING);
            let count = waiting.len();
            if count <= stack_queues.len() {
                stack_queues[..count].copy_from_slice(&waiting);
            } else {
                heap_queues.clear();
                heap_queues.extend_from_slice(&waiting);
            }
            count
        };
        if queue_count == 0 {
            break;
        }
        let queues: &[usize] = if queue_count <= stack_queues.len() {
            &stack_queues[..queue_count]
        } else {
            &heap_queues
        };

        let mut moved = false;
        let late = crate::Graphics::Host::late();

        for &q in queues {
            // SAFETY: `q` stays live while listed in `WAITING` and [`RELEASING`] is held.
            let held_mutex = unsafe { &(*(q as *const Queue)).held };
            let mut held = lock(held_mutex);
            {
                let mut cursor = PrefixDrain {
                    vec: &mut held,
                    consumed: 0,
                };
                while cursor.consumed < cursor.vec.len() {
                    let met = match &cursor.vec[cursor.consumed] {
                        &Held::Wait(fence, value)
                            if !all && crate::Graphics::Fence::value(fence as This) < value =>
                        {
                            break;
                        }
                        Held::Value(wait) => match value_met(wait) {
                            None if !all => {
                                at_value = true;
                                break;
                            }
                            met => met,
                        },
                        _ => None,
                    };

                    let item =
                        std::mem::replace(&mut cursor.vec[cursor.consumed], Held::Wait(0, 0));
                    cursor.consumed += 1;

                    match item {
                        Held::Wait(..) => {}
                        Held::Value(wait) => {
                            if let Some(after) = met
                                && let Some(Held::Run(_, _, behind)) = cursor.vec[cursor.consumed..]
                                    .iter_mut()
                                    .find(|h| matches!(h, Held::Run(..)))
                            {
                                for (b, a) in behind.iter_mut().zip(after) {
                                    *b = (*b).max(a);
                                }
                            }
                            if all && met.is_none() {
                                log_unmet_value_at_present(q, &wait);
                            }
                        }
                        Held::Run(lists, order, after) => {
                            if let Some(host) = crate::Graphics::Host::host() {
                                if late {
                                    // SAFETY: live queue pointer, as above.
                                    let kind = unsafe { (*(q as *const Queue)).kind };
                                    host.execute_late(
                                        lists,
                                        order,
                                        crate::Graphics::Queues::for_kind(kind),
                                        after,
                                    );
                                } else {
                                    let _ = after;
                                    let mut runs = Vec::with_capacity(order.len());
                                    for &i in &order {
                                        runs.push(lists[i].host());
                                    }
                                    host.execute(&runs);
                                    crate::Graphics::List::recycle(lists, &order);
                                }
                            }
                            if all {
                                log_held_submission_at_present();
                            }
                        }
                        Held::Signal(fence, value) => {
                            if !crate::Graphics::Host::late_signal(fence, value) {
                                crate::Graphics::Fence::set(fence as This, value);
                            }
                        }
                    }
                    moved = true;
                }
            }

            if held.is_empty() {
                let mut waiting = lock(&WAITING);
                if let Some(pos) = waiting.iter().position(|&w| w == q) {
                    waiting.remove(pos);
                }
            }
        }
        if !moved {
            break;
        }
    }
    stands_at_value(at_value);
}

pub(crate) fn held_report() -> Vec<String> {
    let Ok(waiting) = WAITING.try_lock() else {
        return vec!["queues: the list of waiting queues is locked".into()];
    };
    let mut lines = Vec::with_capacity(waiting.len());
    for &q in waiting.iter() {
        // SAFETY: `q` stays live while listed in `WAITING` (`release` unlinks under `WAITING`).
        let queue = unsafe { &*(q as *const Queue) };
        let Ok(held) = queue.held.try_lock() else {
            lines.push(format!(
                "queue {q:#x} kind {}: what it holds is locked",
                queue.kind
            ));
            continue;
        };
        let stands = match held.first() {
            None => "nothing".to_string(),
            Some(&Held::Wait(fence, value)) => {
                format!(
                    "a wait for the fence {fence:#x} to reach {value} (now {})",
                    crate::Graphics::Fence::value(fence as This)
                )
            }
            Some(Held::Value(wait)) => format!("{wait:?} (in memory now: {:?})", wait.now()),
            Some(Held::Run(_, order, _)) => format!("a submission of {} lists", order.len()),
            Some(&Held::Signal(fence, value)) => {
                format!("a signal of the fence {fence:#x} to {value}")
            }
        };

        let mut fence_waits = 0usize;
        let mut value_waits = 0usize;
        let mut submissions = 0usize;
        let mut signal_count = 0usize;
        let mut signals = Vec::with_capacity(4);
        for item in held.iter() {
            match item {
                Held::Wait(..) => fence_waits += 1,
                Held::Value(_) => value_waits += 1,
                Held::Run(..) => submissions += 1,
                &Held::Signal(fence, value) => {
                    signal_count += 1;
                    if signals.len() < 4 {
                        signals.push(format!(
                            "{fence:#x} to {value} (now {})",
                            crate::Graphics::Fence::value(fence as This)
                        ));
                    }
                }
            }
        }
        lines.push(format!(
            "queue {q:#x} kind {} stands at {stands}; behind it {fence_waits} fence waits, {value_waits} value waits, {submissions} submissions, {signal_count} signals {signals:?}",
            queue.kind,
        ));
    }
    lines
}

#[inline]
pub(in crate::Graphics::Commands::Queue) fn value_met(
    wait: &crate::Graphics::List::ValueWait,
) -> Option<[u64; 2]> {
    if wait.met() {
        return Some([0; 2]);
    }
    if crate::Graphics::Host::late() {
        crate::Graphics::Host::late_met(wait)
    } else {
        None
    }
}

#[inline(always)]
pub(in crate::Graphics::Commands::Queue) fn queue<'a>(this: This) -> &'a Queue {
    // SAFETY: invoked exclusively on live `Queue` COM pointers.
    unsafe { &*this.cast::<Queue>() }
}

pub(crate) extern "system" fn create(
    _: This,
    desc: *const QueueDesc,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    // SAFETY: caller passes an optional `QueueDesc` pointer; null returns `E_INVALIDARG`.
    let Some(&desc) = (unsafe { desc.as_ref() }) else {
        return E_INVALIDARG;
    };
    tracing::debug!(?desc, "queues: command queue made");
    let queue = Box::new(Queue {
        object: if crate::Graphics::Device::newer() {
            Object::new(&NEWER_FUNCTIONS)
        } else {
            Object::new(&FUNCTIONS)
        },
        kind: desc.kind,
        desc,
        held: Default::default(),
    });
    ComObjects::hand_out(QUEUE, queue, iid, &QUEUE_IIDS, out)
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub(crate) struct QueueDescX {
    pub(in crate::Graphics::Commands::Queue) kind: u32,
    pub(in crate::Graphics::Commands::Queue) flags: u32,
    pub(in crate::Graphics::Commands::Queue) engine_or_pipe: u32,
    pub(in crate::Graphics::Commands::Queue) queue: u32,
}

pub(crate) extern "system" fn create_x(
    this: This,
    desc: *const QueueDescX,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    // SAFETY: caller passes an optional `QueueDescX` pointer; null returns `E_INVALIDARG`.
    let Some(&x) = (unsafe { desc.as_ref() }) else {
        return E_INVALIDARG;
    };
    tracing::debug!(desc = ?x, "queues: console command queue made");
    let desc = QueueDesc {
        kind: x.kind,
        priority: 0,
        flags: x.flags,
        nodes: 1,
    };
    create(this, &desc, iid, out)
}

pub(in crate::Graphics::Commands::Queue) extern "system" fn query(
    this: This,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    ComObjects::answer(
        QUEUE,
        iid,
        ComObjects::is(iid, &QUEUE_IIDS).then_some(this),
        out,
    )
}

pub(in crate::Graphics::Commands::Queue) extern "system" fn release(this: This) -> u32 {
    let left = ComObjects::release_boxed_held::<Queue, _>(this, || {
        let one = releasing(Releaser::Queue);
        let mut waiting = lock(&WAITING);
        if let Some(pos) = waiting.iter().position(|&q| q == this as usize) {
            waiting.remove(pos);
        }
        (one, waiting)
    });
    if release_held_fast() && RECHECK.load(Ordering::SeqCst) {
        release_held(false, Releaser::Queue);
    }
    left
}

pub(in crate::Graphics::Commands::Queue) extern "system" fn execute(
    this: This,
    count: u32,
    lists: *const This,
) {
    if lists.is_null() {
        return;
    }
    let _timed = crate::Graphics::FrameWaits::call(crate::Graphics::FrameWaits::Call::Execute);
    let Some(host) = crate::Graphics::Host::host() else {
        log_execute_without_host(count);
        return;
    };

    // SAFETY: caller provides `count` valid list pointers.
    let lists = unsafe { std::slice::from_raw_parts(lists, count as usize) };
    crate::Profiling::title_thread_name("title: submits");
    let _zones = crate::Graphics::SubmitZones::enter(crate::Graphics::SubmitZones::Place::Queue);
    if !this.is_null() {
        submit_cut(this, lists);
        return;
    }

    fifo_drain();
    let kept = hold(this, || {
        let (taken, order) = crate::Graphics::List::detach(lists);
        Held::Run(taken, order, [0; 2])
    });
    if kept {
        return;
    }

    let mut host_lists = Vec::with_capacity(lists.len());
    for &l in lists {
        host_lists.extend(crate::Graphics::List::host_lists_of(l));
    }
    host.execute(&host_lists);
    crate::Graphics::List::tables_done(lists);
    release_held(false, Releaser::Queue);
}

#[repr(C)]
pub(crate) struct Plane {
    pub(in crate::Graphics::Commands::Queue) token: u64,
    pub(in crate::Graphics::Commands::Queue) count: u32,
    pub(in crate::Graphics::Commands::Queue) resources: *const This,
    pub(in crate::Graphics::Commands::Queue) _source: *const u8,
    pub(in crate::Graphics::Commands::Queue) _placement: *const u8,
    pub(in crate::Graphics::Commands::Queue) _colour_space: u32,
    pub(in crate::Graphics::Commands::Queue) _rest: [u32; 7],
}

const _: () = assert!(std::mem::size_of::<Plane>() == 72);

pub(in crate::Graphics::Commands::Queue) extern "system" fn execute_x(
    this: This,
    count: u32,
    lists: *const This,
    _token: u64,
    _flags: u32,
) {
    execute(this, count, lists);
}

pub(in crate::Graphics::Commands::Queue) extern "system" fn signal2_x(
    this: This,
    fence: This,
    value: u64,
    _bottom: *const u8,
    _top: *const u8,
) -> HRESULT {
    signal(this, fence, value)
}

pub(in crate::Graphics::Commands::Queue) extern "system" fn marker(_: This) {}

pub(in crate::Graphics::Commands::Queue) extern "system" fn signal(
    this: This,
    fence: This,
    value: u64,
) -> HRESULT {
    if fence.is_null() {
        return E_INVALIDARG;
    }
    let _zones = crate::Graphics::SubmitZones::enter(crate::Graphics::SubmitZones::Place::Signal);
    let _timed = crate::Graphics::FrameWaits::call(crate::Graphics::FrameWaits::Call::Signal);
    crate::Graphics::FrameWaits::signalled(fence as usize, value);

    if !ON_WORKER.get() {
        let mut f = lock(&FIFO);
        if f.started && (!f.jobs.is_empty() || f.running) {
            let wake = !f.running;
            f.jobs
                .push_back(Job::Signal(this as usize, fence as usize, value));
            drop(f);
            if wake {
                FIFO_ADDED.notify_one();
            }
            return S_OK;
        }
    }
    signal_now(this, fence, value)
}

#[inline]
pub(in crate::Graphics::Commands::Queue) fn signal_now(
    this: This,
    fence: This,
    value: u64,
) -> HRESULT {
    if hold(this, || Held::Signal(fence as usize, value)) {
        return S_OK;
    }
    if crate::Graphics::Host::late_signal(fence as usize, value) {
        return S_OK;
    }
    let _ = this;
    crate::Graphics::Fence::signal(fence, value)
}

pub(in crate::Graphics::Commands::Queue) extern "system" fn wait(
    this: This,
    fence: This,
    value: u64,
) -> HRESULT {
    if fence.is_null() {
        return E_INVALIDARG;
    }
    let _zones = crate::Graphics::SubmitZones::enter(crate::Graphics::SubmitZones::Place::Wait);
    let _timed = crate::Graphics::FrameWaits::call(crate::Graphics::FrameWaits::Call::Wait);
    ASYNC_WHY[7].fetch_add(1, Ordering::Relaxed);
    fifo_drain();
    if !this.is_null() {
        let q = queue(this);
        let now = crate::Graphics::Fence::value(fence);
        log_wait_call(q.kind, now, value);

        let behind = {
            let mut held = lock(&q.held);
            let behind = !held.is_empty() || now < value;
            if behind {
                held.push(Held::Wait(fence as usize, value));
            }
            behind
        };
        if behind {
            log_wait_unreached(q.kind, now, value);
            {
                let mut waiting = lock(&WAITING);
                let addr = this as usize;
                if !waiting.contains(&addr) {
                    waiting.push(addr);
                }
            }
            release_held(false, Releaser::Queue);
        }
    }
    S_OK
}

pub(in crate::Graphics::Commands::Queue) extern "system" fn timestamp_frequency(
    _: This,
    out: *mut u64,
) -> HRESULT {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: `out` verified non-null.
    unsafe { out.write(TIMESTAMP_FREQUENCY) };
    S_OK
}

pub(in crate::Graphics::Commands::Queue) const TIMESTAMP_FREQUENCY: u64 = 100_000_000;
const NS_PER_TICK: u32 = (1_000_000_000 / TIMESTAMP_FREQUENCY) as u32;
const _: () = assert!(1_000_000_000 % TIMESTAMP_FREQUENCY == 0);

#[derive(Debug, Clone, Copy)]
pub(crate) enum Written {
    Value(u64),
    GpuTimestamp,
    SystemTimestamp,
    Mapped(usize),
    Answer(usize),
    Own(u64),
    Add(usize),
}

impl Written {
    #[inline]
    pub(crate) fn write(self, at: *mut u8, bytes: usize) {
        let value = match self {
            Self::Own(v) => {
                // SAFETY: caller provides an aligned 64-bit counter address.
                unsafe { &*at.cast::<AtomicU64>() }.store(v, Ordering::Relaxed);
                return;
            }
            Self::Add(from) => {
                // SAFETY: `from` points into a live mapped qword; `at` is an aligned 64-bit counter.
                let delta = unsafe { std::ptr::read_volatile(from as *const u64) };
                unsafe { &*at.cast::<AtomicU64>() }.fetch_add(delta, Ordering::Relaxed);
                return;
            }
            Self::Value(v) => v,
            Self::GpuTimestamp => {
                static START: OnceLock<Instant> = OnceLock::new();
                let elapsed = START.get_or_init(Instant::now).elapsed();
                elapsed
                    .as_secs()
                    .wrapping_mul(TIMESTAMP_FREQUENCY)
                    .wrapping_add(u64::from(elapsed.subsec_nanos() / NS_PER_TICK))
            }
            Self::SystemTimestamp => system_timestamp(),
            // SAFETY: mapped buffer stays live until list reset.
            Self::Mapped(from) => unsafe { std::ptr::read_volatile(from as *const u64) },
            Self::Answer(from) => crate::Graphics::Query::landed(from),
        };

        // SAFETY: `at` addresses writable unified GPU memory of at least `bytes`.
        unsafe {
            if bytes == 4 {
                at.cast::<u32>().write_unaligned(value as u32);
            } else {
                at.cast::<u64>().write_unaligned(value);
            }
        }
        crate::Graphics::HeapFeed::layer_wrote(at as usize, bytes);
    }
}

#[inline]
pub(in crate::Graphics::Commands::Queue) fn system_timestamp() -> u64 {
    let mut count = 0;
    // SAFETY: valid output pointer for QPC.
    unsafe { windows_sys::Win32::System::Performance::QueryPerformanceCounter(&mut count) };
    count as u64
}

pub(in crate::Graphics::Commands::Queue) static FRAMES: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Commands::Queue) static ON_PRESENT: OnceLock<fn()> = OnceLock::new();

pub fn on_present(hook: fn()) {
    let _ = ON_PRESENT.set(hook);
}

#[inline(always)]
pub(crate) fn presented() -> u64 {
    FRAMES.load(Ordering::Relaxed)
}

pub(in crate::Graphics::Commands::Queue) extern "system" fn present(
    _: This,
    planes: u32,
    plane_parameters: *const Plane,
    _parameters: *const u8,
) -> HRESULT {
    crate::Profiling::title_thread_name("title: presents");
    let _zones = crate::Graphics::SubmitZones::enter(crate::Graphics::SubmitZones::Place::Present);
    let _timed = crate::Graphics::FrameWaits::call(crate::Graphics::FrameWaits::Call::Present);

    let count = if plane_parameters.is_null() {
        0
    } else {
        planes as usize
    };

    let mut stack = [MaybeUninit::<This>::uninit(); 4];
    let mut heap = Vec::new();
    let resources: &[This] = if count <= stack.len() {
        for (i, slot) in stack[..count].iter_mut().enumerate() {
            // SAFETY: caller provides `count` valid `Plane` entries.
            let res = unsafe {
                let plane = &*plane_parameters.add(i);
                if plane.count > 0 && !plane.resources.is_null() {
                    *plane.resources
                } else {
                    std::ptr::null_mut()
                }
            };
            slot.write(res);
        }
        // SAFETY: `stack[..count]` were just initialized above.
        unsafe { std::slice::from_raw_parts(stack.as_ptr().cast::<This>(), count) }
    } else {
        heap.reserve(count);
        for i in 0..count {
            // SAFETY: caller provides `count` valid `Plane` entries.
            let res = unsafe {
                let plane = &*plane_parameters.add(i);
                if plane.count > 0 && !plane.resources.is_null() {
                    *plane.resources
                } else {
                    std::ptr::null_mut()
                }
            };
            heap.push(res);
        }
        &heap
    };

    {
        let mut f = lock(&FIFO);
        if f.started && (!f.jobs.is_empty() || f.running) {
            while f.presents >= 1 {
                f = FIFO_DONE.wait(f).unwrap_or_else(|e| e.into_inner());
            }
            f.presents += 1;
            let wake = !f.running;
            let mut addrs = Vec::with_capacity(resources.len());
            for &r in resources {
                addrs.push(r as usize);
            }
            f.jobs.push_back(Job::Present(addrs));
            drop(f);
            if wake {
                FIFO_ADDED.notify_one();
            }
            return S_OK;
        }
    }

    present_now(resources)
}