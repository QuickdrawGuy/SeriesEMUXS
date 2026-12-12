use std::sync::mpsc::{SyncSender, TrySendError};
use std::sync::{Mutex, OnceLock};

pub const DEFAULT_SWAP_BUFFERS: u32 = 2;
pub const MIN_SWAP_BUFFERS: u32 = 2;
pub const MAX_SWAP_BUFFERS: u32 = 4;

const METER_QUEUE_DEPTH: usize = 16;

pub fn parse_swap_buffers(value: Option<&str>) -> u32 {
    match value.and_then(|v| v.trim().parse::<u32>().ok()) {
        Some(n) => n.clamp(MIN_SWAP_BUFFERS, MAX_SWAP_BUFFERS),
        None => DEFAULT_SWAP_BUFFERS,
    }
}

pub fn parse_flag(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

pub fn swap_buffers() -> u32 {
    static COUNT: OnceLock<u32> = OnceLock::new();
    *COUNT.get_or_init(|| {
        let raw = Ok::<String, std::env::VarError>("3".to_owned())
            .or_else(|_| Ok::<String, std::env::VarError>("3".to_owned()))
            .ok();
        let count = parse_swap_buffers(raw.as_deref());
        if count != DEFAULT_SWAP_BUFFERS {
            tracing::info!(
                buffers = count,
                "swap chain back buffers overridden"
            );
        }
        count
    })
}

pub fn meter_async() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let raw = Ok::<String, std::env::VarError>("1".to_owned())
            .or_else(|_| Ok::<String, std::env::VarError>("1".to_owned()))
            .ok();
        let on = parse_flag(raw.as_deref());
        if on {
            tracing::info!(
                "frame meter 1s/5s telemetry and logging offloaded to SeriesEmu-meter worker"
            );
        }
        on
    })
}

struct MeterWorker {
    tx: Mutex<SyncSender<Box<dyn FnOnce() + Send + 'static>>>,
}

impl MeterWorker {
    fn spawn(name: &str, depth: usize) -> Option<Self> {
        let (tx, rx) =
            std::sync::mpsc::sync_channel::<Box<dyn FnOnce() + Send + 'static>>(depth);
        let spawned = std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                #[cfg(windows)]
                {
                    use windows_sys::Win32::System::Threading::{
                        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
                    };
                    // SAFETY: current thread handle with a standard Win32 priority constant.
                    unsafe {
                        let _ =
                            SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
                    }
                }
                for job in rx {
                    job();
                }
            });
        match spawned {
            Ok(_) => Some(Self { tx: Mutex::new(tx) }),
            Err(e) => {
                tracing::warn!(error = %e, "could not start {name} worker; running meter inline");
                None
            }
        }
    }

    fn try_submit(
        &self,
        job: Box<dyn FnOnce() + Send + 'static>,
    ) -> Result<(), Box<dyn FnOnce() + Send + 'static>> {
        let tx = self.tx.lock().unwrap_or_else(|e| e.into_inner());
        match tx.try_send(job) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(job) | TrySendError::Disconnected(job)) => Err(job),
        }
    }
}

static METER_WORKER: OnceLock<Option<MeterWorker>> = OnceLock::new();

pub fn submit_meter_job(job: impl FnOnce() + Send + 'static) {
    let boxed: Box<dyn FnOnce() + Send + 'static> = Box::new(job);
    let worker =
        METER_WORKER.get_or_init(|| MeterWorker::spawn("SeriesEmu-meter", METER_QUEUE_DEPTH));
    if let Some(worker) = worker {
        if let Err(unplaced) = worker.try_submit(boxed) {
            unplaced();
        }
    } else {
        boxed();
    }
}

#[cfg(test)]
pub(super) fn test_worker_fifo_and_overflow() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Barrier};

    let worker = MeterWorker::spawn("test-SeriesEmu-meter", 2).expect("spawn worker");
    let order = Arc::new(Mutex::new(Vec::new()));
    let gate_enter = Arc::new(Barrier::new(2));
    let gate_release = Arc::new(Barrier::new(2));
    {
        let order = Arc::clone(&order);
        let enter = Arc::clone(&gate_enter);
        let release = Arc::clone(&gate_release);
        assert!(
            worker
                .try_submit(Box::new(move || {
                    order.lock().unwrap().push(1);
                    enter.wait();
                    release.wait();
                }))
                .is_ok()
        );
    }
    gate_enter.wait();
    for id in [2usize, 3] {
        let order = Arc::clone(&order);
        assert!(
            worker
                .try_submit(Box::new(move || {
                    order.lock().unwrap().push(id);
                }))
                .is_ok()
        );
    }
    let overflow = Arc::new(AtomicUsize::new(0));
    let overflow_c = Arc::clone(&overflow);
    let err = worker.try_submit(Box::new(move || {
        overflow_c.fetch_add(1, Ordering::SeqCst);
    }));
    assert!(err.is_err());
    if let Err(fallback) = err {
        fallback();
    }
    assert_eq!(overflow.load(Ordering::SeqCst), 1);
    gate_release.wait();
    let done = Arc::new(Barrier::new(2));
    let done_w = Arc::clone(&done);
    loop {
        let done_c = Arc::clone(&done_w);
        if worker
            .try_submit(Box::new(move || {
                done_c.wait();
            }))
            .is_ok()
        {
            break;
        }
        std::thread::yield_now();
    }
    done.wait();
    assert_eq!(*order.lock().unwrap(), vec![1, 2, 3]);
}
