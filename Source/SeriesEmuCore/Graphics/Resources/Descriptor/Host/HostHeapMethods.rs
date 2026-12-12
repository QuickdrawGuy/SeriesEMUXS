use super::*;

use std::fmt::Write as _;

pub(crate) struct HostHeap {
    pub(crate) heap: ID3D12DescriptorHeap,
    pub(in crate::Graphics::Resources::Descriptor::Host) cpu: usize,
    pub(in crate::Graphics::Resources::Descriptor::Host) gpu: u64,
    pub(in crate::Graphics::Resources::Descriptor::Host) step: u32,
    pub(in crate::Graphics::Resources::Descriptor::Host) count: u32,
    pub(in crate::Graphics::Resources::Descriptor::Host) dynamic: u32,
    pub(in crate::Graphics::Resources::Descriptor::Host) dynamic_base: u32,
    pub(in crate::Graphics::Resources::Descriptor::Host) sampler: bool,
    pub(in crate::Graphics::Resources::Descriptor::Host) heap_view:
        ([std::sync::atomic::AtomicU64; 2], Mutex<bool>),
    pub(in crate::Graphics::Resources::Descriptor::Host) made: Mutex<Vec<u64>>,

    /// Striped per-slot key locks (`made` stays empty and unlocked when enabled).
    pub(in crate::Graphics::Resources::Descriptor::Host) striped: Option<Box<Striped>>,

    /// RAM shadow of title-slot stride words and buffer-membership bitmap.
    pub(in crate::Graphics::Resources::Descriptor::Host) mirror: Option<Box<Mirror>>,

    pub(in crate::Graphics::Resources::Descriptor::Host) kept: Vec<Mutex<Option<ID3D12Resource>>>,
    pub(in crate::Graphics::Resources::Descriptor::Host) next: Mutex<(u32, Slots)>,
    pub(in crate::Graphics::Resources::Descriptor::Host) free: std::sync::atomic::AtomicU32,
    pub(in crate::Graphics::Resources::Descriptor::Host) too_long: std::sync::atomic::AtomicU32,
    pub(in crate::Graphics::Resources::Descriptor::Host) strides:
        Option<(ID3D12Resource, u64, usize)>,
    pub(in crate::Graphics::Resources::Descriptor::Host) shifts:
        Option<(ID3D12Resource, u64, std::sync::Arc<Shifts>)>,
    pub(in crate::Graphics::Resources::Descriptor::Host) buffers:
        Mutex<std::collections::BTreeSet<u32>>,
    pub(in crate::Graphics::Resources::Descriptor::Host) changed:
        Mutex<std::collections::HashSet<u32>>,
}

/// Compact 1-bit-per-slot occupancy bitmap for dynamic view slots.
pub(in crate::Graphics::Resources::Descriptor::Host) struct Slots {
    words: Vec<u64>,
    len: usize,
}

impl Slots {
    pub(in crate::Graphics::Resources::Descriptor::Host) fn new(len: usize, taken: usize) -> Self {
        let mut slots = Self {
            words: vec![0; len.div_ceil(64)],
            len,
        };
        let taken = taken.min(len);
        if taken > 0 {
            slots.take(0, taken);
        }
        slots
    }

    #[inline(always)]
    pub(in crate::Graphics::Resources::Descriptor::Host) fn len(&self) -> usize {
        self.len
    }

    #[inline(always)]
    pub(in crate::Graphics::Resources::Descriptor::Host) fn get(&self, at: usize) -> bool {
        self.words
            .get(at >> 6)
            .is_some_and(|word| ((word >> (at & 63)) & 1) != 0)
    }

    #[inline(always)]
    pub(in crate::Graphics::Resources::Descriptor::Host) fn set(&mut self, at: usize, taken: bool) {
        let Some(word) = self.words.get_mut(at >> 6) else {
            return;
        };
        let bit = 1u64 << (at & 63);
        if taken {
            *word |= bit;
        } else {
            *word &= !bit;
        }
    }

    /// Marks `[first, first + n)` as occupied.
    #[inline]
    pub(in crate::Graphics::Resources::Descriptor::Host) fn take(&mut self, first: usize, n: usize) {
        let end = first.saturating_add(n).min(self.len);
        let mut at = first;
        while at < end {
            let bit = at & 63;
            let room = (end - at).min(64 - bit);
            let mask = word_mask(room) << bit;
            if let Some(word) = self.words.get_mut(at >> 6) {
                *word |= mask;
            }
            at += room;
        }
    }

    /// Clears `[lo, hi)` and returns how many slots were previously occupied.
    #[inline]
    pub(in crate::Graphics::Resources::Descriptor::Host) fn clear(
        &mut self,
        lo: usize,
        hi: usize,
    ) -> u32 {
        let end = hi.min(self.len);
        let mut at = lo;
        let mut was = 0u32;
        while at < end {
            let bit = at & 63;
            let room = (end - at).min(64 - bit);
            let mask = word_mask(room) << bit;
            if let Some(word) = self.words.get_mut(at >> 6) {
                was += (*word & mask).count_ones();
                *word &= !mask;
            }
            at += room;
        }
        was
    }

    /// Finds the first run of `n` free slots in `next..len`, wrapping to `0..next`.
    #[inline]
    pub(in crate::Graphics::Resources::Descriptor::Host) fn find_run(
        &self,
        next: usize,
        n: usize,
    ) -> Option<usize> {
        if n == 0 || n > self.len || next >= self.len {
            return self.find_in(0, self.len, n);
        }
        self.find_in(next, self.len, n)
            .or_else(|| self.find_in(0, next, n))
    }

    fn find_in(&self, lo: usize, hi: usize, n: usize) -> Option<usize> {
        let mut at = lo;
        if n == 1 {
            while at < hi {
                let bit = at & 63;
                let room = (hi - at).min(64 - bit);
                let word = self.words.get(at >> 6).copied().unwrap_or(u64::MAX);
                let free = !(word >> bit) & word_mask(room);
                if free != 0 {
                    return Some(at + free.trailing_zeros() as usize);
                }
                at += room;
            }
            return None;
        }

        let mut run = 0usize;
        while at < hi {
            let bit = at & 63;
            let room = (hi - at).min(64 - bit);
            let word = self.words.get(at >> 6).copied().unwrap_or(u64::MAX);
            let mask = word_mask(room);
            let free = !(word >> bit) & mask;
            if free == mask {
                if run + room >= n {
                    return Some(at - run);
                }
                run += room;
            } else if free == 0 {
                run = 0;
            } else {
                for k in 0..room {
                    if ((free >> k) & 1) != 0 {
                        run += 1;
                        if run >= n {
                            return Some(at + k + 1 - n);
                        }
                    } else {
                        run = 0;
                    }
                }
            }
            at += room;
        }
        None
    }
}

#[inline(always)]
fn word_mask(bits: usize) -> u64 {
    if bits >= 64 {
        u64::MAX
    } else {
        (1u64 << bits) - 1
    }
}

pub(in crate::Graphics::Resources::Descriptor::Host) const REMADE_AWAY: u64 = u32::MAX as u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum By {
    Write,
    Draw,
    Drain,
}

#[inline]
pub(crate) fn is_texture_view(view: &View) -> bool {
    match view {
        View::Placed(false, resource, _) => resource[0] != 1,
        View::Shader(r, _) => {
            crate::Graphics::Resource::buffer_bytes(*r as crate::Graphics::ComObjects::This)
                .is_none()
        }
        _ => false,
    }
}

pub(crate) static REFUSED_VIEWS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

#[inline]
pub(crate) fn device_removed() -> Option<String> {
    let host = host()?;
    // SAFETY: plain device status query.
    let reason = unsafe { host.device.GetDeviceRemovedReason() };
    reason.err().map(|e| e.to_string())
}

pub(crate) static PLACED_TEXTURE_SLOTS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

pub(crate) static OBJECT_TEXTURE_SLOTS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

pub(crate) static FREED_SLOTS: [std::sync::atomic::AtomicU64; 2] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 2];

#[inline]
pub(in crate::Graphics::Resources::Descriptor::Host) fn view_stride(view: &View) -> Option<u32> {
    const BUFFER: u32 = 1;
    let (words, unordered): (&[u32; 10], bool) = match view {
        View::Shader(_, Some(d)) if d[1] == BUFFER => (d, false),
        View::Unordered(_, _, Some(d)) if d[1] == BUFFER => (d, true),
        View::Placed(unordered, resource, d) if resource[0] == BUFFER => {
            (d[..10].try_into().ok()?, *unordered)
        }
        _ => return None,
    };
    // SAFETY: buffer view union members are valid when `ViewDimension == BUFFER`.
    let (stride, raw, format) = unsafe {
        if unordered {
            let d = uav_desc(words);
            let b = d.Anonymous.Buffer;
            (
                b.StructureByteStride,
                (b.Flags.0 & D3D12_BUFFER_UAV_FLAG_RAW.0) != 0,
                d.Format,
            )
        } else {
            let d = srv_desc(words);
            let b = d.Anonymous.Buffer;
            (
                b.StructureByteStride,
                (b.Flags.0 & D3D12_BUFFER_SRV_FLAG_RAW.0) != 0,
                d.Format,
            )
        }
    };
    Some(if stride > 0 {
        stride
    } else if raw {
        1
    } else {
        crate::Graphics::Resource::element(format.0 as u32).map_or(0, |(bytes, _)| bytes as u32)
    })
}

pub(in crate::Graphics::Resources::Descriptor::Host) static GPU_RANGES: Mutex<
    Vec<(u64, u64, u64, bool)>,
> = Mutex::new(Vec::new());

pub(crate) fn near_heaps(va: u64) -> String {
    let ranges = GPU_RANGES.lock().unwrap_or_else(|e| e.into_inner());
    let mut text = String::with_capacity(ranges.len() * 64);
    for &(start, bytes, step, sampler) in ranges.iter() {
        let kind = if sampler { "sampler" } else { "view" };
        if va < start {
            let _ = write!(
                text,
                "; {kind} heap {start:#x}+{bytes:#x}: {:#x} below",
                start - va
            );
        } else if va < start + bytes {
            let _ = write!(
                text,
                "; {kind} heap {start:#x}+{bytes:#x}: inside, slot {}",
                (va - start) / step
            );
        } else {
            let _ = write!(
                text,
                "; {kind} heap {start:#x}+{bytes:#x}: {:#x} past its end (slot {})",
                va - start - bytes,
                (va - start) / step
            );
        }
    }
    text
}

pub(in crate::Graphics::Resources::Descriptor::Host) const PORTABLE_VIEWS: u32 = 1_000_000;

pub(in crate::Graphics::Resources::Descriptor::Host) const UNCAPPED_VIEWS: u32 = 1 << 21;

pub(in crate::Graphics::Resources::Descriptor::Host) fn active_shader_replace_dir()
-> Option<std::path::PathBuf> {
    use std::path::Path;
    let exe = std::env::current_exe().ok()?;
    let at = exe.parent().unwrap_or(Path::new("."));
    [Some(at), at.parent(), at.parent().and_then(Path::parent)]
        .into_iter()
        .flatten()
        .map(|d| d.join("shader-replace"))
        .find(|d| d.is_dir())
}

pub(in crate::Graphics::Resources::Descriptor::Host) fn missing_wide_variants_in(
    dir: &std::path::Path,
) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let wide_dir = dir.join("heap-2097152");
    let mut missing = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() || !path.extension().is_some_and(|e| e == "dxil") {
            continue;
        }
        let Some(name) = path.file_name() else {
            continue;
        };
        if !wide_dir.join(name).is_file() {
            missing += 1;
        }
    }
    missing
}

pub(in crate::Graphics::Resources::Descriptor::Host) fn missing_wide_replacement_variants() -> usize {
    active_shader_replace_dir().map_or(0, |dir| missing_wide_variants_in(&dir))
}

pub(crate) fn probe_view_limit() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let Some(host) = host() else { return };
        let fits = |count: u32| {
            // SAFETY: probe descriptor heap creation; immediately dropped.
            let made: windows::core::Result<ID3D12DescriptorHeap> = unsafe {
                host.device
                    .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                        Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                        NumDescriptors: count,
                        Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                        NodeMask: 0,
                    })
            };
            made.is_ok()
        };
        let missing_wide_variants = missing_wide_replacement_variants();
        let amd_capped = !crate::Graphics::Host::on_wine() && host.is_amd();
        let views = if !amd_capped && missing_wide_variants == 0 && fits(UNCAPPED_VIEWS) {
            UNCAPPED_VIEWS
        } else {
            PORTABLE_VIEWS
        };
        tracing::info!(
            views,
            missing_wide_variants,
            amd_capped,
            "host view heaps: hold {views} views, view indices are clamped to the null slot at the end from the first \
             shader on"
        );
        crate::ShaderIr::Emit::set_view_heap_limit(views - 1);
        let end = title_end(views);
        tracing::debug!(
            title_slots = end,
            "descriptor tables as lists of view slots: app slots end at {end}, a null slot; {SINGLES} single \
             slots and {STAGED} staged views follow"
        );
        crate::ShaderIr::Emit::set_view_title_limit(end);
    });
}

pub(in crate::Graphics::Resources::Descriptor::Host) const SINGLES: u32 = 1 << 17;

pub(in crate::Graphics::Resources::Descriptor::Host) const STAGED: u32 = 1 << 18;

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor) const fn title_end(size: u32) -> u32 {
    size.saturating_sub(2 + SINGLES + STAGED)
}

pub(in crate::Graphics::Resources::Descriptor::Host) const SAMPLERS: u32 = 2048;

impl HostHeap {
    pub(crate) fn new(sampler: bool, count: u32) -> Option<Self> {
        let host = host()?;
        let kind = if sampler {
            D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER
        } else {
            D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV
        };
        let make = |count: u32| -> windows::core::Result<ID3D12DescriptorHeap> {
            if !sampler {
                host.log_video_memory(&format!("right before a view heap of {count} is made"));
            }
            // SAFETY: plain heap creation on live device.
            let heap = unsafe {
                host.device
                    .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                        Type: kind,
                        NumDescriptors: count,
                        Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                        NodeMask: 0,
                    })
            };
            if !sampler {
                host.log_video_memory("right after that view heap is made");
            }
            heap
        };

        let extra = if sampler { 0 } else { 1 + SINGLES + STAGED };

        if !sampler {
            probe_view_limit();
            prewarm_neutral_stand_ins(&host.device);
        }
        let null = if sampler {
            0
        } else {
            crate::ShaderIr::Emit::view_heap_limit()
        };
        let (heap, count, size) = if sampler {
            let size = count.max(SAMPLERS);
            match make(size) {
                Ok(heap) => {
                    // SAFETY: live heap; initializing trailing sampler slots.
                    unsafe {
                        let start = heap.GetCPUDescriptorHandleForHeapStart().ptr;
                        let step = host.device.GetDescriptorHandleIncrementSize(kind) as usize;
                        let plain = D3D12_SAMPLER_DESC {
                            Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
                            AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
                            AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
                            AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
                            MaxLOD: f32::MAX,
                            MaxAnisotropy: 1,
                            ..Default::default()
                        };
                        for i in count..size {
                            host.device.CreateSampler(
                                &plain,
                                D3D12_CPU_DESCRIPTOR_HANDLE {
                                    ptr: start + i as usize * step,
                                },
                            );
                        }
                    }
                    (heap, count, size)
                }
                Err(e) => {
                    tracing::warn!(error = %e, count, sampler, "host descriptor heap: not made");
                    return None;
                }
            }
        } else if null == 0 {
            match make(count + extra) {
                Ok(heap) => (heap, count, count + extra),
                Err(e) => {
                    tracing::warn!(error = %e, count, sampler, "host descriptor heap: not made");
                    return None;
                }
            }
        } else {
            let size = null + 1;
            let end = title_end(size);
            if count > end {
                tracing::warn!(
                    count,
                    end,
                    "host view heap: title slots past {end} read a null slot"
                );
            }
            let fitted = count.min(end);
            match make(size) {
                Ok(heap) => (heap, fitted, size),
                Err(e) => {
                    tracing::warn!(error = %e, count, size, "host view heap: not made");
                    return None;
                }
            }
        };
        // SAFETY: live descriptor heap.
        let (cpu, step) = unsafe {
            (
                heap.GetCPUDescriptorHandleForHeapStart().ptr,
                host.device.GetDescriptorHandleIncrementSize(kind),
            )
        };
        tracing::debug!(count, sampler, "host descriptor heap: made");
        // SAFETY: live shader-visible descriptor heap.
        let gpu = unsafe { heap.GetGPUDescriptorHandleForHeapStart().ptr };
        GPU_RANGES.lock().unwrap_or_else(|e| e.into_inner()).push((
            gpu,
            u64::from(size) * u64::from(step),
            u64::from(step),
            sampler,
        ));
        let table = |what: &'static str| {
            (!sampler)
                .then(|| {
                    let bytes = u64::from(crate::ShaderIr::Emit::SLOT_STRIDES_COUNT) * 4;
                    let made =
                        host.card_mapped_buffer(crate::Graphics::HostMemory::Pool::Bind, bytes);
                    let (buffer, data) = match made {
                        Some(made) => made,
                        None => host.upload_buffer(crate::Graphics::HostMemory::Pool::Bind, bytes)?,
                    };
                    // SAFETY: zeroing the full mapped buffer and querying its GPU VA.
                    let gpu = unsafe {
                        std::ptr::write_bytes(data, 0, bytes as usize);
                        buffer.GetGPUVirtualAddress()
                    };
                    crate::Graphics::Host::name(&buffer, || what.to_owned());
                    Some((buffer, gpu, data as usize))
                })
                .flatten()
        };
        let strides = table("element strides by view heap slot");
        let shifts = table("raw view shifts by view heap slot").map(|(buffer, gpu, data)| {
            (
                buffer,
                gpu,
                std::sync::Arc::new(Shifts::new(data as *mut u32)),
            )
        });

        let (dynamic, dynamic_base) = if sampler {
            (0, count)
        } else {
            let end = if null == 0 { count } else { title_end(size) };
            (SINGLES, end + 1)
        };
        let slots_end = if sampler {
            count
        } else {
            dynamic_base + SINGLES + STAGED
        };

        const FIXED: u32 = 1;
        let use_stripes = view_stripes();
        let h = HostHeap {
            heap,
            cpu,
            gpu,
            step,
            count,
            dynamic,
            dynamic_base,
            sampler,
            heap_view: Default::default(),
            made: Mutex::new(if use_stripes {
                Vec::new()
            } else {
                vec![0; count as usize]
            }),
            striped: use_stripes.then(|| Striped::new(count as usize)),
            mirror: (view_mirror() && !sampler && strides.is_some())
                .then(|| Mirror::new(count as usize)),
            kept: (0..slots_end).map(|_| Mutex::new(None)).collect(),
            next: Mutex::new((0, Slots::new(dynamic as usize, FIXED as usize))),
            free: std::sync::atomic::AtomicU32::new(dynamic.saturating_sub(FIXED)),
            too_long: std::sync::atomic::AtomicU32::new(u32::MAX),
            strides,
            shifts,
            buffers: Mutex::default(),
            changed: Mutex::default(),
        };

        let started = std::time::Instant::now();
        if let Err(e) = h.fill_null(kind, size) {
            tracing::warn!(error = %e, "host descriptor heap: its slots not made null");
        }
        tracing::debug!(
            ms = started.elapsed().as_millis(),
            "host descriptor heap: its slots made null"
        );
        if !sampler {
            let shifts = h.shifts.as_ref().map(|s| s.2.clone());
            super::super::Stage::use_region(
                &h.heap,
                h.cpu,
                h.step,
                dynamic_base + SINGLES,
                STAGED,
                shifts,
            );
        }
        Some(h)
    }

    pub(in crate::Graphics::Resources::Descriptor::Host) fn fill_null(
        &self,
        kind: D3D12_DESCRIPTOR_HEAP_TYPE,
        total: u32,
    ) -> windows::core::Result<()> {
        const BLOCK: u32 = 1 << 16;
        let Some(host) = host() else { return Ok(()) };
        // SAFETY: staging CPU-only heap creation and descriptor copies into live heap.
        unsafe {
            let block: ID3D12DescriptorHeap =
                host.device
                    .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                        Type: kind,
                        NumDescriptors: BLOCK,
                        ..Default::default()
                    })?;
            let start = block.GetCPUDescriptorHandleForHeapStart();
            let at = |i: u32| D3D12_CPU_DESCRIPTOR_HANDLE {
                ptr: start.ptr + (i * self.step) as usize,
            };
            if self.sampler {
                null_sampler(start);
            } else {
                null_view(start);
            }
            let mut filled = 1;
            while filled < BLOCK {
                let n = filled.min(BLOCK - filled);
                host.device
                    .CopyDescriptorsSimple(n, at(filled), start, kind);
                filled += n;
            }
            let mut done = 0;
            while done < total {
                let n = BLOCK.min(total - done);
                host.device
                    .CopyDescriptorsSimple(n, self.cpu(done), start, kind);
                done += n;
            }
        }
        Ok(())
    }

    #[inline]
    pub(in crate::Graphics::Resources::Descriptor::Host) fn null_sampler(&self, index: u32) {
        null_sampler(self.cpu(index));
    }
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor::Host) fn null_sampler(
    at: D3D12_CPU_DESCRIPTOR_HANDLE,
) {
    let Some(host) = host() else { return };
    let desc = D3D12_SAMPLER_DESC {
        Filter: D3D12_FILTER_MIN_MAG_MIP_POINT,
        AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        MaxAnisotropy: 1,
        ComparisonFunc: D3D12_COMPARISON_FUNC_NEVER,
        ..Default::default()
    };
    // SAFETY: valid sampler slot in host sampler heap.
    unsafe { host.device.CreateSampler(&desc, at) };
}
