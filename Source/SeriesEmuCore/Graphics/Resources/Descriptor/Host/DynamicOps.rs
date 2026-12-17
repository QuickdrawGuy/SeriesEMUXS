use super::*;

use std::sync::atomic::Ordering::{Acquire, Relaxed, Release};

#[cold]
#[inline(never)]
fn warn_dynamic_exhausted(n: usize) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    if !ONCE.is_completed() {
        ONCE.call_once(|| {
            tracing::warn!(
                n,
                "dynamic descriptor slots: no free run, what asked for it is not made"
            );
        });
    }
}

#[cold]
#[inline(never)]
fn warn_heap_view_slot_mismatch(dynamic_base: u32) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    if !ONCE.is_completed() {
        ONCE.call_once(|| {
            tracing::warn!(
                "heap view: none in a view heap whose first dynamic slot {} is not the slot shaders read it at ({}), \
                 its tables' constants are read through views made at each bind",
                dynamic_base,
                crate::ShaderIr::Emit::heap_view_slot()
            );
        });
    }
}

#[inline(always)]
fn heap_view_offset(address: u64, size: u32, start: u64, end: u64) -> Option<u32> {
    if address >= start && address + u64::from(size) <= end && ((address - start) & 15) == 0 {
        Some(((address - start) >> 4) as u32)
    } else {
        None
    }
}

impl HostHeap {
    #[inline]
    pub(crate) fn dynamic(&self, n: u32) -> Option<u32> {
        let _zone = crate::Profiling::zone_fine!("tables: take dynamic slots");
        if self.sampler || n == 0 || n > self.dynamic {
            return None;
        }
        // Fast lock-free reject when the heap is known to lack a free run of length `n`.
        if self.free.load(Relaxed) < n || n >= self.too_long.load(Relaxed) {
            warn_dynamic_exhausted(n as usize);
            return None;
        }

        let mut guard = self.next.lock().unwrap_or_else(|e| e.into_inner());
        let (next, taken) = &mut *guard;
        let enough = self.free.load(Relaxed) >= n && n < self.too_long.load(Relaxed);
        let n_usize = n as usize;

        let found = enough
            .then(|| taken.find_run(*next as usize, n_usize))
            .flatten();
        let Some(first) = found else {
            if enough {
                self.too_long.fetch_min(n, Relaxed);
            }
            drop(guard);
            warn_dynamic_exhausted(n_usize);
            return None;
        };
        taken.take(first, n_usize);
        self.free.fetch_sub(n, Relaxed);
        let end = first + n_usize;
        let cap = self.dynamic as usize;
        *next = (if end >= cap { end - cap } else { end }) as u32;
        Some(self.dynamic_base + first as u32)
    }

    #[inline]
    pub(crate) fn heap_view(&self, address: u64, size: u32) -> Option<u32> {
        let range = &self.heap_view.0;
        let end = range[1].load(Acquire);
        let start = range[0].load(Acquire);
        if end != 0 {
            return heap_view_offset(address, size, start, end);
        }
        if start == u64::MAX || self.sampler || self.dynamic == 0 {
            return None;
        }
        self.init_heap_view(address, size)
    }

    #[cold]
    #[inline(never)]
    fn init_heap_view(&self, address: u64, size: u32) -> Option<u32> {
        let (range, tried) = &self.heap_view;
        if self.dynamic_base != crate::ShaderIr::Emit::heap_view_slot() {
            warn_heap_view_slot_mismatch(self.dynamic_base);
            return None;
        }
        let mut tried = tried.lock().unwrap_or_else(|e| e.into_inner());
        if *tried {
            let (end, start) = (range[1].load(Acquire), range[0].load(Acquire));
            return if end != 0 {
                heap_view_offset(address, size, start, end)
            } else {
                None
            };
        }

        let Some((buffer, from, len)) = crate::Graphics::HeapFeed::card_buffer() else {
            return None;
        };
        *tried = true;
        let len = len.min(crate::ShaderIr::Emit::CONSTANTS_REACH);
        self.raw_at(self.dynamic_base, &buffer, 0, len);
        tracing::debug!(
            "heap view: a raw view of {from:#x}+{len:#x} of app graphics heap fed in the card's memory at \
             view heap slot {}; tables' constants there are read through it by offset",
            self.dynamic_base
        );
        range[0].store(from, Release);
        range[1].store(from + len, Release);
        heap_view_offset(address, size, from, from + len)
    }

    #[inline(always)]
    pub(crate) fn title_null(&self) -> u32 {
        self.dynamic_base - 1
    }

    #[inline(always)]
    pub(crate) fn count(&self) -> u32 {
        self.count
    }

    #[inline(always)]
    pub(crate) fn strides_gpu(&self) -> Option<u64> {
        self.strides.as_ref().map(|s| s.1)
    }

    #[inline(always)]
    pub(crate) fn shifts_gpu(&self) -> Option<u64> {
        self.shifts.as_ref().map(|s| s.1)
    }

    #[inline(always)]
    pub(crate) fn shifts_buffer(&self) -> Option<&ID3D12Resource> {
        self.shifts.as_ref().map(|s| &s.0)
    }

    #[inline(always)]
    pub(crate) fn set_shift(&self, index: u32, shift: u32) {
        write_shift(self.shifts.as_ref().map(|s| &*s.2), index, shift);
    }

    #[inline(always)]
    pub(crate) fn strides_buffer(&self) -> Option<&ID3D12Resource> {
        self.strides.as_ref().map(|s| &s.0)
    }

    /// Acquires the record-key lock for `index` (per-stripe or whole-table).
    #[inline(always)]
    pub(in crate::Graphics::Resources::Descriptor::Host) fn made_lock(&self, index: u32) -> Made<'_> {
        match &self.striped {
            Some(s) => Made::Striped(s.lock(index)),
            None => Made::Whole(self.made.lock().unwrap_or_else(|e| e.into_inner())),
        }
    }

    /// Returns the last-made record key for `index` under its lock.
    #[allow(dead_code)]
    pub(in crate::Graphics::Resources::Descriptor::Host) fn made_key(&self, index: u32) -> Option<u64> {
        match &self.striped {
            Some(s) => s.key(index),
            None => self
                .made
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(index as usize)
                .copied(),
        }
    }

    pub(crate) fn unmake_shown(&self, index: u32, handle: u64, texture: &ID3D12Resource) -> bool {
        use windows::core::Interface;
        let mut made = self.made_lock(index);
        let raw = texture.as_raw();
        let shows = self.kept.get(index as usize).is_some_and(|k| {
            k.lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
                .is_some_and(|kept| kept.as_raw() == raw)
        });
        if !shows || !crate::Graphics::TextureEvents::linger_over(handle) {
            return false;
        }
        self.unmake(&mut made, index);
        true
    }

    #[inline]
    pub(crate) fn keeps(&self, index: u32) -> bool {
        self.kept
            .get(index as usize)
            .is_some_and(|k| k.lock().unwrap_or_else(|e| e.into_inner()).is_some())
    }

    #[inline]
    pub(crate) fn apart<R>(&self, index: u32, f: impl FnOnce() -> R) -> R {
        if let Some(s) = &self.striped {
            let _stripe = s.lock(index);
            return f();
        }
        let _made = match self.made.try_lock() {
            Ok(made) => made,
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => {
                self.made.lock().unwrap_or_else(|e| e.into_inner())
            }
        };
        f()
    }

    #[inline]
    pub(in crate::Graphics::Resources::Descriptor::Host) fn unmake(
        &self,
        made: &mut Made<'_>,
        index: u32,
    ) {
        let Some(key) = made.take(index as usize) else {
            return;
        };
        if key == 0 {
            return;
        }
        let at = self.cpu(index);
        match view_at(key as u32, (key >> 32) as u32) {
            Some(view) => null_for(&view, at),
            None => null_view(at),
        }
        self.keep(index, None);
    }

    pub(crate) fn buffer_slots_into(&self, out: &mut Vec<u32>) {
        let buffers = self.buffers.lock().unwrap_or_else(|e| e.into_inner());
        out.extend(buffers.iter().copied());
    }

    #[allow(dead_code)]
    pub(crate) fn buffer_slots(&self) -> Vec<u32> {
        let mut out = Vec::new();
        self.buffer_slots_into(&mut out);
        out
    }

    pub(crate) fn buffer_changes_into(&self, out: &mut Vec<u32>) {
        let mut changed = self.changed.lock().unwrap_or_else(|e| e.into_inner());
        if changed.is_empty() {
            return;
        }
        out.extend(changed.drain());
    }

    #[allow(dead_code)]
    pub(crate) fn buffer_changes(&self) -> Vec<u32> {
        let mut out = Vec::new();
        self.buffer_changes_into(&mut out);
        out
    }

    #[inline]
    pub(crate) fn buffer_slot_freed(&self, index: u32) {
        FREED_SLOTS[0].fetch_add(1, Relaxed);
        if let Some(m) = &self.mirror
            && !m.is_buffer(index)
        {
            return;
        }
        if self
            .buffers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(&index)
        {
            FREED_SLOTS[1].fetch_add(1, Relaxed);
            self.changed
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(index);
        }
    }

    pub(in crate::Graphics::Resources::Descriptor::Host) fn note_buffer(
        &self,
        index: u32,
        view: Option<&View>,
    ) {
        if self.sampler {
            return;
        }

        match view {
            Some(View::Placed(false, resource, _)) if resource[0] != 1 => {
                PLACED_TEXTURE_SLOTS.fetch_add(1, Relaxed);
            }
            Some(View::Shader(r, _))
                if crate::Graphics::Resource::buffer_bytes(
                    *r as crate::Graphics::ComObjects::This,
                )
                .is_none() =>
            {
                OBJECT_TEXTURE_SLOTS.fetch_add(1, Relaxed);
            }
            _ => {}
        }

        let stride = view.and_then(view_stride);
        if let Some((_, _, data)) = &self.strides
            && index < crate::ShaderIr::Emit::SLOT_STRIDES_COUNT
        {
            let value = stride.unwrap_or(0);
            if self
                .mirror
                .as_ref()
                .is_none_or(|m| m.stride_changes(index, value))
            {
                // SAFETY: inside mapped stride buffer; single-dword volatile write.
                unsafe { (*data as *mut u32).add(index as usize).write_volatile(value) };
            }
        }

        if stride.is_none()
            && let Some(m) = &self.mirror
            && !m.is_buffer(index)
        {
            return;
        }

        let was = {
            let mut buffers = self.buffers.lock().unwrap_or_else(|e| e.into_inner());
            if stride.is_some() {
                buffers.insert(index);
                if let Some(m) = &self.mirror {
                    m.set_buffer(index, true);
                }
                true
            } else {
                if let Some(m) = &self.mirror {
                    m.set_buffer(index, false);
                }
                buffers.remove(&index)
            }
        };
        if was {
            self.changed
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(index);
        }
    }

    pub(crate) fn release(&self, first: u32, n: u32) {
        let retired = release_dynamic_range(
            &self.next,
            &self.free,
            &self.too_long,
            self.dynamic_base,
            self.dynamic,
            &self.kept,
            first,
            n,
        );
        for old in retired {
            crate::Graphics::Host::retire(old);
        }
    }

    #[allow(dead_code)]
    pub(crate) fn release_batch(&self, ranges: impl IntoIterator<Item = (u32, u32)>) {
        let retired = release_dynamic_batch(
            &self.next,
            &self.free,
            &self.too_long,
            self.dynamic_base,
            self.dynamic,
            &self.kept,
            ranges,
        );
        for old in retired {
            crate::Graphics::Host::retire(old);
        }
    }

    #[inline]
    pub(crate) fn make_null(&self, index: u32) {
        if self.sampler {
            self.null_sampler(index);
        } else {
            null_view(self.cpu(index));
        }
        self.set_shift(index, 0);
        if !self.held_by_lists(index) {
            self.keep(index, None);
        }
    }

    #[inline(always)]
    pub(in crate::Graphics::Resources::Descriptor::Host) fn held_by_lists(
        &self,
        index: u32,
    ) -> bool {
        index >= self.count
    }

    #[inline]
    pub(crate) fn make_held(&self, index: u32, view: &View) -> Option<ID3D12Resource> {
        let at = self.cpu(index);
        let kept = make(view, at);
        if kept.is_none() {
            null_for(view, at);
        }
        let (res, shift) = match kept {
            Some((res, shift)) => (res, shift),
            None => (None, 0),
        };
        self.set_shift(index, shift);
        res
    }

    #[inline]
    pub(crate) fn make_null_for(&self, index: u32, view: &View) {
        null_for(view, self.cpu(index));
        self.set_shift(index, 0);
    }

    #[inline]
    pub(in crate::Graphics::Resources::Descriptor::Host) fn keep(
        &self,
        index: u32,
        resource: Option<ID3D12Resource>,
    ) {
        if let Some(slot) = self.kept.get(index as usize) {
            let old = std::mem::replace(
                &mut *slot.lock().unwrap_or_else(|e| e.into_inner()),
                resource,
            );
            if let Some(old) = old {
                crate::Graphics::Host::retire(old);
            }
        }
    }

    #[inline]
    pub(in crate::Graphics::Resources::Descriptor::Host) fn keep_shown(
        &self,
        index: u32,
        resource: &ID3D12Resource,
    ) {
        use windows::core::Interface;
        if let Some(slot) = self.kept.get(index as usize) {
            let mut kept = slot.lock().unwrap_or_else(|e| e.into_inner());
            if kept
                .as_ref()
                .is_some_and(|k| k.as_raw() == resource.as_raw())
            {
                return;
            }
            let old = kept.replace(resource.clone());
            drop(kept);
            if let Some(old) = old {
                crate::Graphics::Host::retire(old);
            }
        }
    }

    pub(crate) fn raw_at(&self, index: u32, buffer: &ID3D12Resource, offset: u64, len: u64) {
        let Some(host) = host() else { return };
        let first = offset >> 2;
        let elements = (len >> 2).clamp(1, u64::from(u32::MAX)) as u32;
        let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: DXGI_FORMAT_R32_TYPELESS,
            ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Buffer: D3D12_BUFFER_SRV {
                    FirstElement: first,
                    NumElements: elements,
                    StructureByteStride: 0,
                    Flags: D3D12_BUFFER_SRV_FLAG_RAW,
                },
            },
        };
        if srv_exceeds_element_limit(&host.device, first, elements, 4) {
            self.null_raw_at(index);
            return;
        }
        crate::Graphics::ByteViews::srv(&host.device, buffer, &desc, 4, self.cpu(index));
        self.set_shift(index, 0);
        self.keep_shown(index, buffer);
    }

    #[inline]
    pub(crate) fn null_raw_at(&self, index: u32) {
        null_buffer_view(self.cpu(index));
        self.set_shift(index, 0);
        self.keep(index, None);
    }

    pub(crate) fn raw_uav_at(&self, index: u32, buffer: &ID3D12Resource, offset: u64, len: u64) {
        let Some(host) = host() else { return };
        let elements = (len >> 2).clamp(1, u64::from(u32::MAX)) as u32;
        let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
            Format: DXGI_FORMAT_R32_TYPELESS,
            ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
            Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                Buffer: D3D12_BUFFER_UAV {
                    FirstElement: offset >> 2,
                    NumElements: elements,
                    StructureByteStride: 0,
                    CounterOffsetInBytes: 0,
                    Flags: D3D12_BUFFER_UAV_FLAG_RAW,
                },
            },
        };
        let at = self.cpu(index);
        // SAFETY: valid heap slot and live buffer covering the range.
        unsafe {
            host.device
                .CreateUnorderedAccessView(buffer, None::<&ID3D12Resource>, Some(&desc), at);
        }
        crate::Graphics::Shows::wrote(at, Some(buffer), "as a root view's raw buffer view");
        self.set_shift(index, 0);
        self.keep_shown(index, buffer);
    }

    pub(crate) fn null_raw_uav_at(&self, index: u32) {
        self.keep(index, None);
        self.set_shift(index, 0);
        let Some(host) = host() else { return };
        let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
            Format: DXGI_FORMAT_R32_TYPELESS,
            ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
            Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                Buffer: D3D12_BUFFER_UAV {
                    NumElements: 1,
                    Flags: D3D12_BUFFER_UAV_FLAG_RAW,
                    ..Default::default()
                },
            },
        };
        let at = self.cpu(index);
        // SAFETY: valid heap slot; null resource is permitted with an explicit desc.
        unsafe {
            host.device.CreateUnorderedAccessView(
                None::<&ID3D12Resource>,
                None::<&ID3D12Resource>,
                Some(&desc),
                at,
            );
        }
        crate::Graphics::Shows::wrote(at, None, "null");
    }

    pub(crate) fn uav_2d_at(
        &self,
        index: u32,
        texture: &ID3D12Resource,
        format: DXGI_FORMAT,
        mip_slice: u32,
    ) {
        let Some(host) = host() else { return };
        let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
            Format: format,
            ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
            Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_UAV {
                    MipSlice: mip_slice,
                    PlaneSlice: 0,
                },
            },
        };
        let at = self.cpu(index);
        // SAFETY: dynamic heap slot and live texture resource.
        unsafe {
            host.device.CreateUnorderedAccessView(
                texture,
                None::<&ID3D12Resource>,
                Some(&desc),
                at,
            );
        }
        crate::Graphics::Shows::wrote(at, Some(texture), "as a 2D texture UAV");
        self.set_shift(index, 0);
        self.keep_shown(index, texture);
    }

    #[inline(always)]
    pub(crate) fn gpu_handle(&self, index: u32) -> D3D12_GPU_DESCRIPTOR_HANDLE {
        D3D12_GPU_DESCRIPTOR_HANDLE {
            ptr: self.gpu + u64::from(index) * u64::from(self.step),
        }
    }

    #[inline(always)]
    pub(crate) fn cpu(&self, index: u32) -> D3D12_CPU_DESCRIPTOR_HANDLE {
        D3D12_CPU_DESCRIPTOR_HANDLE {
            ptr: self.cpu + index as usize * self.step as usize,
        }
    }

    #[inline]
    pub(crate) fn remake(&self, index: u32, handle: u64, by: By) {
        let _ = self.make_from(index, handle, by, true);
    }

    #[inline]
    pub(crate) fn mirror(&self, index: u32, handle: u64, for_draw: bool) -> Option<View> {
        self.mirror_by(index, handle, if for_draw { By::Draw } else { By::Write })
    }

    #[inline]
    pub(crate) fn mirror_by(&self, index: u32, handle: u64, by: By) -> Option<View> {
        self.make_from(index, handle, by, false)
    }
}
