use super::*;

pub(in crate::Codecs::BcPack::Fast) fn run_strip_pipeline<
    const LANES: usize,
    const PER: usize,
    const STRIDE: usize,
    const BLOCK: usize,
    F,
    B,
>(
    widths: &[u8; LANES],
    src: &[u8],
    dst: &mut [u8],
    tables: &Tables,
    try_dispatch: F,
    fallback: impl FnOnce(&[u8], &mut [u8], &Tables) -> Result<(), Error>,
    run_stage_b: B,
) -> Result<(), Error>
where
    F: FnOnce(Box<dyn FnOnce() + Send>) -> Result<(), Box<dyn FnOnce() + Send>>,
    B: FnOnce(&StripPipe<STRIDE>, &mut [u8], &Tables) -> Result<(), Error> + Send + 'static,
{
    use std::sync::atomic::Ordering::{Acquire, Release};

    let pipe = std::sync::Arc::new(StripPipe::<STRIDE>::new());
    let pipe_b = std::sync::Arc::clone(&pipe);
    let dst_addr = dst.as_mut_ptr() as usize;
    let dst_len = dst.len();
    let tables_addr = std::ptr::from_ref(tables) as usize;

    let task: Box<dyn FnOnce() + Send> = Box::new(move || {
        let _signal = StageBDoneSignal(std::sync::Arc::clone(&pipe_b));
        // SAFETY: `StageBJoinGuard` in the caller guarantees `dst` and `tables`

        let (out_slice, tbl_ref) = unsafe {
            (
                std::slice::from_raw_parts_mut(dst_addr as *mut u8, dst_len),
                &*(tables_addr as *const Tables),
            )
        };
        if let Err(e) = run_stage_b(&pipe_b, out_slice, tbl_ref) {
            *pipe_b
                .consumer_err
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = Some(e);
            pipe_b.consumer_abort.store(true, Release);
        }
    });

    if try_dispatch(task).is_err() {
        return fallback(src, dst, tables);
    }

    let mut guard = StageBJoinGuard {
        pipe: std::sync::Arc::clone(&pipe),
        dispatched: true,
    };

    let total_blocks = dst_len / BLOCK;
    let mut lanes = [Lane::new(total_blocks * PER); LANES];
    let mut src_pos = 0usize;
    let mut strip_idx = 0usize;
    let mut remaining = total_blocks;
    let mut stage_a_err: Option<Error> = None;

    while remaining > 0 {
        let n = remaining.min(STRIP);
        let mut spins = 0u32;
        while strip_idx.saturating_sub(pipe.consumed.load(Acquire)) >= PIPE_SLOTS {
            if pipe.consumer_abort.load(Acquire) {
                break;
            }
            if spins < 64 {
                std::hint::spin_loop();
                spins += 1;
            } else {
                std::thread::yield_now();
            }
        }
        if pipe.consumer_abort.load(Acquire) {
            break;
        }
        let slot_idx = strip_idx & (PIPE_SLOTS - 1);
        let res = {
            let mut slot = pipe.slots[slot_idx]
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            lanes_strip::<LANES, PER, STRIDE>(
                tables,
                widths,
                &mut lanes,
                src,
                &mut src_pos,
                &mut slot[..n],
            )
        };
        if let Err(e) = res {
            stage_a_err = Some(e);
            break;
        }
        pipe.lens[slot_idx].store(n, Release);
        strip_idx += 1;
        pipe.produced.store(strip_idx, Release);
        remaining -= n;
    }

    pipe.producer_done.store(true, Release);
    if stage_a_err.is_some() {
        pipe.consumer_abort.store(true, Release);
    }
    pipe.wait_stage_b_done();
    guard.dispatched = false;

    if let Some(e) = stage_a_err {
        return Err(e);
    }
    if let Some(e) = pipe
        .consumer_err
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
    {
        return Err(e);
    }
    Ok(())
}

#[inline(always)]
pub(in crate::Codecs::BcPack::Fast) fn consume_strips<const STRIDE: usize, const BLOCK: usize>(
    pipe: &StripPipe<STRIDE>,
    dst: &mut [u8],
    mut f: impl FnMut(&[[u8; STRIDE]], &mut [u8], usize) -> Result<(), Error>,
) -> Result<(), Error> {
    use std::sync::atomic::Ordering::{Acquire, Release};

    let mut strip_idx = 0usize;
    let mut block_base = 0usize;
    for out_strip in dst.chunks_mut(STRIP * BLOCK) {
        let mut spins = 0u32;
        while strip_idx >= pipe.produced.load(Acquire) {
            if pipe.consumer_abort.load(Acquire) {
                return Ok(());
            }
            if pipe.producer_done.load(Acquire) && strip_idx >= pipe.produced.load(Acquire) {
                return Ok(());
            }
            if spins < 64 {
                std::hint::spin_loop();
                spins += 1;
            } else {
                std::thread::yield_now();
            }
        }
        let slot_idx = strip_idx & (PIPE_SLOTS - 1);
        let n = pipe.lens[slot_idx].load(Acquire);
        {
            let slot = pipe.slots[slot_idx]
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            f(&slot[..n], out_strip, block_base)?;
        }
        strip_idx += 1;
        pipe.consumed.store(strip_idx, Release);
        block_base += n;
    }
    Ok(())
}

pub(in crate::Codecs::BcPack::Fast) fn decode_bc1_pipelined<F>(
    src: &[u8],
    dst: &mut [u8],
    t: &Tables,
    try_dispatch: F,
) -> Result<(), Error>
where
    F: FnOnce(Box<dyn FnOnce() + Send>) -> Result<(), Box<dyn FnOnce() + Send>>,
{
    run_strip_pipeline::<12, 1, 12, 8, _, _>(
        &BC1_WIDTHS,
        src,
        dst,
        t,
        try_dispatch,
        decode_bc1,
        |pipe, out, tables| {
            let mut history = [Bc1Entry::default(); HISTORY];
            consume_strips::<12, 8>(pipe, out, |recs, strip, base| {
                reconstruct_bc1_strip(recs, strip, base, &mut history, tables);
                Ok(())
            })
        },
    )
}

pub(in crate::Codecs::BcPack::Fast) fn decode_bc2_pipelined<F>(
    src: &[u8],
    dst: &mut [u8],
    t: &Tables,
    try_dispatch: F,
) -> Result<(), Error>
where
    F: FnOnce(Box<dyn FnOnce() + Send>) -> Result<(), Box<dyn FnOnce() + Send>>,
{
    run_strip_pipeline::<15, 2, 30, 16, _, _>(
        &BC2_WIDTHS,
        src,
        dst,
        t,
        try_dispatch,
        decode_bc2,
        |pipe, out, _tables| {
            let zero = ([0u8; 16], [0u8; 6], [0u8; 16]);
            let mut history = [zero; HISTORY];
            consume_strips::<30, 16>(pipe, out, |recs, strip, base| {
                reconstruct_bc2_strip(recs, strip, base, &mut history);
                Ok(())
            })
        },
    )
}

pub(in crate::Codecs::BcPack::Fast) fn decode_bc3_pipelined<F>(
    src: &[u8],
    dst: &mut [u8],
    t: &Tables,
    try_dispatch: F,
) -> Result<(), Error>
where
    F: FnOnce(Box<dyn FnOnce() + Send>) -> Result<(), Box<dyn FnOnce() + Send>>,
{
    run_strip_pipeline::<12, 2, 24, 16, _, _>(
        &BC3_WIDTHS,
        src,
        dst,
        t,
        try_dispatch,
        decode_bc3,
        |pipe, out, tables| {
            let mut history = [Bc3Entry::default(); HISTORY];
            consume_strips::<24, 16>(pipe, out, |recs, strip, base| {
                reconstruct_bc3_strip(recs, strip, base, &mut history, tables);
                Ok(())
            })
        },
    )
}

pub(in crate::Codecs::BcPack::Fast) fn decode_bc4_pipelined<F>(
    src: &[u8],
    dst: &mut [u8],
    t: &Tables,
    try_dispatch: F,
) -> Result<(), Error>
where
    F: FnOnce(Box<dyn FnOnce() + Send>) -> Result<(), Box<dyn FnOnce() + Send>>,
{
    run_strip_pipeline::<12, 1, 12, 8, _, _>(
        &BC4_WIDTHS,
        src,
        dst,
        t,
        try_dispatch,
        decode_bc4,
        |pipe, out, tables| {
            let mut history = [Bc4Entry::default(); HISTORY];
            consume_strips::<12, 8>(pipe, out, |recs, strip, base| {
                reconstruct_bc4_strip(recs, strip, base, &mut history, tables);
                Ok(())
            })
        },
    )
}

pub(in crate::Codecs::BcPack::Fast) fn decode_bc5_pipelined<F>(
    src: &[u8],
    dst: &mut [u8],
    t: &Tables,
    try_dispatch: F,
) -> Result<(), Error>
where
    F: FnOnce(Box<dyn FnOnce() + Send>) -> Result<(), Box<dyn FnOnce() + Send>>,
{
    run_strip_pipeline::<12, 2, 24, 16, _, _>(
        &BC5_WIDTHS,
        src,
        dst,
        t,
        try_dispatch,
        decode_bc5,
        |pipe, out, tables| {
            let mut history = [Bc5Entry::default(); HISTORY];
            consume_strips::<24, 16>(pipe, out, |recs, strip, base| {
                reconstruct_bc5_strip(recs, strip, base, &mut history, tables);
                Ok(())
            })
        },
    )
}

pub(in crate::Codecs::BcPack::Fast) fn decode_bc6_pipelined<F>(
    src: &[u8],
    dst: &mut [u8],
    t: &Tables,
    try_dispatch: F,
) -> Result<(), Error>
where
    F: FnOnce(Box<dyn FnOnce() + Send>) -> Result<(), Box<dyn FnOnce() + Send>>,
{
    run_strip_pipeline::<16, 2, 32, 16, _, _>(
        &BC6_WIDTHS,
        src,
        dst,
        t,
        try_dispatch,
        decode_bc6,
        |pipe, out, tables| {
            BC6_HISTORY.with_borrow_mut(|history| {
                let history: &mut [(Bc6Ep, Bc6Ix); HISTORY] = history;
                consume_strips::<32, 16>(pipe, out, |recs, strip, base| {
                    reconstruct_bc6_strip(recs, strip, base, history, tables)
                })
            })
        },
    )
}

pub(in crate::Codecs::BcPack::Fast) fn decode_bc7_pipelined<F>(
    src: &[u8],
    dst: &mut [u8],
    t: &Tables,
    try_dispatch: F,
) -> Result<(), Error>
where
    F: FnOnce(Box<dyn FnOnce() + Send>) -> Result<(), Box<dyn FnOnce() + Send>>,
{
    run_strip_pipeline::<16, 2, 32, 16, _, _>(
        &BC7_WIDTHS,
        src,
        dst,
        t,
        try_dispatch,
        decode_bc7,
        |pipe, out, tables| {
            BC7_HISTORY.with_borrow_mut(|history| {
                let history: &mut [(Bc7Ep, Bc7Ix); HISTORY] = history;
                consume_strips::<32, 16>(pipe, out, |recs, strip, base| {
                    reconstruct_bc7_strip(recs, strip, base, history, tables)
                })
            })
        },
    )
}
