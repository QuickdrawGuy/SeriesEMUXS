use super::*;

pub(in crate::Runtime::Profile) const REPORT_EVERY: Duration = Duration::from_secs(5);

pub(in crate::Runtime::Profile) const TICK_100NS: i64 = 20_000; // 2 ms

pub(in crate::Runtime::Profile) const BUSY_PERCENT: f64 = 1.0;

pub fn on() -> bool {
    Err::<String, std::env::VarError>(std::env::VarError::NotPresent).is_ok_and(|v| v.trim() == "1")
}

pub(in crate::Runtime::Profile) fn profile_submit() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| Err::<String, std::env::VarError>(std::env::VarError::NotPresent).is_ok_and(|v| v.trim() == "1"))
}

/// Starts the profiler when profile=1`. Call once, after the title
/// image is mapped (`title_base` names its code).
pub fn start(title_base: usize) {
    if !on() {
        return;
    }
    install_exception_counter();
    let _ = std::thread::Builder::new()
        .name("SeriesEmu profile".into())
        .spawn(move || run(title_base));
    tracing::info!(
        "profile: on: samples every 2 ms, report every 5 s; profile=0 turns it off"
    );
}

// ---------------------------------------------------------------- exceptions

pub(in crate::Runtime::Profile) static EXC_ACCESS: AtomicU64 = AtomicU64::new(0);

pub(in crate::Runtime::Profile) static EXC_ILLEGAL: AtomicU64 = AtomicU64::new(0);

pub(in crate::Runtime::Profile) static EXC_PRIV: AtomicU64 = AtomicU64::new(0);

pub(in crate::Runtime::Profile) static EXC_GUARD: AtomicU64 = AtomicU64::new(0);

pub(in crate::Runtime::Profile) static EXC_OTHER: AtomicU64 = AtomicU64::new(0);

pub(in crate::Runtime::Profile) const EXC_SLOTS: usize = 64;

pub(in crate::Runtime::Profile) static EXC_AT: [AtomicU64; EXC_SLOTS] = [const { AtomicU64::new(0) }; EXC_SLOTS];

pub(in crate::Runtime::Profile) static EXC_AT_N: [AtomicU64; EXC_SLOTS] = [const { AtomicU64::new(0) }; EXC_SLOTS];

pub(in crate::Runtime::Profile) unsafe extern "system" fn on_continue(info: *mut EXCEPTION_POINTERS) -> i32 {
    const EXCEPTION_CONTINUE_SEARCH: i32 = 0;
    // SAFETY: the system passes the exception being continued.
    let r = unsafe { &*(*info).ExceptionRecord };
    let counter = match r.ExceptionCode as u32 {
        0xC000_0005 => &EXC_ACCESS,
        0xC000_001D => &EXC_ILLEGAL,
        0xC000_0096 => &EXC_PRIV,
        0x8000_0001 => &EXC_GUARD,
        _ => &EXC_OTHER,
    };
    counter.fetch_add(1, Relaxed);
    // Where it happened: a small lock-free table, first come first kept.
    let at = r.ExceptionAddress as u64;
    let mut slot = ((at >> 4).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 58) as usize;
    for _ in 0..8 {
        let held = EXC_AT[slot].load(Relaxed);
        if held == at || (held == 0 && EXC_AT[slot].compare_exchange(0, at, Relaxed, Relaxed).is_ok())
        {
            EXC_AT_N[slot].fetch_add(1, Relaxed);
            break;
        }
        slot = (slot + 1) % EXC_SLOTS;
    }
    EXCEPTION_CONTINUE_SEARCH
}

pub(in crate::Runtime::Profile) fn install_exception_counter() {
    // SAFETY: the handler only bumps atomics.
    unsafe { AddVectoredContinueHandler(1, Some(on_continue)) };
}

// ---------------------------------------------------------------- threads

pub(in crate::Runtime::Profile) struct Th {
    pub(in crate::Runtime::Profile) tid: u32,
    pub(in crate::Runtime::Profile) handle: HANDLE,
    pub(in crate::Runtime::Profile) name: String,
    pub(in crate::Runtime::Profile) title: bool,
    pub(in crate::Runtime::Profile) sampled: bool,
    pub(in crate::Runtime::Profile) user: u64,
    pub(in crate::Runtime::Profile) kernel: u64,
    pub(in crate::Runtime::Profile) d_user: u64,
    pub(in crate::Runtime::Profile) d_kernel: u64,
    pub(in crate::Runtime::Profile) user_1s: u64,
    pub(in crate::Runtime::Profile) kernel_1s: u64,
    pub(in crate::Runtime::Profile) counts: [u64; KINDS],
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub(in crate::Runtime::Profile) enum Kind {
    Title = 0,
    Emu = 1,
    System = 2,
    Driver = 3,
    Wait = 4,
    Yield = 5,
}

pub(in crate::Runtime::Profile) const KINDS: usize = 6;

pub(in crate::Runtime::Profile) const KIND_NAMES: [&str; KINDS] = ["title code", "emulator", "system", "driver", "waiting", "yield"];

pub(in crate::Runtime::Profile) fn filetime(t: FILETIME) -> u64 {
    (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)
}

pub(in crate::Runtime::Profile) fn thread_times(h: HANDLE) -> Option<(u64, u64)> {
    let z = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut c, mut e, mut k, mut u) = (z, z, z, z);
    // SAFETY: valid handle and out pointers.
    (unsafe { GetThreadTimes(h, &mut c, &mut e, &mut k, &mut u) } != 0)
        .then(|| (filetime(u), filetime(k)))
}

pub(in crate::Runtime::Profile) fn thread_name(h: HANDLE) -> String {
    let mut p: *mut u16 = std::ptr::null_mut();
    // SAFETY: out pointer; the string is freed with LocalFree.
    if unsafe { GetThreadDescription(h, &mut p) } < 0 || p.is_null() {
        return String::new();
    }
    let mut n = 0;
    // SAFETY: NUL-terminated wide string from the system.
    while n < 128 && unsafe { *p.add(n) } != 0 {
        n += 1;
    }
    // SAFETY: as above, n units read.
    let s = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p, n) });
    // SAFETY: allocated by GetThreadDescription.
    unsafe { LocalFree(p.cast()) };
    s
}

pub(in crate::Runtime::Profile) fn process_tids() -> Vec<u32> {
    let pid = unsafe { GetCurrentProcessId() };
    let mut out = Vec::new();
    // SAFETY: plain snapshot calls with an initialised entry.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        if snap.is_null() || snap as isize == -1 {
            return out;
        }
        let mut e: THREADENTRY32 = std::mem::zeroed();
        e.dwSize = size_of::<THREADENTRY32>() as u32;
        let mut ok = Thread32First(snap, &mut e) != 0;
        while ok {
            if e.th32OwnerProcessID == pid {
                out.push(e.th32ThreadID);
            }
            ok = Thread32Next(snap, &mut e) != 0;
        }
        CloseHandle(snap);
    }
    out
}

pub(in crate::Runtime::Profile) fn refresh(threads: &mut Vec<Th>, me: u32) {
    let now = process_tids();
    let title: std::collections::BTreeSet<u32> =
        crate::Runtime::Modules::Placement::title_tids().into_iter().collect();
    threads.retain(|t| {
        let keep = now.contains(&t.tid);
        if !keep {
            // SAFETY: our own handle.
            unsafe { CloseHandle(t.handle) };
        }
        keep
    });
    for &tid in &now {
        if tid == me || threads.iter().any(|t| t.tid == tid) {
            continue;
        }
        // SAFETY: plain open of a thread of this process.
        let h = unsafe {
            OpenThread(
                THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_LIMITED_INFORMATION,
                0,
                tid,
            )
        };
        if h.is_null() {
            continue;
        }
        let (user, kernel) = thread_times(h).unwrap_or((0, 0));
        threads.push(Th {
            tid,
            handle: h,
            name: thread_name(h),
            title: false,
            sampled: true,
            user,
            kernel,
            d_user: 0,
            d_kernel: 0,
            user_1s: user,
            kernel_1s: kernel,
            counts: [0; KINDS],
        });
    }
    for t in threads.iter_mut() {
        t.title = title.contains(&t.tid);
        if t.name.is_empty() {
            t.name = thread_name(t.handle);
        }
    }
}

// ---------------------------------------------------------------- names

pub(in crate::Runtime::Profile) struct Module {
    pub(in crate::Runtime::Profile) base: u64,
    pub(in crate::Runtime::Profile) end: u64,
    pub(in crate::Runtime::Profile) name: String,
    pub(in crate::Runtime::Profile) kind: Kind,
}

pub(in crate::Runtime::Profile) fn modules(title_base: u64) -> Vec<Module> {
    let pid = unsafe { GetCurrentProcessId() };
    let mut out = Vec::new();
    // SAFETY: plain snapshot calls with an initialised entry.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, pid);
        if snap.is_null() || snap as isize == -1 {
            return out;
        }
        let mut e: MODULEENTRY32W = std::mem::zeroed();
        e.dwSize = size_of::<MODULEENTRY32W>() as u32;
        let mut ok = Module32FirstW(snap, &mut e) != 0;
        let mut first = true;
        while ok {
            let n = e.szModule.iter().position(|&c| c == 0).unwrap_or(0);
            let name = String::from_utf16_lossy(&e.szModule[..n]);
            let lower = name.to_ascii_lowercase();
            let kind = if e.modBaseAddr as u64 == title_base {
                Kind::Title
            } else if first {
                Kind::Emu
            } else if lower.starts_with("nv")
                || lower.starts_with("amd")
                || lower.starts_with("d3d")
                || lower.starts_with("dxgi")
                || lower.starts_with("igx")
                || lower.starts_with("sl.")
                || lower.starts_with("nvngx")
            {
                Kind::Driver
            } else {
                Kind::System
            };
            first = false;
            let base = e.modBaseAddr as u64;
            out.push(Module {
                base,
                end: base + u64::from(e.modBaseSize),
                name,
                kind,
            });
            // Symbols: deferred, so loading only notes the module.
            let n = e.szExePath.iter().position(|&c| c == 0).unwrap_or(0);
            let mut path: Vec<u16> = e.szExePath[..n].to_vec();
            path.push(0);
            SymLoadModuleExW(
                GetCurrentProcess(),
                std::ptr::null_mut(),
                path.as_ptr(),
                std::ptr::null(),
                base,
                e.modBaseSize,
                std::ptr::null(),
                0,
            );
            ok = Module32NextW(snap, &mut e) != 0;
        }
        CloseHandle(snap);
    }
    out
}

pub(in crate::Runtime::Profile) fn init_symbols() {
    let exe = std::env::current_exe().ok();
    let dir = exe
        .as_ref()
        .and_then(|p| p.parent())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut path: Vec<u16> = dir.encode_utf16().collect();
    path.push(0);
    // SAFETY: plain dbghelp setup, used by this thread only.
    unsafe {
        SymSetOptions(SYMOPT_UNDNAME | SYMOPT_DEFERRED_LOADS | SYMOPT_LOAD_LINES);
        SymInitializeW(GetCurrentProcess(), path.as_ptr(), 0);
    }
}

#[derive(Clone)]
pub(in crate::Runtime::Profile) struct Named {
    pub(in crate::Runtime::Profile) kind: Kind,
    pub(in crate::Runtime::Profile) func: String,
    pub(in crate::Runtime::Profile) line: String,
}

pub(in crate::Runtime::Profile) fn symbol(at: u64) -> (String, String) {
    #[repr(C)]
    struct Buf {
        info: SYMBOL_INFOW,
        rest: [u16; 512],
    }
    // SAFETY: zeroed plain data with the sizes dbghelp expects.
    let mut b: Buf = unsafe { std::mem::zeroed() };
    b.info.SizeOfStruct = size_of::<SYMBOL_INFOW>() as u32;
    b.info.MaxNameLen = 512;
    let mut disp = 0u64;
    // SAFETY: valid buffers.
    let func = if unsafe { SymFromAddrW(GetCurrentProcess(), at, &mut disp, &mut b.info) } != 0 {
        let n = (b.info.NameLen as usize).min(512);
        // SAFETY: the name runs on from `Name` into `rest`.
        let name = unsafe { std::slice::from_raw_parts(b.info.Name.as_ptr(), n) };
        String::from_utf16_lossy(name)
    } else {
        String::new()
    };
    let mut line: IMAGEHLP_LINEW64 = IMAGEHLP_LINEW64 {
        SizeOfStruct: size_of::<IMAGEHLP_LINEW64>() as u32,
        ..Default::default()
    };
    let mut d32 = 0u32;
    // SAFETY: valid buffers.
    let line = if unsafe { SymGetLineFromAddrW64(GetCurrentProcess(), at, &mut d32, &mut line) }
        != 0
        && !line.FileName.is_null()
    {
        let mut n = 0;
        // SAFETY: NUL-terminated string owned by dbghelp.
        while n < 400 && unsafe { *line.FileName.add(n) } != 0 {
            n += 1;
        }
        // SAFETY: as above.
        let f = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(line.FileName, n) });
        let short = f.rsplit(['\\', '/']).take(2).collect::<Vec<_>>();
        let short = short.into_iter().rev().collect::<Vec<_>>().join("/");
        format!("{short}:{}", line.LineNumber)
    } else {
        String::new()
    };
    (func, line)
}

pub(in crate::Runtime::Profile) fn is_wait(name: &str) -> bool {
    name.contains("Wait")
        || name.contains("DelayExecution")
        || name.contains("RemoveIoCompletion")
        || name.contains("GetMessage")
        || name.contains("ReplyWaitReceive")
}

pub(in crate::Runtime::Profile) fn is_yield(name: &str) -> bool {
    name.contains("YieldExecution")
}

pub(in crate::Runtime::Profile) struct Namer {
    pub(in crate::Runtime::Profile) modules: Vec<Module>,
    pub(in crate::Runtime::Profile) cache: HashMap<u64, Named>,
    pub(in crate::Runtime::Profile) title_base: u64,
}

impl Namer {
    pub(in crate::Runtime::Profile) fn range(&self, kind: Kind) -> (u64, u64) {
        self.modules
            .iter()
            .find(|m| m.kind == kind)
            .map_or((0, 0), |m| (m.base, m.end))
    }

    pub(in crate::Runtime::Profile) fn name(&mut self, at: u64) -> Named {
        if let Some(n) = self.cache.get(&at) {
            return n.clone();
        }
        let m = self.modules.iter().find(|m| m.base <= at && at < m.end);
        let named = match m {
            None => Named {
                kind: Kind::Title,
                func: "(code outside modules)".into(),
                line: String::new(),
            },
            Some(m) if m.kind == Kind::Title => Named {
                kind: Kind::Title,
                func: String::new(),
                line: String::new(),
            },
            Some(m) => {
                let (f, line) = symbol(at);
                let func = if f.is_empty() {
                    format!("{}+{:#x}", m.name, at - m.base)
                } else if m.kind == Kind::Emu {
                    f
                } else {
                    format!("{}!{f}", m.name)
                };
                let kind = if m.kind == Kind::System && is_yield(&func) {
                    Kind::Yield
                } else if m.kind == Kind::System && is_wait(&func) {
                    Kind::Wait
                } else {
                    m.kind
                };
                Named { kind, func, line }
            }
        };
        if self.cache.len() > 400_000 {
            self.cache.clear();
        }
        self.cache.insert(at, named.clone());
        named
    }
}

// ---------------------------------------------------------------- main thread chains

pub(in crate::Runtime::Profile) const STACK_QWORDS: usize = 2048; // 16 KiB above rsp

pub(in crate::Runtime::Profile) const CHAIN_MAX: usize = 24;

/// The busiest title thread's samples: (rip, emulator return addresses from
/// the innermost frame out to where the title called in; empty when the
/// title's own code is running or the title called the system directly).
pub(in crate::Runtime::Profile) static MAIN: std::sync::Mutex<Vec<(u64, Vec<u64>)>> = std::sync::Mutex::new(Vec::new());

pub(in crate::Runtime::Profile) static MAIN_TID: AtomicU64 = AtomicU64::new(0);

pub(in crate::Runtime::Profile) fn after_call(ra: u64, range: (u64, u64), direct: bool) -> bool {
    if ra < range.0 + 7 || ra >= range.1 {
        return false;
    }
    let mut b = [0u8; 7];
    if direct {
        // SAFETY: inside our own exe's image, whose sections are all readable.
        b = unsafe { std::ptr::read_unaligned((ra - 7) as *const [u8; 7]) };
    } else {
        let mut got = 0usize;
        // SAFETY: a plain read that fails safely (the title's pages may be
        // protected by the emulator).
        if unsafe {
            ReadProcessMemory(
                GetCurrentProcess(),
                (ra - 7) as *const c_void,
                b.as_mut_ptr().cast(),
                7,
                &mut got,
            )
        } == 0
        {
            return false;
        }
    }
    // call rel32 | call r/m forms of 2, 3, 6 and 7 bytes.
    b[2] == 0xE8 || b[5] == 0xFF || b[4] == 0xFF || b[1] == 0xFF || b[0] == 0xFF
}

/// Return addresses into the emulator above rsp, up to the first return
/// address into the title (the title's call into the emulator).
pub(in crate::Runtime::Profile) fn chain(stack: &[u64], emu: (u64, u64), title: (u64, u64)) -> Vec<u64> {
    let mut out = Vec::new();
    for &q in stack {
        if title.0 <= q && q < title.1 && after_call(q, title, false) {
            return out;
        }
        if emu.0 <= q && q < emu.1 && after_call(q, emu, true) {
            out.push(q);
            if out.len() >= CHAIN_MAX {
                return out;
            }
        }
    }
    // No title frame found in the copy: not a call from the title. (A
    // thread of ours, profile submit, has none: its chain stands.)
    if profile_submit() { out } else { Vec::new() }
}

#[derive(Default)]
pub(in crate::Runtime::Profile) struct MainTotals {
    pub(in crate::Runtime::Profile) samples: u64,
    pub(in crate::Runtime::Profile) kinds: [u64; KINDS],
    // outermost emulator function (the title's call in) -> (samples, waiting)
    pub(in crate::Runtime::Profile) entries: HashMap<String, (u64, u64)>,
    // emulator functions anywhere on the chain or at the leaf
    pub(in crate::Runtime::Profile) inclusive: HashMap<String, u64>,
    // the same, counting only samples where the thread waits
    pub(in crate::Runtime::Profile) inclusive_wait: HashMap<String, u64>,
    // emulator leaf functions -> (samples, line -> samples)
    pub(in crate::Runtime::Profile) leaf: HashMap<String, (u64, HashMap<String, u64>)>,
    // system/driver leaf when reached through the emulator -> samples
    pub(in crate::Runtime::Profile) sys_via_emu: HashMap<String, u64>,
}

pub(in crate::Runtime::Profile) static MAIN_TOTALS: std::sync::Mutex<Option<MainTotals>> = std::sync::Mutex::new(None);

pub(in crate::Runtime::Profile) fn tally_main(namer: &mut Namer) {
    let taken: Vec<(u64, Vec<u64>)> =
        std::mem::take(&mut *MAIN.lock().unwrap_or_else(|e| e.into_inner()));
    let mut g = MAIN_TOTALS.lock().unwrap_or_else(|e| e.into_inner());
    let tot = g.get_or_insert_with(MainTotals::default);
    for (rip, ras) in taken {
        let leaf = namer.name(rip);
        tot.samples += 1;
        tot.kinds[leaf.kind as usize] += 1;
        let mut seen: Vec<String> = Vec::new();
        if leaf.kind == Kind::Emu {
            let e = tot.leaf.entry(leaf.func.clone()).or_default();
            e.0 += 1;
            if !leaf.line.is_empty() {
                *e.1.entry(leaf.line.clone()).or_default() += 1;
            }
            seen.push(leaf.func.clone());
        }
        for &ra in &ras {
            let f = namer.name(ra - 1).func;
            if !seen.contains(&f) {
                seen.push(f);
            }
        }
        if !ras.is_empty() && leaf.kind != Kind::Emu && leaf.kind != Kind::Title {
            *tot.sys_via_emu.entry(leaf.func.clone()).or_default() += 1;
        }
        let waits = leaf.kind == Kind::Wait || leaf.kind == Kind::Yield;
        for f in &seen {
            *tot.inclusive.entry(f.clone()).or_default() += 1;
            if waits {
                *tot.inclusive_wait.entry(f.clone()).or_default() += 1;
            }
        }
        let entry = if let Some(f) = seen.last() {
            Some(f.clone())
        } else if leaf.kind != Kind::Title {
            Some(format!("(title calls system directly: {})", leaf.func))
        } else {
            None
        };
        if let Some(entry) = entry {
            let e = tot.entries.entry(entry).or_default();
            e.0 += 1;
            if leaf.kind == Kind::Wait || leaf.kind == Kind::Yield {
                e.1 += 1;
            }
        }
    }
}
