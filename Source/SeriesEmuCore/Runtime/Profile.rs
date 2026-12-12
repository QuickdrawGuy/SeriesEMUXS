//! profile=1`: a sampling profiler that writes where the CPU time of
//! the title's threads (and the busy emulator threads) goes into the log,
//! every 5 seconds. Off by default; when off nothing is started.
//!
//! One background thread wakes about every 2 ms, suspends each sampled
//! thread for the time of a `GetThreadContext`, and notes its instruction
//! pointer. Nothing is allocated or locked while a thread is suspended.
//! Every 5 s the samples are named (dbghelp: emulator functions from the
//! PDB beside the exe, system DLLs from their exports; code outside any
//! module is the title's) and reported:
//!
//! - per title thread group: share in title code, emulator code, system,
//!   driver, waiting and yielding;
//! - the busiest threads with their CPU % (user/kernel) from GetThreadTimes;
//! - the hottest emulator functions inside title threads and elsewhere;
//! - the hottest system/driver functions inside title threads;
//! - the title's own hot spots (addresses, for later study);
//! - every logical processor's busy % with its efficiency class;
//! - exceptions continued per second (guard faults, trapped instructions).
//!
//! Memory: a few MB of sample buffers and symbol caches, only when on.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, LocalFree};
use windows_sys::Win32::System::Diagnostics::Debug::{
    AddVectoredContinueHandler, CONTEXT, CONTEXT_CONTROL_AMD64, EXCEPTION_POINTERS,
    GetThreadContext, IMAGEHLP_LINEW64, ReadProcessMemory, SYMBOL_INFOW, SYMOPT_DEFERRED_LOADS, SYMOPT_LOAD_LINES,
    SYMOPT_UNDNAME, SymFromAddrW, SymGetLineFromAddrW64, SymInitializeW, SymLoadModuleExW,
    SymSetOptions,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, MODULEENTRY32W, Module32FirstW, Module32NextW, TH32CS_SNAPMODULE,
    TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows_sys::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, GetCurrentProcess,
    GetCurrentProcessId, GetCurrentThread, GetCurrentThreadId, GetThreadDescription,
    GetThreadTimes, INFINITE, OpenThread, ResumeThread, SetThreadDescription, SetWaitableTimer,
    SuspendThread, THREAD_GET_CONTEXT, THREAD_QUERY_LIMITED_INFORMATION, THREAD_SUSPEND_RESUME,
    TIMER_ALL_ACCESS, WaitForSingleObject,
};

mod ModulesOps;
pub use self::ModulesOps::*;
mod RunOps;
use self::RunOps::*;
mod ReportOps;
use self::ReportOps::*;
