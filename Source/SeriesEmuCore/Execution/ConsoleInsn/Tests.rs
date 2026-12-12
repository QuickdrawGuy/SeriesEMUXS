use super::*;
use windows_sys::Win32::System::Memory::{
    MEM_RELEASE, MEM_RESERVE, PAGE_READONLY, VirtualAlloc, VirtualFree,
};

fn blank_ctx(rip: usize) -> CONTEXT {
    // SAFETY: zeroed CONTEXT is valid for unit-testing register/RIP updates.
    let mut ctx: CONTEXT = unsafe { std::mem::zeroed() };
    ctx.Rip = rip as u64;
    ctx
}

#[test]
fn single_instructions_and_clwb_encodings() {
    let code: [u8; 3] = [0x0F, 0x01, 0xFA];
    let mut ctx = blank_ctx(code.as_ptr() as usize);
    assert_eq!(unsafe { emulate(&mut ctx) }, EXCEPTION_CONTINUE_EXECUTION);
    assert_eq!(ctx.Rip, code.as_ptr() as u64 + 3);

    let code: [u8; 3] = [0x0F, 0x01, 0xFB];
    let mut ctx = blank_ctx(code.as_ptr() as usize);
    assert_eq!(unsafe { emulate(&mut ctx) }, EXCEPTION_CONTINUE_EXECUTION);
    assert_eq!(ctx.Rip, code.as_ptr() as u64 + 3);

    let code: [u8; 3] = [0x0F, 0x01, 0xFD];
    let mut ctx = blank_ctx(code.as_ptr() as usize);
    ctx.Rax = 0xDEAD;
    ctx.Rdx = 0xBEEF;
    assert_eq!(unsafe { emulate(&mut ctx) }, EXCEPTION_CONTINUE_EXECUTION);
    assert_eq!(ctx.Rax, 0);
    assert_eq!(ctx.Rdx, 0);
    assert_eq!(ctx.Rip, code.as_ptr() as u64 + 3);

    let clwb_10: [u8; 10] = [0x66, 0x41, 0x0F, 0xAE, 0xB4, 0x24, 0x40, 0x01, 0x00, 0x00];
    let mut ctx = blank_ctx(clwb_10.as_ptr() as usize);
    assert_eq!(unsafe { emulate(&mut ctx) }, EXCEPTION_CONTINUE_EXECUTION);
    assert_eq!(ctx.Rip, clwb_10.as_ptr() as u64 + 10);

    let clflushopt: [u8; 4] = [0x66, 0x0F, 0xAE, 0x38];
    let mut ctx = blank_ctx(clflushopt.as_ptr() as usize);
    assert_eq!(unsafe { emulate(&mut ctx) }, 0);

    let rdpid_r9: [u8; 5] = [0xF3, 0x41, 0x0F, 0xC7, 0xF9];
    let mut ctx = blank_ctx(rdpid_r9.as_ptr() as usize);
    ctx.R9 = u64::MAX;
    assert_eq!(unsafe { emulate(&mut ctx) }, EXCEPTION_CONTINUE_EXECUTION);
    assert_eq!(ctx.Rip, rdpid_r9.as_ptr() as u64 + 5);
    assert!(ctx.R9 < 1024);
}

#[test]
fn clzero_pointer_compare_loops_step_ahead_and_preserve_guards() {
    #[repr(C, align(64))]
    struct Buf([u8; 64 * 10]);
    let mut buf = Buf([0xAAu8; 64 * 10]);
    let base = buf.0.as_mut_ptr() as usize;
    let start = base + 64;
    let end = start + 64 * 8;

    let loop_jb: [u8; 12] = [
        0x0F, 0x01, 0xFC, 0x48, 0x83, 0xC0, 0x40, 0x4C, 0x39, 0xD0, 0x72, 0xF4,
    ];
    let mut ctx = blank_ctx(loop_jb.as_ptr() as usize);
    ctx.Rax = start as u64;
    ctx.R10 = end as u64;
    assert_eq!(unsafe { emulate(&mut ctx) }, EXCEPTION_CONTINUE_EXECUTION);
    assert_eq!(ctx.Rip, loop_jb.as_ptr() as u64 + loop_jb.len() as u64);
    assert_eq!(ctx.Rax, end as u64);

    assert_ne!(ctx.EFlags & (1 << 6), 0);
    assert_eq!(ctx.EFlags & 1, 0);
    assert!(
        buf.0[..64].iter().all(|&b| b == 0xAA),
        "leading guard untouched"
    );
    assert!(buf.0[64..64 * 9].iter().all(|&b| b == 0), "8 lines zeroed");
    assert!(
        buf.0[64 * 9..].iter().all(|&b| b == 0xAA),
        "trailing guard untouched"
    );

    buf.0.fill(0x55);
    let loop_ja: [u8; 12] = [
        0x0F, 0x01, 0xFC, 0x48, 0x83, 0xC0, 0x40, 0x48, 0x39, 0xC1, 0x77, 0xF4,
    ];
    let mut ctx = blank_ctx(loop_ja.as_ptr() as usize);
    ctx.Rax = start as u64;
    ctx.Rcx = end as u64;
    assert_eq!(unsafe { emulate(&mut ctx) }, EXCEPTION_CONTINUE_EXECUTION);
    assert_eq!(ctx.Rip, loop_ja.as_ptr() as u64 + loop_ja.len() as u64);
    assert_eq!(ctx.Rax, end as u64);
    assert!(buf.0[..64].iter().all(|&b| b == 0x55));
    assert!(buf.0[64..64 * 9].iter().all(|&b| b == 0));
    assert!(buf.0[64 * 9..].iter().all(|&b| b == 0x55));

    buf.0.fill(0x77);
    let loop_jbe: [u8; 12] = [
        0x0F, 0x01, 0xFC, 0x48, 0x83, 0xC0, 0x40, 0x48, 0x39, 0xD0, 0x76, 0xF4,
    ];
    let mut ctx = blank_ctx(loop_jbe.as_ptr() as usize);
    ctx.Rax = start as u64;
    ctx.Rdx = (end - 64) as u64;
    assert_eq!(unsafe { emulate(&mut ctx) }, EXCEPTION_CONTINUE_EXECUTION);
    assert_eq!(ctx.Rip, loop_jbe.as_ptr() as u64 + loop_jbe.len() as u64);
    assert_eq!(ctx.Rax, end as u64);
    assert!(buf.0[..64].iter().all(|&b| b == 0x77));
    assert!(buf.0[64..64 * 9].iter().all(|&b| b == 0));
    assert!(buf.0[64 * 9..].iter().all(|&b| b == 0x77));
}

#[test]
fn clzero_counted_loops_and_dec_preserves_carry() {
    #[repr(C, align(64))]
    struct Buf([u8; 64 * 6]);
    let mut buf = Buf([0xCCu8; 64 * 6]);
    let start = buf.0.as_mut_ptr() as usize + 64;

    let loop_sub: [u8; 13] = [
        0x0F, 0x01, 0xFC, 0x48, 0x83, 0xC0, 0x40, 0x48, 0x83, 0xE9, 0x01, 0x75, 0xF3,
    ];
    let mut ctx = blank_ctx(loop_sub.as_ptr() as usize);
    ctx.Rax = start as u64;
    ctx.Rcx = 4;
    ctx.EFlags = 1;
    assert_eq!(unsafe { emulate(&mut ctx) }, EXCEPTION_CONTINUE_EXECUTION);
    assert_eq!(ctx.Rip, loop_sub.as_ptr() as u64 + loop_sub.len() as u64);
    assert_eq!(ctx.Rax, (start + 4 * 64) as u64);
    assert_eq!(ctx.Rcx, 0);
    assert_eq!(ctx.EFlags & 1, 0, "sub clears CF");
    assert_ne!(ctx.EFlags & (1 << 6), 0, "ZF set on zero");
    assert!(buf.0[..64].iter().all(|&b| b == 0xCC));
    assert!(buf.0[64..64 * 5].iter().all(|&b| b == 0));
    assert!(buf.0[64 * 5..].iter().all(|&b| b == 0xCC));

    buf.0.fill(0x33);
    let loop_dec: [u8; 12] = [
        0x0F, 0x01, 0xFC, 0x48, 0x83, 0xC0, 0x40, 0x49, 0xFF, 0xC9, 0x75, 0xF4,
    ];
    let mut ctx = blank_ctx(loop_dec.as_ptr() as usize);
    ctx.Rax = start as u64;
    ctx.R9 = 4;
    ctx.EFlags = 1;
    assert_eq!(unsafe { emulate(&mut ctx) }, EXCEPTION_CONTINUE_EXECUTION);
    assert_eq!(ctx.Rip, loop_dec.as_ptr() as u64 + loop_dec.len() as u64);
    assert_eq!(ctx.Rax, (start + 4 * 64) as u64);
    assert_eq!(ctx.R9, 0);
    assert_eq!(ctx.EFlags & 1, 1, "dec preserves CF");
    assert_ne!(ctx.EFlags & (1 << 6), 0, "ZF set on zero");
    assert!(buf.0[..64].iter().all(|&b| b == 0x33));
    assert!(buf.0[64..64 * 5].iter().all(|&b| b == 0));
    assert!(buf.0[64 * 5..].iter().all(|&b| b == 0x33));
}

#[test]
fn writable_cache_eliminates_repeated_virtual_query_and_rejects_readonly() {
    std::thread::spawn(|| {
        // SAFETY: allocates a committed read-write page.
        let rw = unsafe {
            VirtualAlloc(
                std::ptr::null(),
                4096,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_READWRITE,
            )
        };
        assert!(!rw.is_null());
        let code: [u8; 3] = [0x0F, 0x01, 0xFC];
        let mut ctx = blank_ctx(code.as_ptr() as usize);
        ctx.Rax = rw as u64;
        assert_eq!(unsafe { emulate(&mut ctx) }, EXCEPTION_CONTINUE_EXECUTION);
        let q1 = virtual_query_count();

        ctx.Rip = code.as_ptr() as u64;
        ctx.Rax = rw as u64 + 64;
        assert_eq!(unsafe { emulate(&mut ctx) }, EXCEPTION_CONTINUE_EXECUTION);
        let q2 = virtual_query_count();
        assert_eq!(q1, q2, "cached writable region must avoid VirtualQuery");

        // SAFETY: allocates a read-only page; clzero must refuse without faulting.
        let ro = unsafe {
            VirtualAlloc(
                std::ptr::null(),
                4096,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_READONLY,
            )
        };
        assert!(!ro.is_null());
        ctx.Rip = code.as_ptr() as u64;
        ctx.Rax = ro as u64;
        assert_eq!(unsafe { emulate(&mut ctx) }, 0);

        // SAFETY: freeing allocations made above.
        unsafe {
            VirtualFree(rw, 0, MEM_RELEASE);
            VirtualFree(ro, 0, MEM_RELEASE);
        }
    })
    .join()
    .unwrap();
}
