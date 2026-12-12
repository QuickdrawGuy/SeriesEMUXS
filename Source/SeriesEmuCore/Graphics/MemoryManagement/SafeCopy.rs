// A copy that may read a page that is gone: a fault inside the copy
// (anywhere from `semu_read_in_place` to `semu_read_in_place_fault`) returns 1
// instead of crashing. Copies of up to 32 bytes, nearly all of them (the fed
// heap's descriptor and constant bytes, ~11 000 a frame, profiled 10 Dec),
// take two overlapping loads instead of `rep movsb`, whose start-up costs
// more than such a copy; each load stays inside `[src, src + len)`.
#[cfg(target_arch = "x86_64")]
std::arch::global_asm!(
    ".section .text,\"xr\"",
    ".p2align 4",
    ".globl semu_read_in_place",
    ".def semu_read_in_place; .scl 2; .type 32; .endef",
    ".seh_proc semu_read_in_place",
    "semu_read_in_place:",
    "push rdi",
    ".seh_pushreg rdi",
    "push rsi",
    ".seh_pushreg rsi",
    ".seh_endprologue",
    "mov rdi, rcx",
    "mov rsi, rdx",
    "mov rcx, r8",
    "cmp rcx, 32",
    "ja 5f",
    "cmp rcx, 16",
    "jb 2f",
    "movdqu xmm0, xmmword ptr [rsi]",
    "movdqu xmm1, xmmword ptr [rsi + rcx - 16]",
    "movdqu xmmword ptr [rdi], xmm0",
    "movdqu xmmword ptr [rdi + rcx - 16], xmm1",
    "jmp 6f",
    "2:",
    "cmp rcx, 8",
    "jb 3f",
    "mov rax, qword ptr [rsi]",
    "mov rdx, qword ptr [rsi + rcx - 8]",
    "mov qword ptr [rdi], rax",
    "mov qword ptr [rdi + rcx - 8], rdx",
    "jmp 6f",
    "3:",
    "cmp rcx, 4",
    "jb 4f",
    "mov eax, dword ptr [rsi]",
    "mov edx, dword ptr [rsi + rcx - 4]",
    "mov dword ptr [rdi], eax",
    "mov dword ptr [rdi + rcx - 4], edx",
    "jmp 6f",
    "4:",
    "test rcx, rcx",
    "jz 6f",
    "movzx eax, byte ptr [rsi]",
    "movzx edx, byte ptr [rsi + rcx - 1]",
    "mov byte ptr [rdi], al",
    "mov byte ptr [rdi + rcx - 1], dl",
    "cmp rcx, 2",
    "jbe 6f",
    "movzx eax, byte ptr [rsi + 1]",
    "mov byte ptr [rdi + 1], al",
    "jmp 6f",
    "5:",
    ".globl semu_read_in_place_at",
    "semu_read_in_place_at:",
    "rep movsb",
    "6:",
    "xor eax, eax",
    "pop rsi",
    "pop rdi",
    "ret",
    ".globl semu_read_in_place_fault",
    "semu_read_in_place_fault:",
    "mov eax, 1",
    "pop rsi",
    "pop rdi",
    "ret",
    ".seh_endproc",
);

#[cfg(target_arch = "x86_64")]
unsafe extern "C" {

    fn semu_read_in_place(dst: *mut u8, src: *const u8, len: usize) -> u32;

    static semu_read_in_place_fault: u8;
}

#[cfg(target_arch = "x86_64")]
fn install() {
    use windows_sys::Win32::Foundation::{
        EXCEPTION_ACCESS_VIOLATION, EXCEPTION_IN_PAGE_ERROR, NTSTATUS,
    };
    use windows_sys::Win32::System::Diagnostics::Debug::{
        AddVectoredExceptionHandler, EXCEPTION_CONTINUE_EXECUTION, EXCEPTION_CONTINUE_SEARCH,
        EXCEPTION_POINTERS,
    };
    unsafe extern "system" fn on_fault(info: *mut EXCEPTION_POINTERS) -> i32 {
        // SAFETY: the system passes the exception being dispatched and the

        unsafe {
            let r = &*(*info).ExceptionRecord;
            let code = r.ExceptionCode;
            if code != EXCEPTION_ACCESS_VIOLATION as NTSTATUS
                && code != EXCEPTION_IN_PAGE_ERROR as NTSTATUS
            {
                return EXCEPTION_CONTINUE_SEARCH;
            }
            let context = &mut *(*info).ContextRecord;
            let (from, to) = (
                semu_read_in_place as *const () as usize,
                std::ptr::addr_of!(semu_read_in_place_fault) as usize,
            );
            let rip = context.Rip as usize;
            if rip < from || rip >= to {
                return EXCEPTION_CONTINUE_SEARCH;
            }

            context.Rip = std::ptr::addr_of!(semu_read_in_place_fault) as u64;
            EXCEPTION_CONTINUE_EXECUTION
        }
    }
    static ONCE: std::sync::Once = std::sync::Once::new();
    // SAFETY: the handler reads the exception and moves only a thread that

    ONCE.call_once(|| unsafe {
        AddVectoredExceptionHandler(1, Some(on_fault));
    });
}

pub(crate) static NOT_IN_PLACE: [[std::sync::atomic::AtomicU64; 2]; 6] =
    [const { [const { std::sync::atomic::AtomicU64::new(0) }; 2] }; 6];

pub(crate) fn not_in_place(why: usize, len: usize) {
    NOT_IN_PLACE[why][0].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    NOT_IN_PLACE[why][1].fetch_add(len as u64, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) mod How {

    pub(crate) const VIEWS: u8 = 0;

    pub(crate) const GUARDS: u8 = 1;


    pub(crate) const TITLE_DST: u8 = 3;

    pub(crate) const NOT_SHOWN: u8 = 4;

    pub(crate) const CHANGING: u8 = 5;

    pub(crate) const FAULTED: u8 = 6;

    pub(crate) const HEAPS: u8 = 7;

    pub(crate) const NONE: u8 = 8;
}

const NOT_STEP: u8 = u8::MAX;

thread_local! {

    static STEP: std::cell::Cell<u8> = const { std::cell::Cell::new(NOT_STEP) };
}

pub(crate) struct Step(());

impl Step {
}

impl Drop for Step {
    fn drop(&mut self) {
        STEP.with(|s| s.set(NOT_STEP));
    }
}

pub(crate) fn step() -> Step {
    STEP.with(|s| s.set(How::NONE));
    Step(())
}

pub(crate) fn step_read(how: u8) {
    STEP.with(|s| {
        if s.get() == How::NONE {
            s.set(how);
        }
    });
}




pub(crate) fn copy_known(src: *const u8, dst: *mut u8, len: usize) -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        install();
        // SAFETY: `dst` is the caller's mapped writable memory of `len`

        unsafe { semu_read_in_place(dst, src, len) == 0 }
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        let _ = (src, dst, len);
        false
    }
}

pub(crate) fn read(src: *const u8, dst: *mut u8, len: usize) -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        install();

        if crate::Graphics::Regions::in_committed_heap(src as usize, len) {
            // SAFETY: `dst` is the caller's mapped writable memory of `len`

            let done = crate::Graphics::VmCalls::timed(
                || unsafe { semu_read_in_place(dst, src, len) } == 0,
                |_| crate::Graphics::VmCalls::Vm::ReadInPlace,
            );
            step_read(if done { How::HEAPS } else { How::FAULTED });
            return done;
        }

        let Some(_held) = crate::Graphics::Watch::title_memory_reading_now(src as usize, len) else {
            not_in_place(2, len);
            step_read(How::CHANGING);
            return false;
        };

        let shown = crate::Graphics::TitleViews::shown(src as usize, len);
        let taken = if shown {
            How::VIEWS
        } else {
            let why = crate::Graphics::Watch::read_only_why(src as usize, len);
            if why != 0 {
                not_in_place(2 + usize::from(why), len);
                step_read(How::NOT_SHOWN);
                return false;
            }
            How::GUARDS
        };
        // SAFETY: `dst` is the caller's mapped writable memory of `len`

        let done = crate::Graphics::VmCalls::timed(
            || unsafe { semu_read_in_place(dst, src, len) } == 0,
            |_| crate::Graphics::VmCalls::Vm::ReadInPlace,
        );
        step_read(if done { taken } else { How::FAULTED });
        done
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        let _ = (src, dst, len);
        false
    }
}
