use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use crate::Graphics::Finals::{Class, Ended};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Windows {
    pub cpu: usize,

    pub size: usize,

    pub gpu: usize,
}

impl Windows {
    pub(crate) fn bound(&self, at: usize) -> usize {
        if at >= self.cpu && at - self.cpu < self.size {
            at - self.cpu + self.gpu
        } else {
            at
        }
    }
}

static WINDOWS: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];

fn windows() -> Option<Windows> {
    let w = Windows {
        cpu: WINDOWS[0].load(Relaxed),
        size: WINDOWS[1].load(Relaxed),
        gpu: WINDOWS[2].load(Relaxed),
    };
    (w.size != 0).then_some(w)
}

fn note_windows(w: Windows) {
    if WINDOWS[1].load(Relaxed) == w.size
        && WINDOWS[0].load(Relaxed) == w.cpu
        && WINDOWS[2].load(Relaxed) == w.gpu
    {
        return;
    }
    WINDOWS[0].store(w.cpu, Relaxed);
    WINDOWS[2].store(w.gpu, Relaxed);
    WINDOWS[1].store(w.size, Relaxed);
    tracing::debug!(
        cpu = format_args!("{:#x}", w.cpu),
        gpu = format_args!("{:#x}", w.gpu),
        size = format_args!("{:#x}", w.size),
        "streamed chunks: the pager's windows (a chunk's range is kept at its window-B address, which the GPU is given)"
    );
}

pub(crate) fn alias(at: usize) -> Option<usize> {
    let w = windows()?;
    let bound = w.bound(at);
    (bound != at).then_some(bound)
}


pub fn placed(windows: Windows, chunks: &[(usize, usize)]) {
    let _zone = crate::Profiling::zone_fine!("streamed: chunks placed");
    note_windows(windows);
    let chunks: Vec<(usize, usize)> = chunks
        .iter()
        .copied()
        .filter(|&(title, size)| title != 0 && size != 0)
        .collect();

    let given = crate::Graphics::Mips::placed_pages(&chunks);
    crate::Graphics::Mips::placed_arena_textures(&chunks);
    for &(title, size) in &chunks {
        let start = windows.bound(title);
        let Some(end) = start.checked_add(size) else {
            continue;
        };
        crate::Graphics::Finals::make(Class::Streamed, start, end, title, "a placement");
    }
    give_up(&given);
}

fn give_up(pages: &[(usize, usize)]) {
    use windows_sys::Win32::System::Memory::{
        DiscardVirtualMemory, MEM_RESET, PAGE_NOACCESS, VirtualAlloc,
    };
    if pages.is_empty() {
        return;
    }
    let _zone = crate::Profiling::zone!("streamed: loaded textures' pages given up");
    let (mut discarded, mut reset, mut refused) = (0u64, 0u64, 0u64);
    for &(a, b) in pages {
        let len = b - a;
        // SAFETY: committed pages of a chunk the title just placed that

        let done = unsafe { DiscardVirtualMemory(a as *mut _, len) } == 0;
        if done {
            discarded += len as u64;
            continue;
        }
        // SAFETY: as above; the protection is ignored for a reset.
        let done = !unsafe { VirtualAlloc(a as *const _, len, MEM_RESET, PAGE_NOACCESS) }.is_null();
        if done {
            reset += len as u64;
        } else {
            refused += len as u64;
        }
    }
    crate::Graphics::Mips::given_up(discarded, reset, refused);
}

pub fn filled(windows: Windows, memory: usize, len: usize) {
    let _zone = crate::Profiling::zone_fine!("streamed: filled");
    if memory == 0 || len == 0 {
        return;
    }
    note_windows(windows);
    crate::Graphics::Pieces::filled(memory, len);
}

#[derive(Clone, Copy, Debug)]
pub enum Release {
    Chunk,

    InMap,
}

pub fn released(windows: Windows, title: usize, size: usize, how: Release) {
    let _zone = crate::Profiling::zone_fine!("streamed: released");

    crate::Graphics::TextureEvents::released(windows.bound(title), size.max(1));
    note_windows(windows);
    let start = windows.bound(title);
    crate::Graphics::Finals::end(
        start,
        start.saturating_add(size.max(1)),
        match how {
            Release::Chunk => Ended::Released,
            Release::InMap => Ended::ReleasedInMap,
        },
    );
}

