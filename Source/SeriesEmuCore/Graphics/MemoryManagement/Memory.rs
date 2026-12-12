use std::collections::hash_map::Entry as HashEntry;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Once};

use crate::ShaderIr::Emit::{MEMORY_FAULTS, MEMORY_PAGES};
use windows::Win32::Graphics::Direct3D12::*;

use crate::Graphics::AskWhy::{Ask, Who};
use crate::Graphics::Descriptor::Host::HostHeap;
use crate::Graphics::Host::{HostList, host};
use crate::Graphics::Shadow::Shadow;

const COPIES: u32 = 1023;
const CELL: u64 = 4 << 20;
const PAGE: u64 = 1 << 16;
const PAGE_SHIFT: u32 = 16;
const SECTION: u64 = crate::Graphics::Pieces::LARGE;

struct Memory {
    directory: (ID3D12Resource, *mut u32, u64),
    entries: Vec<u32>,
    faults: (ID3D12Resource, *mut u32, u64),
    copies: Vec<Option<Numbered>>,
    by_shadow: HashMap<(usize, u64), u32>,
    free: Vec<u32>,
    handed: u64,
    heaps: HashMap<usize, HeapRun>,
    frame: u64,
    now: u64,
    refused: HashSet<u64>,
}

struct Numbered {
    shadow: Arc<Shadow>,
    id: u64,
    used: std::cell::Cell<u64>,
    pages: Vec<u32>,
    section: Option<(u64, u64)>,
}

impl Numbered {
    #[inline(always)]
    fn span(&self) -> (u64, u64) {
        let (start, len) = self.shadow.span();
        self.section.map_or((start, len), |(at, n)| (start + at, n))
    }

    #[inline(always)]
    fn key(&self) -> (usize, u64) {
        (
            Arc::as_ptr(&self.shadow) as usize,
            self.section.map_or(u64::MAX, |s| s.0),
        )
    }
}

struct HeapRun {
    base: u32,
    shown: Vec<u64>,
    handed: u64,
}

const IDLE_FRAMES: u64 = 8;

static GIVEN_BACK: AtomicU64 = AtomicU64::new(0);
static NO_NUMBER: AtomicU64 = AtomicU64::new(0);

static WHOLE: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
const W_LISTS: usize = 0;
const W_REFRESHED: usize = 1;
const W_IDLE: usize = 3;

// SAFETY: mappings belong to owned D3D12 buffers and are accessed exclusively under `MEMORY`.
unsafe impl Send for Memory {}

static MEMORY: Mutex<Option<Memory>> = Mutex::new(None);

pub(crate) struct Ready {
    pub(crate) directory: u64,
    pub(crate) faults: u64,
    pub(crate) base: u32,
}

#[cold]
#[inline(never)]
fn warn_no_number() {
    static ONCE: Once = Once::new();
    if !ONCE.is_completed() {
        ONCE.call_once(|| {
            tracing::warn!(
                COPIES,
                "title memory by address: no number left for another copy (none given back: every \
                 numbered copy was named in the last frames); its pages read zeros"
            );
        });
    }
}

#[cold]
#[inline(never)]
fn warn_fault_pages(count: usize, first_page: u32) {
    static SAID: AtomicU32 = AtomicU32::new(0);
    if SAID.load(Ordering::Relaxed) < 50 && SAID.fetch_add(1, Ordering::Relaxed) < 50 {
        tracing::warn!(
            pages = count,
            first = format_args!("{:#x}", u64::from(first_page) << PAGE_SHIFT),
            "title memory by address: shaders touched pages that had no copy (those accesses read 0 or were dropped); the copies are made now"
        );
    }
}

impl Memory {
    fn new() -> Option<Memory> {
        let host = host()?;
        let make = |dwords: u64, what: &str| {
            let bytes = dwords << 2;
            let (buffer, data) =
                host.shared_buffer(crate::Graphics::HostMemory::Pool::Bind, bytes)?;
            crate::Graphics::Host::name(&buffer, || format!("title memory by address: {what}"));
            // SAFETY: fresh mapping of at least `bytes`.
            unsafe { std::ptr::write_bytes(data, 0, bytes as usize) };
            // SAFETY: live D3D12 buffer.
            let gpu = unsafe { buffer.GetGPUVirtualAddress() };
            Some((buffer, data.cast::<u32>(), gpu))
        };
        tracing::debug!("title memory by address: a shader reads or writes through raw addresses");
        let dwords = u64::from(MEMORY_PAGES) * 2;
        let dir_bytes = dwords << 2;

        let directory =
            match host.card_mapped_buffer(crate::Graphics::HostMemory::Pool::Bind, dir_bytes) {
                Some((buffer, data)) => {
                    crate::Graphics::Host::name(&buffer, || {
                        "title memory by address: directory, in the card's memory".into()
                    });
                    // SAFETY: fresh mapping of `dir_bytes`.
                    unsafe { std::ptr::write_bytes(data, 0, dir_bytes as usize) };
                    // SAFETY: live D3D12 buffer.
                    let gpu = unsafe { buffer.GetGPUVirtualAddress() };
                    tracing::debug!(
                        "title memory by address: the directory is in the card's memory"
                    );
                    (buffer, data.cast::<u32>(), gpu)
                }
                None => {
                    tracing::debug!(
                        "title memory by address: the host maps no buffer in the card's memory; the directory is in the PC's"
                    );
                    make(dwords, "directory")?
                }
            };

        let fault_dwords = u64::from(MEMORY_FAULTS);
        let faults = make(fault_dwords, "faults")?;
        Some(Memory {
            directory,
            entries: vec![0; dwords as usize],
            faults,
            copies: Vec::new(),
            by_shadow: HashMap::new(),
            free: Vec::new(),
            handed: 0,
            heaps: HashMap::new(),
            frame: u64::MAX,
            now: crate::Graphics::Frame::current(),
            refused: HashSet::new(),
        })
    }

    fn map(&mut self, address: u64) -> Result<(), &'static str> {
        let page = address >> PAGE_SHIFT;
        let max_page = u64::from(MEMORY_PAGES) - 1;
        if page >= max_page {
            return Err("past the directory");
        }
        let n = self.entry(page).0;
        if n != 0 {
            if let Some(Some(c)) = self.copies.get(n as usize - 1) {
                c_used(c, self.now);
            }
            return Ok(());
        }
        let start = page << PAGE_SHIFT;

        if self.refused.contains(&page) {
            return Err("not app memory");
        }

        if !crate::Graphics::Pieces::holds(start, PAGE)
            && !crate::Graphics::Texture::committed(start as *const u8, PAGE as usize)
        {
            self.refused.insert(page);
            return Err("not app memory");
        }

        let whole = |s: &Arc<Shadow>| s.offset_in(start).is_some_and(|_| s.left(start) >= PAGE);
        let Some(shadow) = crate::Graphics::Shadow::find(start, 1)
            .filter(whole)
            .or_else(|| crate::Graphics::Shadow::find(start, PAGE).filter(whole))
        else {
            return Err("no copy holds the page");
        };
        // SAFETY: live D3D12 buffer.
        let flags = unsafe { shadow.buffer.GetDesc() }.Flags;
        if (flags.0 & D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS.0) == 0 {
            return Err("its copy cannot be written by shaders");
        }

        let section = shadow.pieces_buffer().then(|| {
            let (first, len) = shadow.span();
            let at = ((start - first) / SECTION) * SECTION;
            (at, SECTION.min(len - at))
        });
        let key = (
            Arc::as_ptr(&shadow) as usize,
            section.map_or(u64::MAX, |s| s.0),
        );
        let n = match self.by_shadow.get(&key) {
            Some(&n) => n as usize,
            None => {
                let Some(n) = self.number() else {
                    NO_NUMBER.fetch_add(1, Ordering::Relaxed);
                    warn_no_number();
                    return Err("no number left for another copy");
                };
                self.handed += 1;
                self.by_shadow.insert(key, n as u32);

                let (first, len) = {
                    let (first, len) = shadow.span();
                    section.map_or((first, len), |(at, n)| (first + at, n))
                };
                let end = first + len;
                let mut at = first.next_multiple_of(PAGE);
                let max_pages = (end.saturating_sub(at) >> PAGE_SHIFT) as usize;
                let mut pages = Vec::with_capacity(max_pages.min(1024));
                while at + PAGE <= end {
                    let p = at >> PAGE_SHIFT;
                    if p >= max_page {
                        break;
                    }
                    if self.entry(p).0 == 0 {
                        self.fill(p, n as u32 + 1, (at - first) as u32);
                        pages.push(p as u32);
                    }
                    at += PAGE;
                }
                self.copies[n] = Some(Numbered {
                    shadow: Arc::clone(&shadow),
                    id: self.handed,
                    used: std::cell::Cell::new(self.now),
                    pages,
                    section,
                });
                n
            }
        };
        let offset = shadow.offset_in(start).unwrap_or(0) - section.map_or(0, |s| s.0);
        if self.entry(page).0 == 0 {
            self.fill(page, n as u32 + 1, offset as u32);
            if let Some(Some(c)) = self.copies.get_mut(n) {
                c.pages.push(page as u32);
            }
        }
        if let Some(Some(c)) = self.copies.get(n) {
            c_used(c, self.now);
        }
        Ok(())
    }

    #[inline(always)]
    fn entry(&self, page: u64) -> (u32, u32) {
        let at = (page as usize) << 1;
        (self.entries[at], self.entries[at + 1])
    }

    #[inline]
    fn fill(&mut self, page: u64, n: u32, offset: u32) {
        let at = (page as usize) << 1;
        self.entries[at + 1] = offset;
        self.entries[at] = n;
        // SAFETY: within the directory buffer mapping.
        unsafe {
            let entry = self.directory.1.add(at);
            entry.add(1).write_volatile(offset);
            std::sync::atomic::fence(Ordering::SeqCst);
            entry.write_volatile(n);
        }
    }

    #[inline]
    fn empty(&mut self, page: u64) {
        let at = (page as usize) << 1;
        self.entries[at] = 0;
        self.entries[at + 1] = 0;
        // SAFETY: within the directory buffer mapping.
        unsafe {
            let entry = self.directory.1.add(at);
            entry.write_volatile(0);
            std::sync::atomic::fence(Ordering::SeqCst);
            entry.add(1).write_volatile(0);
        }
    }

    fn number(&mut self) -> Option<usize> {
        if let Some(n) = self.free.pop() {
            return Some(n as usize);
        }
        if self.copies.len() < COPIES as usize {
            self.copies.push(None);
            return Some(self.copies.len() - 1);
        }
        let n = self
            .copies
            .iter()
            .enumerate()
            .filter_map(|(n, c)| c.as_ref().map(|c| (n, c)))
            .filter(|(_, c)| c.used.get() + IDLE_FRAMES <= self.now)
            .min_by_key(|(_, c)| c.used.get())
            .map(|(n, _)| n)?;
        self.give_back(n);
        self.free.pop().map(|n| n as usize)
    }

    fn give_back(&mut self, n: usize) {
        let Some(c) = self.copies.get_mut(n).and_then(Option::take) else {
            return;
        };
        let target = n as u32 + 1;
        for &page in &c.pages {
            let p = u64::from(page);
            if self.entry(p).0 == target {
                self.empty(p);
            }
        }
        self.by_shadow.remove(&c.key());
        self.free.push(n as u32);
        GIVEN_BACK.fetch_add(1, Ordering::Relaxed);
    }

    fn take_faults(&mut self) {
        const INLINE_FAULTS: usize = 64;
        let mut stack = [0u32; INLINE_FAULTS];
        let mut stack_len = 0usize;
        let mut heap: Vec<u32> = Vec::new();

        for i in 1..MEMORY_FAULTS as usize {
            // SAFETY: within the faults mapping; GPU may write concurrently.
            let at = unsafe { self.faults.1.add(i) };
            // SAFETY: volatile read/clear of fault slot.
            let page = unsafe { at.read_volatile() };
            if page != 0 {
                // SAFETY: volatile clear of fault slot.
                unsafe { at.write_volatile(0) };
                if heap.is_empty() && stack_len < INLINE_FAULTS {
                    stack[stack_len] = page;
                    stack_len += 1;
                } else {
                    if heap.is_empty() {
                        heap.reserve(INLINE_FAULTS * 2);
                        heap.extend_from_slice(&stack[..stack_len]);
                    }
                    heap.push(page);
                }
            }
        }

        let pages: &[u32] = if heap.is_empty() {
            &stack[..stack_len]
        } else {
            &heap
        };
        if !pages.is_empty() {
            warn_fault_pages(pages.len(), pages[0]);
            for &page in pages {
                let _ = self.map(u64::from(page) << PAGE_SHIFT);
            }
        }
    }

    #[inline]
    fn name(&mut self, address: u64) {
        let _ = self.map(address);
        let _ = self.map((address & !(CELL - 1)) + CELL);
    }
}

#[inline(always)]
fn c_used(c: &Numbered, now: u64) {
    let prev = c.used.get();
    if now > prev {
        c.used.set(now);
    }
}

#[inline(always)]
fn memory() -> MutexGuard<'static, Option<Memory>> {
    MEMORY.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn forget_heap(host: &HostHeap) {
    let gone = {
        let mut guard = memory();
        guard
            .as_mut()
            .and_then(|m| m.heaps.remove(&(std::ptr::from_ref(host) as usize)))
    };
    drop(gone);
}

pub(crate) fn ready(
    list: &HostList,
    heap: &HostHeap,
    addresses: &[u64],
    constants: &[u32],
    writes: bool,
) -> Option<Ready> {
    let mut guard = memory();
    if guard.is_none() {
        *guard = Memory::new();
    }
    let m = guard.as_mut()?;
    let frame = crate::Graphics::Frame::current();
    m.now = frame;
    if m.frame != frame {
        m.frame = frame;
        m.refused.clear();
        if m.refused.capacity() > 1024 {
            m.refused.shrink_to(256);
        }
        m.take_faults();
    }
    for &address in addresses {
        m.name(address);
    }

    for i in 0..constants.len() {
        let c = constants[i];
        if i + 1 < constants.len() {
            let high = constants[i + 1];
            if (1..=0xFF).contains(&high) && c >= 0x1_0000 {
                m.name(u64::from(c) | (u64::from(high) << 32));
            }
        }
        if c >= 0x0100_0000 {
            m.name(u64::from(c) << 8);
        }
    }

    let heap_key = std::ptr::from_ref(heap) as usize;
    let run = match m.heaps.entry(heap_key) {
        HashEntry::Occupied(occ) => occ.into_mut(),
        HashEntry::Vacant(vac) => {
            let base = heap.dynamic(COPIES + 1)?;
            heap.null_raw_uav_at(base);
            vac.insert(HeapRun {
                base,
                shown: Vec::new(),
                handed: 0,
            })
        }
    };

    let handed = m.handed;
    if run.handed != handed {
        let copies = &m.copies;
        run.shown.resize(copies.len(), 0);
        for (n, c) in copies.iter().enumerate() {
            let id = c.as_ref().map_or(0, |c| c.id);
            if run.shown[n] == id {
                continue;
            }
            match c {
                Some(c) => {
                    let (_, len) = c.span();
                    let at = c.section.map_or(0, |s| s.0);
                    heap.raw_uav_at(run.base + 1 + n as u32, &c.shadow.buffer, at, len);
                }
                None => heap.null_raw_uav_at(run.base + 1 + n as u32),
            }
            run.shown[n] = id;
        }
        run.handed = handed;
    }
    let base = run.base;

    const READ: usize = usize::MAX - 0x6d;
    let first_read = list.first_use(READ);

    #[inline(always)]
    fn list_key(kind: usize, value: u64) -> usize {
        (3 << 62) | (kind << 59) | (value as usize & ((1 << 59) - 1))
    }

    let looks = [(0, 2, true), (1, 3, writes)];
    let now = m.now;
    for (epoch, each, wanted) in looks {
        if !wanted || !list.first_use(list_key(epoch, handed)) {
            continue;
        }
        if each == 2 {
            WHOLE[W_LISTS].fetch_add(1, Ordering::Relaxed);
        }
        let mut refreshed_count = 0u64;
        let mut refreshed_bytes = 0u64;
        let mut idle_count = 0u64;
        let mut idle_bytes = 0u64;

        for c in m.copies.iter().flatten() {
            if !list.first_use(list_key(each, c.id)) {
                continue;
            }
            let (start, len) = c.span();
            if c.used.get() + IDLE_FRAMES <= now {
                if each == 2 {
                    idle_count += 1;
                    idle_bytes += len;
                }
                continue;
            }
            if each == 2 {
                refreshed_count += 1;
                refreshed_bytes += len;
                c.shadow
                    .refresh(list, start, len, Ask::sizeless(Who::RtWhole));
            } else if c.shadow.uploaded() {
                crate::Graphics::BufferObjects::directory_declared();
            } else {
                c.shadow.gpu_writes(list, start, len);
            }
        }

        if refreshed_count != 0 {
            WHOLE[W_REFRESHED].fetch_add(refreshed_count, Ordering::Relaxed);
            WHOLE[W_REFRESHED + 1].fetch_add(refreshed_bytes, Ordering::Relaxed);
        }
        if idle_count != 0 {
            WHOLE[W_IDLE].fetch_add(idle_count, Ordering::Relaxed);
            WHOLE[W_IDLE + 1].fetch_add(idle_bytes, Ordering::Relaxed);
        }
    }
    if first_read {
        list.keep(&m.directory.0);
        list.keep(&m.faults.0);
    }
    Some(Ready {
        directory: m.directory.2,
        faults: m.faults.2,
        base,
    })
}
