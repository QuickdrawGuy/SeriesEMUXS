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
    ".p2align 4",
    ".globl semu_read_in_place_avx2",
    ".def semu_read_in_place_avx2; .scl 2; .type 32; .endef",
    ".seh_proc semu_read_in_place_avx2",
    "semu_read_in_place_avx2:",
    "push rdi",
    ".seh_pushreg rdi",
    "push rsi",
    ".seh_pushreg rsi",
    ".seh_endprologue",
    "mov rdi, rcx",
    "mov rsi, rdx",
    "mov rcx, r8",
    "cmp rcx, 32",
    "jbe 10f",
    "cmp rcx, 128",
    "jb 14f",
    "11:",
    "vmovdqu ymm0, ymmword ptr [rsi]",
    "vmovdqu ymm1, ymmword ptr [rsi + 32]",
    "vmovdqu ymm2, ymmword ptr [rsi + 64]",
    "vmovdqu ymm3, ymmword ptr [rsi + 96]",
    "vmovdqu ymmword ptr [rdi], ymm0",
    "vmovdqu ymmword ptr [rdi + 32], ymm1",
    "vmovdqu ymmword ptr [rdi + 64], ymm2",
    "vmovdqu ymmword ptr [rdi + 96], ymm3",
    "add rsi, 128",
    "add rdi, 128",
    "sub rcx, 128",
    "cmp rcx, 128",
    "jae 11b",
    "test rcx, rcx",
    "jz 15f",
    "vmovdqu ymm0, ymmword ptr [rsi + rcx - 128]",
    "vmovdqu ymm1, ymmword ptr [rsi + rcx - 96]",
    "vmovdqu ymm2, ymmword ptr [rsi + rcx - 64]",
    "vmovdqu ymm3, ymmword ptr [rsi + rcx - 32]",
    "vmovdqu ymmword ptr [rdi + rcx - 128], ymm0",
    "vmovdqu ymmword ptr [rdi + rcx - 96], ymm1",
    "vmovdqu ymmword ptr [rdi + rcx - 64], ymm2",
    "vmovdqu ymmword ptr [rdi + rcx - 32], ymm3",
    "jmp 15f",
    "14:",
    "cmp rcx, 64",
    "jb 13f",
    "vmovdqu ymm0, ymmword ptr [rsi]",
    "vmovdqu ymm1, ymmword ptr [rsi + 32]",
    "vmovdqu ymm2, ymmword ptr [rsi + rcx - 64]",
    "vmovdqu ymm3, ymmword ptr [rsi + rcx - 32]",
    "vmovdqu ymmword ptr [rdi], ymm0",
    "vmovdqu ymmword ptr [rdi + 32], ymm1",
    "vmovdqu ymmword ptr [rdi + rcx - 64], ymm2",
    "vmovdqu ymmword ptr [rdi + rcx - 32], ymm3",
    "jmp 15f",
    "13:",
    "vmovdqu ymm0, ymmword ptr [rsi]",
    "vmovdqu ymm1, ymmword ptr [rsi + rcx - 32]",
    "vmovdqu ymmword ptr [rdi], ymm0",
    "vmovdqu ymmword ptr [rdi + rcx - 32], ymm1",
    "15:",
    "vzeroupper",
    "xor eax, eax",
    "pop rsi",
    "pop rdi",
    "ret",
    "10:",
    "cmp rcx, 16",
    "jb 16f",
    "movdqu xmm0, xmmword ptr [rsi]",
    "movdqu xmm1, xmmword ptr [rsi + rcx - 16]",
    "movdqu xmmword ptr [rdi], xmm0",
    "movdqu xmmword ptr [rdi + rcx - 16], xmm1",
    "jmp 19f",
    "16:",
    "cmp rcx, 8",
    "jb 17f",
    "mov rax, qword ptr [rsi]",
    "mov rdx, qword ptr [rsi + rcx - 8]",
    "mov qword ptr [rdi], rax",
    "mov qword ptr [rdi + rcx - 8], rdx",
    "jmp 19f",
    "17:",
    "cmp rcx, 4",
    "jb 18f",
    "mov eax, dword ptr [rsi]",
    "mov edx, dword ptr [rsi + rcx - 4]",
    "mov dword ptr [rdi], eax",
    "mov dword ptr [rdi + rcx - 4], edx",
    "jmp 19f",
    "18:",
    "test rcx, rcx",
    "jz 19f",
    "movzx eax, byte ptr [rsi]",
    "movzx edx, byte ptr [rsi + rcx - 1]",
    "mov byte ptr [rdi], al",
    "mov byte ptr [rdi + rcx - 1], dl",
    "cmp rcx, 2",
    "jbe 19f",
    "movzx eax, byte ptr [rsi + 1]",
    "mov byte ptr [rdi + 1], al",
    "19:",
    "xor eax, eax",
    "pop rsi",
    "pop rdi",
    "ret",
    ".globl semu_read_in_place_avx2_fault",
    "semu_read_in_place_avx2_fault:",
    "vzeroupper",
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

    fn semu_read_in_place_avx2(dst: *mut u8, src: *const u8, len: usize) -> u32;

    static semu_read_in_place_avx2_fault: u8;
}

#[cfg(target_arch = "x86_64")]
#[inline]
unsafe fn read_in_place_fast(dst: *mut u8, src: *const u8, len: usize) -> u32 {
    static USE_AVX2: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
    let mode = match USE_AVX2.load(std::sync::atomic::Ordering::Relaxed) {
        0 => {
            let detected = if std::is_x86_feature_detected!("avx2") { 2 } else { 1 };
            USE_AVX2.store(detected, std::sync::atomic::Ordering::Relaxed);
            detected
        }
        m => m,
    };
    if mode == 2 {
        unsafe { semu_read_in_place_avx2(dst, src, len) }
    } else {
        unsafe { semu_read_in_place(dst, src, len) }
    }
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
            let rip = context.Rip as usize;
            let (from, to) = (
                semu_read_in_place as *const () as usize,
                std::ptr::addr_of!(semu_read_in_place_fault) as usize,
            );
            if rip >= from && rip < to {
                context.Rip = std::ptr::addr_of!(semu_read_in_place_fault) as u64;
                return EXCEPTION_CONTINUE_EXECUTION;
            }
            let (avx_from, avx_to) = (
                semu_read_in_place_avx2 as *const () as usize,
                std::ptr::addr_of!(semu_read_in_place_avx2_fault) as usize,
            );
            if rip >= avx_from && rip < avx_to {
                context.Rip = std::ptr::addr_of!(semu_read_in_place_avx2_fault) as u64;
                return EXCEPTION_CONTINUE_EXECUTION;
            }
            EXCEPTION_CONTINUE_SEARCH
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

        unsafe { read_in_place_fast(dst, src, len) == 0 }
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
                || unsafe { read_in_place_fast(dst, src, len) } == 0,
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
            || unsafe { read_in_place_fast(dst, src, len) } == 0,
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
