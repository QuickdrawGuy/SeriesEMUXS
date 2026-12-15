use super::*;

impl Picks {
    pub(in crate::Graphics::Commands::Draw) fn take(&mut self, slot: u32) -> Option<Picked> {
        let was = self.slots.remove(&slot)?;
        if let Some(entry) = was.entry {
            self.by_entry.remove(&(entry, slot));
        }
        if let Some((shadow, from, to)) = &was.copy {
            let key = std::sync::Arc::as_ptr(shadow) as usize;
            if let Some(span) = self.spans.get_mut(&key) {
                for (ends, at) in [(&mut span.from, from), (&mut span.to, to)] {
                    if let Some(n) = ends.get_mut(at) {
                        *n -= 1;
                        if *n == 0 {
                            ends.remove(at);
                        }
                    }
                }
                if span.from.is_empty() {
                    self.spans.remove(&key);
                }
                self.views -= 1;
            }
        }
        if let Some(at) = self.by_watch.get_mut(&was.watch) {
            at.remove(&slot);
            if at.is_empty() {
                self.by_watch.remove(&was.watch);
            }
        }
        Some(was)
    }

    pub(in crate::Graphics::Commands::Draw) fn put(&mut self, slot: u32, picked: Picked) {
        if let Some(entry) = picked.entry {
            self.by_entry.insert((entry, slot));
        }
        if let Some((shadow, from, to)) = &picked.copy {
            let span = self
                .spans
                .entry(std::sync::Arc::as_ptr(shadow) as usize)
                .or_insert_with(|| Span {
                    shadow: shadow.clone(),
                    from: Default::default(),
                    to: Default::default(),
                });
            *span.from.entry(*from).or_default() += 1;
            *span.to.entry(*to).or_default() += 1;
            self.views += 1;
        }
        self.max_watch_len = self
            .max_watch_len
            .max(picked.watch.1.saturating_sub(picked.watch.0));
        self.by_watch.entry(picked.watch).or_default().insert(slot);
        self.slots.insert(slot, picked);
    }

}

#[allow(dead_code)]
pub(in crate::Graphics::Commands::Draw) fn joined(mut ranges: Vec<(u64, u64)>) -> Vec<(u64, u64)> {
    ranges.sort_unstable();
    let mut out: Vec<(u64, u64)> = Vec::with_capacity(ranges.len());
    for (start, end) in ranges {
        match out.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => out.push((start, end)),
        }
    }
    out
}

pub(in crate::Graphics::Commands::Draw) fn meets(joined: &[(u64, u64)], (start, end): (u64, u64)) -> bool {
    let k = joined.partition_point(|r| r.1 <= start);
    joined.get(k).is_some_and(|r| r.0 < end)
}

pub(in crate::Graphics::Commands::Draw) static DROPPED: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Commands::Draw) static DISPATCHED: AtomicU64 = AtomicU64::new(0);

pub(crate) fn dispatched() -> u64 {
    DISPATCHED.load(Ordering::Relaxed)
}

pub(in crate::Graphics::Commands::Draw) fn root_view(list: &HostList, memo: &mut Memo, address: u64, size: u64) -> Option<u64> {
    if crate::Graphics::Shadow::in_null_page(address) {
        return crate::Graphics::Shadow::zeros();
    }
    let shadow = memo.find(address, 1, Asker::RootCbv)?;
    let len = shadow.left(address).min(1 << 16);
    let gpu = shadow.gpu(address);

    let ask = if size != 0 {
        Ask::sized(Who::RootCbv, size)
    } else {
        Ask::sizeless(Who::RootCbv)
    };
    if gpu % 256 == 0 {
        shadow.refresh(list, address, len, ask);
        return Some(gpu);
    }

    if shadow.owned() {
        shadow.refresh(list, address, len, ask);
        if let Some(gpu) = list.card_constants(&shadow, address, len) {
            return Some(gpu);
        }
        crate::Graphics::Regions::refused(
            crate::Graphics::Regions::Refused::Constants,
            address as usize,
            len as usize,
        );
    }
    let (gpu, to) = list.scratch(len)?;
    list.defer_fill(
        to,
        address as *const u8,
        len as usize,
        crate::Graphics::Host::StepFrom::FillRoot,
    );
    Some(gpu)
}

pub(in crate::Graphics::Commands::Draw) fn view_bias(
    roots: &[Root],
    blocks: &[UploadBlock],
    slot: u8,
    find: impl FnOnce(u64) -> Option<std::sync::Arc<crate::Graphics::Shadow::Shadow>>,
) -> u32 {
    let Some(&Root::View(address, _)) = roots.get(usize::from(slot)) else {
        return 0;
    };
    if blocks
        .iter()
        .any(|b| b.start <= address && address - b.start < b.len)
    {
        return (address & 15) as u32;
    }
    find(address).map_or(0, |s| {
        // SAFETY: a live buffer.
        let base = unsafe { s.buffer.GetGPUVirtualAddress() };
        ((s.gpu(address) - base) & 15) as u32
    })
}

pub(in crate::Graphics::Commands::Draw) fn refresh_root_srv(
    list: &HostList,
    shadow: &std::sync::Arc<crate::Graphics::Shadow::Shadow>,
    address: u64,
    size: u64,
    len: u64,
) {
    let left = shadow.left(address);
    if size != 0 {
        let len = size.min(left);
        shadow.refresh_exact(list, address, len, Ask::sized(Who::RootSrvSized, size));
        return;
    }
    shadow.refresh(list, address, len, Ask::sizeless(Who::RootSrv));
}

pub(in crate::Graphics::Commands::Draw) fn root_srv_at(
    sent: &mut Sent,
    list: &HostList,
    gpu: Option<u64>,
    param: u32,
    compute: bool,
) -> bool {
    let Some(gpu) = gpu.or_else(crate::Graphics::Shadow::zeros) else {
        return false;
    };
    // SAFETY: an open list; the address is in a buffer the list holds, or

    unsafe { sent.set(list, compute, param, Arg::Srv, gpu) };
    true
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(in crate::Graphics::Commands::Draw) enum Arg {
    Srv = 1,
    Cbv,
    Uav,
    Table,
    Constants,
}

#[derive(Default)]
pub(in crate::Graphics::Commands::Draw) struct Had {
    pub(in crate::Graphics::Commands::Draw) kind: u8,

    pub(in crate::Graphics::Commands::Draw) value: u64,

    pub(in crate::Graphics::Commands::Draw) words: Vec<u32>,
}

#[derive(Default)]
pub(in crate::Graphics::Commands::Draw) struct Sent {
    pub(in crate::Graphics::Commands::Draw) had: [Vec<Had>; 2],
}

impl Sent {
    pub(in crate::Graphics::Commands::Draw) fn begin(&mut self, compute: bool) {
        self.had[usize::from(compute)]
            .iter_mut()
            .for_each(|h| h.kind = 0);
    }

    pub(in crate::Graphics::Commands::Draw) fn forget(&mut self, compute: bool, param: u32) {
        if let Some(h) = self.had[usize::from(compute)].get_mut(param as usize) {
            h.kind = 0;
        }
    }

    pub(in crate::Graphics::Commands::Draw) fn at(&mut self, compute: bool, param: u32) -> &mut Had {
        let had = &mut self.had[usize::from(compute)];
        if had.len() <= param as usize {
            had.resize_with(param as usize + 1, Had::default);
        }
        &mut had[param as usize]
    }

    pub(in crate::Graphics::Commands::Draw) unsafe fn set(&mut self, list: &HostList, compute: bool, param: u32, kind: Arg, value: u64) {
        use crate::Graphics::TableFill::{N, add};
        let table = kind == Arg::Table;
        let had = self.at(compute, param);
        if (had.kind, had.value) == (kind as u8, value) {
            add(
                if table {
                    N::RootTablesSame
                } else {
                    N::RootViewsSame
                },
                1,
            );
            return;
        }
        (had.kind, had.value) = (kind as u8, value);
        add(if table { N::RootTables } else { N::RootViews }, 1);
        let l = &list.list;
        // SAFETY: the caller's.
        unsafe {
            match (kind, compute) {
                (Arg::Srv, false) => l.SetGraphicsRootShaderResourceView(param, value),
                (Arg::Srv, true) => l.SetComputeRootShaderResourceView(param, value),
                (Arg::Cbv, false) => l.SetGraphicsRootConstantBufferView(param, value),
                (Arg::Cbv, true) => l.SetComputeRootConstantBufferView(param, value),
                (Arg::Uav, false) => l.SetGraphicsRootUnorderedAccessView(param, value),
                (Arg::Uav, true) => l.SetComputeRootUnorderedAccessView(param, value),
                (Arg::Table, false) => l.SetGraphicsRootDescriptorTable(
                    param,
                    D3D12_GPU_DESCRIPTOR_HANDLE { ptr: value },
                ),
                (Arg::Table, true) => l.SetComputeRootDescriptorTable(
                    param,
                    D3D12_GPU_DESCRIPTOR_HANDLE { ptr: value },
                ),
                (Arg::Constants, _) => unreachable!("constants are set whole (Sent::constants)"),
            }
        }
    }

    pub(in crate::Graphics::Commands::Draw) unsafe fn constants(&mut self, list: &HostList, compute: bool, param: u32, values: &[u32]) {
        use crate::Graphics::TableFill::{N, add};
        let had = self.at(compute, param);
        let (offset, span) = if had.kind == Arg::Constants as u8 && had.words.len() == values.len() {
            let mut first = 0usize;
            while first < values.len() && had.words[first] == values[first] {
                first += 1;
            }
            if first == values.len() {
                add(N::RootConstantsSame, 1);
                return;
            }
            let mut last = values.len() - 1;
            while last > first && had.words[last] == values[last] {
                last -= 1;
            }
            had.words[first..=last].copy_from_slice(&values[first..=last]);
            (first as u32, &values[first..=last])
        } else {
            had.kind = Arg::Constants as u8;
            had.words.clear();
            had.words.extend_from_slice(values);
            (0u32, values)
        };
        add(N::RootConstants, 1);
        let (l, count) = (&list.list, span.len() as u32);
        // SAFETY: the caller's.
        unsafe {
            if compute {
                l.SetComputeRoot32BitConstants(param, count, span.as_ptr().cast(), offset);
            } else {
                l.SetGraphicsRoot32BitConstants(param, count, span.as_ptr().cast(), offset);
            }
        }
    }
}

pub(in crate::Graphics::Commands::Draw) fn set(roots: &mut Vec<Root>, slot: u32, root: Root) {
    let slot = slot as usize;
    if roots.len() <= slot {
        roots.resize(slot + 1, Root::None);
    }
    roots[slot] = root;
}
