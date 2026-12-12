use super::*;

pub const PROVIDER: Guid = Guid {
    data1: 0x073b_7dcb,
    data2: 0x1fcf,
    data3: 0x4030,
    data4: [0x94, 0xbe, 0xe3, 0xc9, 0xeb, 0x62, 0x34, 0x28],
};

pub const E_PENDING: HRESULT = 0x8000_000A_u32 as i32;

pub const E_ABORT: HRESULT = 0x8000_4004_u32 as i32;

pub const E_NOTIMPL: HRESULT = 0x8000_4001_u32 as i32;

pub const E_INVALIDARG: HRESULT = 0x8007_0057_u32 as i32;

pub const E_NOT_SUFFICIENT_BUFFER: HRESULT = 0x8007_007A_u32 as i32;

pub const E_ILLEGAL_METHOD_CALL: HRESULT = 0x8000_000E_u32 as i32;

pub(in crate::Runtime::Modules::XAsync) const WORK: u32 = 0;

pub(in crate::Runtime::Modules::XAsync) const COMPLETION: u32 = 1;

pub(in crate::Runtime::Modules::XAsync) const INFINITE: u32 = u32::MAX;

pub(in crate::Runtime::Modules::XAsync) type Callback = extern "system" fn(*mut c_void, bool);

pub(in crate::Runtime::Modules::XAsync) type MonitorCallback = extern "system" fn(*mut c_void, *const Queue, u32);

pub(in crate::Runtime::Modules::XAsync) type TerminatedCallback = extern "system" fn(*mut c_void);

pub(in crate::Runtime::Modules::XAsync) type CompletionRoutine = extern "system" fn(*mut AsyncBlock);

pub(in crate::Runtime::Modules::XAsync) type Provider = extern "system" fn(u32, *const ProviderData) -> HRESULT;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::Runtime::Modules::XAsync) enum Mode {
    Manual,
    ThreadPool,
    Serialized,
    Immediate,
}

impl Mode {
    pub(in crate::Runtime::Modules::XAsync) fn from_raw(mode: u32) -> Option<Mode> {
        [
            Mode::Manual,
            Mode::ThreadPool,
            Mode::Serialized,
            Mode::Immediate,
        ]
        .get(mode as usize)
        .copied()
    }
}

#[derive(Clone, Copy)]
pub(in crate::Runtime::Modules::XAsync) struct Task {
    pub(in crate::Runtime::Modules::XAsync) context: usize,
    pub(in crate::Runtime::Modules::XAsync) callback: usize,
}

impl Task {
    pub(in crate::Runtime::Modules::XAsync) fn new(context: *mut c_void, callback: Callback) -> Task {
        Task {
            context: context as usize,
            callback: callback as usize,
        }
    }

    pub(in crate::Runtime::Modules::XAsync) fn run(self, canceled: bool) {
        // SAFETY: built from a `Callback` in `new`.
        let callback: Callback = unsafe { std::mem::transmute(self.callback) };
        callback(self.context as *mut c_void, canceled);
    }
}

pub(in crate::Runtime::Modules::XAsync) struct Port {
    pub(in crate::Runtime::Modules::XAsync) mode: Mode,
    pub(in crate::Runtime::Modules::XAsync) tasks: Mutex<VecDeque<Task>>,
    pub(in crate::Runtime::Modules::XAsync) ready: Condvar,
}

impl Port {
    pub(in crate::Runtime::Modules::XAsync) fn new(mode: Mode) -> Arc<Port> {
        let port = Arc::new(Port {
            mode,
            tasks: Mutex::default(),
            ready: Condvar::new(),
        });
        if mode == Mode::Serialized {
            let worker = port.clone();
            std::thread::spawn(move || {
                crate::Profiling::thread_name("xasync: serialized port");
                super::super::Placement::title_thread();
                loop {
                    match worker.take(1000, || false) {
                        Some(task) => task.run(false),
                        None if Arc::strong_count(&worker) == 1 => break,
                        None => {}
                    }
                }
            });
        }
        port
    }

    pub(in crate::Runtime::Modules::XAsync) fn submit(&self, task: Task) {
        match self.mode {
            Mode::Immediate => task.run(false),
            Mode::ThreadPool => POOL.submit(task),
            Mode::Manual | Mode::Serialized => {
                lock(&self.tasks).push_back(task);
                self.ready.notify_one();
            }
        }
    }

    pub(in crate::Runtime::Modules::XAsync) fn take(&self, timeout_ms: u32, ended: impl Fn() -> bool) -> Option<Task> {
        let waiting = |t: &mut VecDeque<Task>| t.is_empty() && !ended();
        let tasks = lock(&self.tasks);
        let mut tasks = if timeout_ms == INFINITE {
            self.ready
                .wait_while(tasks, waiting)
                .unwrap_or_else(|e| e.into_inner())
        } else {
            let timeout = Duration::from_millis(timeout_ms.into());
            self.ready
                .wait_timeout_while(tasks, timeout, waiting)
                .unwrap_or_else(|e| e.into_inner())
                .0
        };
        tasks.pop_front()
    }
}

pub(in crate::Runtime::Modules::XAsync) struct Pool {
    pub(in crate::Runtime::Modules::XAsync) state: Mutex<(VecDeque<Task>, usize)>,
    pub(in crate::Runtime::Modules::XAsync) ready: Condvar,
}

pub(in crate::Runtime::Modules::XAsync) static POOL: Pool = Pool {
    state: Mutex::new((VecDeque::new(), 0)),
    ready: Condvar::new(),
};

impl Pool {
    pub(in crate::Runtime::Modules::XAsync) fn submit(&'static self, task: Task) {
        let mut state = lock(&self.state);
        state.0.push_back(task);
        if state.0.len() > state.1 {
            std::thread::spawn(move || {
                crate::Profiling::thread_name("xasync: worker");
                super::super::Placement::title_thread();
                self.work()
            });
        } else {
            self.ready.notify_one();
        }
    }

    pub(in crate::Runtime::Modules::XAsync) fn work(&self) {
        let mut state = lock(&self.state);
        loop {
            while state.0.is_empty() {
                state.1 += 1;
                state = self.ready.wait(state).unwrap_or_else(|e| e.into_inner());
                state.1 -= 1;
            }
            let task = state.0.pop_front();
            drop(state);
            if let Some(task) = task {
                task.run(false);
            }
            state = lock(&self.state);
        }
    }
}

pub struct Queue {
    pub(in crate::Runtime::Modules::XAsync) ports: [Arc<Port>; 2],
    pub(in crate::Runtime::Modules::XAsync) monitors: Mutex<Vec<(u64, usize, usize)>>,
    pub(in crate::Runtime::Modules::XAsync) terminated: AtomicBool,
}

impl Queue {
    pub(in crate::Runtime::Modules::XAsync) fn new(ports: [Arc<Port>; 2]) -> Arc<Queue> {
        Arc::new(Queue {
            ports,
            monitors: Mutex::default(),
            terminated: AtomicBool::new(false),
        })
    }

    pub(in crate::Runtime::Modules::XAsync) fn submit(self: &Arc<Self>, port: u32, delay_ms: u32, task: Task) -> HRESULT {
        if port > COMPLETION {
            return E_INVALIDARG;
        }
        if self.terminated.load(Ordering::Acquire) {
            return E_ABORT;
        }
        if delay_ms == 0 {
            self.deliver(port, task);
        } else {
            let queue = self.clone();
            std::thread::spawn(move || {
                super::super::Placement::title_thread();
                std::thread::sleep(Duration::from_millis(delay_ms.into()));
                queue.deliver(port, task);
            });
        }
        S_OK
    }

    pub(in crate::Runtime::Modules::XAsync) fn deliver(self: &Arc<Self>, port: u32, task: Task) {
        self.ports[port as usize].submit(task);

        let monitors = lock(&self.monitors).clone();
        for (_, context, callback) in monitors {
            // SAFETY: stored from a `MonitorCallback` in `register_monitor`.
            let callback: MonitorCallback = unsafe { std::mem::transmute(callback) };
            callback(context as *mut c_void, Arc::as_ptr(self), port);
        }
    }
}

pub(in crate::Runtime::Modules::XAsync) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub(in crate::Runtime::Modules::XAsync) static PROCESS_QUEUE: Mutex<Option<Option<Arc<Queue>>>> = Mutex::new(None);

pub(in crate::Runtime::Modules::XAsync) fn process_queue() -> Option<Arc<Queue>> {
    lock(&PROCESS_QUEUE)
        .get_or_insert_with(|| {
            Some(Queue::new([
                Port::new(Mode::ThreadPool),
                Port::new(Mode::ThreadPool),
            ]))
        })
        .clone()
}

pub(in crate::Runtime::Modules::XAsync) fn queue(handle: *const Queue) -> Option<Arc<Queue>> {
    if handle.is_null() {
        return process_queue();
    }
    // SAFETY: a handle we returned, which the title has not closed.
    unsafe {
        Arc::increment_strong_count(handle);
        Some(Arc::from_raw(handle))
    }
}

pub fn XTaskQueueCreate(work: u32, completion: u32, out: *mut *const Queue) -> HRESULT {
    let (Some(work), Some(completion)) = (Mode::from_raw(work), Mode::from_raw(completion)) else {
        return E_INVALIDARG;
    };
    if out.is_null() {
        return E_INVALIDARG;
    }
    let queue = Queue::new([Port::new(work), Port::new(completion)]);
    // SAFETY: checked non-null; the title passes room for a handle.
    unsafe { out.write(Arc::into_raw(queue)) };
    S_OK
}

pub fn XTaskQueueGetPort(handle: *const Queue, port: u32, out: *mut *const c_void) -> HRESULT {
    let Some(queue) = queue(handle) else {
        return E_INVALIDARG;
    };
    if port > COMPLETION || out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: checked non-null.
    unsafe { out.write(Arc::as_ptr(&queue.ports[port as usize]).cast()) };
    S_OK
}

pub fn XTaskQueueCreateComposite(
    work: *const c_void,
    completion: *const c_void,
    out: *mut *const Queue,
) -> HRESULT {
    if work.is_null() || completion.is_null() || out.is_null() {
        return E_INVALIDARG;
    }
    let port = |p: *const c_void| {
        // SAFETY: a port handle from `XTaskQueueGetPort`, whose queue is open.
        unsafe {
            Arc::increment_strong_count(p.cast::<Port>());
            Arc::from_raw(p.cast::<Port>())
        }
    };
    let queue = Queue::new([port(work), port(completion)]);
    // SAFETY: checked non-null.
    unsafe { out.write(Arc::into_raw(queue)) };
    S_OK
}

pub fn XTaskQueueDuplicateHandle(handle: *const Queue, out: *mut *const Queue) -> HRESULT {
    match queue(handle) {
        Some(queue) if !out.is_null() => {
            // SAFETY: checked non-null.
            unsafe { out.write(Arc::into_raw(queue)) };
            S_OK
        }
        _ => E_INVALIDARG,
    }
}

pub fn XTaskQueueCloseHandle(handle: *const Queue) {
    if !handle.is_null() {
        // SAFETY: a handle we returned; this drops its reference.
        unsafe { Arc::decrement_strong_count(handle) };
    }
}

pub fn XTaskQueueDispatch(handle: *const Queue, port: u32, timeout_ms: u32) -> bool {
    let Some(queue) = queue(handle) else {
        return false;
    };
    let Some(port) = queue.ports.get(port as usize) else {
        return false;
    };
    if port.mode != Mode::Manual {
        return false;
    }
    match port.take(timeout_ms, || queue.terminated.load(Ordering::Acquire)) {
        Some(task) => {
            task.run(false);
            true
        }
        None => false,
    }
}

pub fn XTaskQueueSubmitDelayedCallback(
    handle: *const Queue,
    port: u32,
    delay_ms: u32,
    context: *mut c_void,
    callback: Option<Callback>,
) -> HRESULT {
    match (queue(handle), callback) {
        (Some(queue), Some(callback)) => queue.submit(port, delay_ms, Task::new(context, callback)),
        _ => E_INVALIDARG,
    }
}

pub fn XTaskQueueTerminate(
    handle: *const Queue,
    _wait: bool,
    context: *mut c_void,
    callback: Option<TerminatedCallback>,
) -> HRESULT {
    let Some(queue) = queue(handle) else {
        return E_INVALIDARG;
    };
    queue.terminated.store(true, Ordering::Release);
    for port in &queue.ports {
        let pending: Vec<Task> = lock(&port.tasks).drain(..).collect();

        port.ready.notify_all();
        for task in pending {
            task.run(true);
        }
    }
    if let Some(callback) = callback {
        callback(context);
    }
    S_OK
}

pub(in crate::Runtime::Modules::XAsync) static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);

pub fn XTaskQueueRegisterMonitor(
    handle: *const Queue,
    context: *mut c_void,
    callback: Option<MonitorCallback>,
    token: *mut u64,
) -> HRESULT {
    let (Some(queue), Some(callback)) = (queue(handle), callback) else {
        return E_INVALIDARG;
    };
    if token.is_null() {
        return E_INVALIDARG;
    }
    let id = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
    lock(&queue.monitors).push((id, context as usize, callback as usize));
    // SAFETY: checked non-null.
    unsafe { token.write(id) };
    S_OK
}

pub fn XTaskQueueUnregisterMonitor(handle: *const Queue, token: u64) {
    if let Some(queue) = queue(handle) {
        lock(&queue.monitors).retain(|m| m.0 != token);
    }
}

pub fn XTaskQueueGetCurrentProcessTaskQueue(out: *mut *const Queue) -> bool {
    let found = process_queue();
    if !out.is_null() {
        // SAFETY: checked non-null.
        unsafe { out.write(found.clone().map_or(std::ptr::null(), Arc::into_raw)) };
    }
    found.is_some()
}

pub fn XTaskQueueSetCurrentProcessTaskQueue(handle: *const Queue) {
    let new = if handle.is_null() {
        None
    } else {
        queue(handle)
    };
    *lock(&PROCESS_QUEUE) = Some(new);
}

#[repr(C)]
pub struct AsyncBlock {
    pub queue: *const Queue,
    pub context: *mut c_void,
    pub callback: Option<CompletionRoutine>,

    pub internal: [usize; 4],
}

#[repr(C)]
pub struct ProviderData {
    pub block: *mut AsyncBlock,
    pub buffer_size: usize,
    pub buffer: *mut c_void,
    pub context: *mut c_void,
}

pub(in crate::Runtime::Modules::XAsync) const OP_BEGIN: u32 = 0;

pub(in crate::Runtime::Modules::XAsync) const OP_DO_WORK: u32 = 1;

pub(in crate::Runtime::Modules::XAsync) const OP_GET_RESULT: u32 = 2;

pub(in crate::Runtime::Modules::XAsync) const OP_CANCEL: u32 = 3;

pub(in crate::Runtime::Modules::XAsync) const OP_CLEANUP: u32 = 4;

pub(in crate::Runtime::Modules::XAsync) struct Call {
    pub(in crate::Runtime::Modules::XAsync) provider: Provider,
    pub(in crate::Runtime::Modules::XAsync) context: usize,
    pub(in crate::Runtime::Modules::XAsync) identity: usize,
    pub(in crate::Runtime::Modules::XAsync) done: Mutex<bool>,
    pub(in crate::Runtime::Modules::XAsync) finished: Condvar,
}

impl Call {
    pub(in crate::Runtime::Modules::XAsync) fn provider(
        &self,
        op: u32,
        block: *mut AsyncBlock,
        size: usize,
        buffer: *mut c_void,
    ) -> HRESULT {
        let data = ProviderData {
            block,
            buffer_size: size,
            buffer,
            context: self.context as *mut c_void,
        };
        (self.provider)(op, &data)
    }
}

pub(in crate::Runtime::Modules::XAsync) static CALLS: LazyLock<Mutex<HashMap<usize, Arc<Call>>>> = LazyLock::new(Default::default);

pub(in crate::Runtime::Modules::XAsync) fn call(block: *mut AsyncBlock) -> Option<Arc<Call>> {
    lock(&CALLS).get(&(block as usize)).cloned()
}

pub(in crate::Runtime::Modules::XAsync) fn words(block: *mut AsyncBlock) -> (&'static AtomicUsize, &'static AtomicUsize) {
    // SAFETY: app block outlives the call; its system area is ours.
    unsafe {
        let internal = std::ptr::addr_of_mut!((*block).internal).cast::<AtomicUsize>();
        (&*internal.add(1), &*internal.add(2))
    }
}

pub(in crate::Runtime::Modules::XAsync) fn status(block: *mut AsyncBlock) -> HRESULT {
    words(block).0.load(Ordering::Acquire) as u32 as i32
}

pub(in crate::Runtime::Modules::XAsync) fn release(block: *mut AsyncBlock) {
    let removed = lock(&CALLS).remove(&(block as usize));
    if let Some(call) = removed {
        call.provider(OP_CLEANUP, block, 0, std::ptr::null_mut());
    }
}

pub fn XAsyncBegin(
    block: *mut AsyncBlock,
    context: *mut c_void,
    identity: *const c_void,
    _identity_name: *const u8,
    provider: Option<Provider>,
) -> HRESULT {
    let Some(provider) = provider else {
        return E_INVALIDARG;
    };
    if block.is_null() || call(block).is_some() {
        return E_INVALIDARG;
    }
    let (status, size) = words(block);
    status.store(E_PENDING as u32 as usize, Ordering::Release);
    size.store(0, Ordering::Release);
    let call = Arc::new(Call {
        provider,
        context: context as usize,
        identity: identity as usize,
        done: Mutex::new(false),
        finished: Condvar::new(),
    });
    lock(&CALLS).insert(block as usize, call.clone());

    let hr = call.provider(OP_BEGIN, block, 0, std::ptr::null_mut());
    if hr < 0 {
        XAsyncComplete(block, hr, 0);
    }
    S_OK
}

pub fn XAsyncSchedule(block: *mut AsyncBlock, delay_ms: u32) -> HRESULT {
    extern "system" fn work(block: *mut c_void, canceled: bool) {
        let block = block.cast::<AsyncBlock>();
        let Some(call) = call(block) else { return };
        let hr = if canceled {
            E_ABORT
        } else {
            call.provider(OP_DO_WORK, block, 0, std::ptr::null_mut())
        };
        if hr != E_PENDING {
            XAsyncComplete(block, hr, 0);
        }
    }
    if block.is_null() || call(block).is_none() {
        return E_INVALIDARG;
    }
    // SAFETY: a block in flight is valid.
    let handle = unsafe { (*block).queue };
    match queue(handle) {
        Some(queue) => queue.submit(WORK, delay_ms, Task::new(block.cast(), work)),
        None => E_INVALIDARG,
    }
}
