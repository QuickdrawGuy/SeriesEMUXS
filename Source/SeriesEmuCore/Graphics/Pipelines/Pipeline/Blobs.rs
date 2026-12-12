use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::{
    AtomicBool, AtomicU8, AtomicU32, AtomicU64,
    Ordering::{AcqRel, Acquire, Relaxed, Release},
};
use std::sync::mpsc::{SyncSender, TryRecvError, sync_channel};
use std::sync::{Arc, Condvar, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;

thread_local! {

    static LABEL: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };

    static MY_CALL_SLOT: Arc<CallSlot> = {
        let slot = Arc::new(CallSlot::new(crate::Graphics::Host::thread_id()));
        CALL_SLOTS.lock().unwrap_or_else(|e| e.into_inner()).push(Arc::clone(&slot));
        slot
    };
}

thread_local! {

    static WARMING: std::cell::Cell<WarmMode> = const { std::cell::Cell::new(WarmMode {
        active: false,
        skip_compute: false,
        passed: false,
    }) };
}

#[cfg(test)]
mod Tests;

mod WarmMapMethods;
pub use self::WarmMapMethods::*;
mod PackStoreMethods;
use self::PackStoreMethods::*;
mod PackShardWriterMethods;
pub(crate) use self::PackShardWriterMethods::*;
mod PipelineOps;
pub(crate) use self::PipelineOps::*;
mod Say;
pub use self::Say::*;
