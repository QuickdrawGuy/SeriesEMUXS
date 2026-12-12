use super::*;

impl<T> Spare<T> {
    pub(in crate::Graphics::Host) const fn new() -> Self {
        Spare {
            kept: Vec::new(),
            bytes: 0,
        }
    }

    pub(in crate::Graphics::Host) fn take(&mut self, size: u64) -> Option<T> {
        let at = self.kept.iter().rposition(|(_, s)| *s == size)?;
        self.bytes -= size;
        Some(self.kept.remove(at).0)
    }

    pub(in crate::Graphics::Host) fn give(&mut self, thing: T, size: u64, most: u64) -> Option<T> {
        if self.bytes + size > most {
            return Some(thing);
        }
        self.bytes += size;
        self.kept.push((thing, size));
        None
    }
}

pub(in crate::Graphics::Host) static SPARE: Mutex<Spare<Chunk>> = Mutex::new(Spare::new());

pub(in crate::Graphics::Host) fn take_chunk(host: &Host, size: u64) -> Option<Chunk> {
    if let Some(chunk) = SPARE.lock().unwrap_or_else(|e| e.into_inner()).take(size) {
        ALIVE[3].fetch_sub(1, Ordering::Relaxed);
        ALIVE[4].fetch_sub(size, Ordering::Relaxed);
        ALIVE[5].fetch_add(1, Ordering::Relaxed);
        return Some(chunk);
    }
    let (buffer, data, card) = scratch_buffer(host, size)?;
    name(&buffer, || "list scratch".into());
    // SAFETY: a live buffer.
    let gpu = unsafe { buffer.GetGPUVirtualAddress() };
    ALIVE[1].fetch_add(1, Ordering::Relaxed);
    ALIVE[2].fetch_add(size, Ordering::Relaxed);
    Some(Chunk {
        buffer,
        data: data as usize,
        gpu,
        card,
    })
}

pub(in crate::Graphics::Host) fn give_chunks(chunks: Vec<(Chunk, u64)>) {
    if chunks.is_empty() {
        return;
    }
    let mut freed = Vec::new();
    {
        let mut spare = SPARE.lock().unwrap_or_else(|e| e.into_inner());
        for (chunk, size) in chunks {
            match spare.give(chunk, size, SPARE_MOST) {
                None => {
                    ALIVE[3].fetch_add(1, Ordering::Relaxed);
                    ALIVE[4].fetch_add(size, Ordering::Relaxed);
                }
                Some(chunk) => {
                    ALIVE[1].fetch_sub(1, Ordering::Relaxed);
                    ALIVE[2].fetch_sub(size, Ordering::Relaxed);
                    freed.push(chunk);
                }
            }
        }
    }

    drop(freed);
}

pub(in crate::Graphics::Host) static COMPARE_RING_LOW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(in crate::Graphics::Host) struct CompareRing {
    pub(in crate::Graphics::Host) cap: u32,

    pub(in crate::Graphics::Host) head: u32,

    pub(in crate::Graphics::Host) next_id: u64,

    pub(in crate::Graphics::Host) live_dwords: u32,

    pub(in crate::Graphics::Host) live: std::collections::VecDeque<(u64, u32, u32)>,
}

impl CompareRing {
    pub(in crate::Graphics::Host) fn new(cap: u32) -> Self {
        Self {
            cap,
            head: 0,
            next_id: 1,
            live_dwords: 0,
            live: std::collections::VecDeque::new(),
        }
    }

    pub(in crate::Graphics::Host) fn next_window(&self) -> (u32, u32) {
        if self.cap == 0 {
            return (0, 0);
        }
        let mut next_after_head = self.cap;
        let mut min_start = self.cap;
        let mut any_non_empty = false;
        for &(_, s, e) in &self.live {
            if s == e {
                continue;
            }
            any_non_empty = true;
            if s < min_start {
                min_start = s;
            }
            if s >= self.head && s < next_after_head {
                next_after_head = s;
            }
        }
        if !any_non_empty {
            return (0, self.cap);
        }
        let suffix_len = next_after_head.saturating_sub(self.head);
        let prefix_len = min_start;
        let wrap_threshold = (self.cap / 4).max(1);
        let base = if suffix_len < wrap_threshold && prefix_len > suffix_len {
            (0, prefix_len)
        } else {
            (self.head, next_after_head)
        };
        let base_len = base.1.saturating_sub(base.0);
        if base_len >= wrap_threshold || self.live.len() < 2 {
            return base;
        }

        let mut spans: Vec<(u32, u32)> = self
            .live
            .iter()
            .filter_map(|&(_, s, e)| (s < e).then_some((s, e)))
            .collect();
        if spans.is_empty() {
            return (0, self.cap);
        }
        spans.sort_unstable_by_key(|&(s, _)| s);
        let mut best = base;
        let mut best_len = base_len;
        let mut cursor = 0u32;
        for (s, e) in spans {
            if s > cursor {
                let gap = s - cursor;
                if gap > best_len {
                    best = (cursor, s);
                    best_len = gap;
                }
            }
            if e > cursor {
                cursor = e;
            }
        }
        if self.cap > cursor {
            let tail = self.cap - cursor;
            if tail > best_len {
                best = (cursor, self.cap);
            }
        }
        best
    }

    pub(in crate::Graphics::Host) fn is_low(&self) -> bool {
        if self.cap == 0 || self.live_dwords == 0 {
            return false;
        }
        let (start, limit) = self.next_window();
        let avail = limit.saturating_sub(start);
        avail < self.cap / 4 || u64::from(self.live_dwords) * 2 > u64::from(self.cap)
    }

    pub(in crate::Graphics::Host) fn commit(&mut self, start: u32, end: u32) -> u64 {
        debug_assert!(start <= end && end <= self.cap);
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        let len = end.saturating_sub(start);
        if len > 0 {
            self.head = end;
            self.live_dwords = self.live_dwords.saturating_add(len);
        }
        self.live.push_back((id, start, end));
        id
    }

    pub(in crate::Graphics::Host) fn retire(&mut self, id: u64, relay: bool) {
        if let Some(&(front_id, s, e)) = self.live.front()
            && front_id == id
        {
            self.live.pop_front();
            self.live_dwords = self.live_dwords.saturating_sub(e.saturating_sub(s));
        } else if let Some(pos) = self
            .live
            .iter()
            .position(|&(entry_id, _, _)| entry_id == id)
            && let Some((_, s, e)) = self.live.remove(pos)
        {
            self.live_dwords = self.live_dwords.saturating_sub(e.saturating_sub(s));
        }
        if !relay || self.live.is_empty() {
            self.live.clear();
            self.live_dwords = 0;
            self.head = 0;
        }
    }
}

pub(in crate::Graphics::Host) struct CardWork {
    pub(in crate::Graphics::Host) sync: Vec<Prelude>,

    pub(in crate::Graphics::Host) check: Vec<Prelude>,

    pub(in crate::Graphics::Host) fetch: Prelude,
    pub(in crate::Graphics::Host) root: ID3D12RootSignature,
    pub(in crate::Graphics::Host) pso: ID3D12PipelineState,

    pub(in crate::Graphics::Host) differs: (ID3D12Resource, usize, u64),

    pub(in crate::Graphics::Host) fetched: Option<(ID3D12Resource, usize, u64)>,

    pub(in crate::Graphics::Host) ring: CompareRing,

    pub(in crate::Graphics::Host) inflight: Option<CardInflight>,
}

pub(in crate::Graphics::Host) struct CardInflight {
    pub(in crate::Graphics::Host) root: ID3D12RootSignature,
    pub(in crate::Graphics::Host) pso: ID3D12PipelineState,

    pub(in crate::Graphics::Host) table: (ID3D12Resource, usize, u64),

    pub(in crate::Graphics::Host) fetched: (ID3D12Resource, usize, u32),

    pub(in crate::Graphics::Host) landed: u32,

    pub(in crate::Graphics::Host) brought: Vec<(
        std::sync::Arc<crate::Graphics::Shadow::Shadow>,
        usize,
        usize,
        u64,
    )>,
}

// SAFETY: D3D12 objects (free-threaded) and persistent mappings, used only

unsafe impl Send for CardWork {}

pub(in crate::Graphics::Host) static CARD_WORK: Mutex<Option<CardWork>> = Mutex::new(None);

pub(crate) fn root_param_constants(
    shader_register: u32,
    num_32bit_values: u32,
) -> D3D12_ROOT_PARAMETER {
    D3D12_ROOT_PARAMETER {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
        Anonymous: D3D12_ROOT_PARAMETER_0 {
            Constants: D3D12_ROOT_CONSTANTS {
                ShaderRegister: shader_register,
                RegisterSpace: 0,
                Num32BitValues: num_32bit_values,
            },
        },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    }
}

pub(crate) fn root_param_descriptor(
    parameter_type: D3D12_ROOT_PARAMETER_TYPE,
    shader_register: u32,
) -> D3D12_ROOT_PARAMETER {
    D3D12_ROOT_PARAMETER {
        ParameterType: parameter_type,
        Anonymous: D3D12_ROOT_PARAMETER_0 {
            Descriptor: D3D12_ROOT_DESCRIPTOR {
                ShaderRegister: shader_register,
                RegisterSpace: 0,
            },
        },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    }
}

pub(crate) fn root_signature_from_params(
    device: &ID3D12Device,
    params: &[D3D12_ROOT_PARAMETER],
) -> windows::core::Result<ID3D12RootSignature> {
    let desc = D3D12_ROOT_SIGNATURE_DESC {
        NumParameters: params.len() as u32,
        pParameters: params.as_ptr(),
        NumStaticSamplers: 0,
        pStaticSamplers: std::ptr::null(),
        Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
    };
    // SAFETY: `desc` points at the live `params` slice and the serialized

    unsafe {
        let mut blob: Option<windows::Win32::Graphics::Direct3D::ID3DBlob> = None;
        D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)?;
        let blob = blob.ok_or_else(windows::core::Error::empty)?;
        let bytes =
            std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
        device.CreateRootSignature(0, bytes)
    }
}

pub(crate) fn card_compare_root_signature(
    device: &ID3D12Device,
) -> windows::core::Result<ID3D12RootSignature> {
    root_signature_from_params(
        device,
        &[
            root_param_constants(0, 6),
            root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 0),
            root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 0),
            root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 1),
        ],
    )
}

pub(crate) fn card_fetch_root_signature(
    device: &ID3D12Device,
) -> windows::core::Result<ID3D12RootSignature> {
    root_signature_from_params(
        device,
        &[
            root_param_constants(0, 8),
            root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 0),
            root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 0),
            root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 1),
            root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 2),
        ],
    )
}

pub(crate) const CARD_COMPARE_WIDE: &str = r#"
cbuffer Span : register(b0) {
    uint first;
    uint skew;
    uint size;
    uint pieces;
    uint out_at;
    uint compare;
};
StructuredBuffer<uint> now : register(t0);
RWStructuredBuffer<uint> hashes : register(u0);
RWStructuredBuffer<uint> differs : register(u1);
groupshared uint4 part[64];
[numthreads(64, 1, 1)]
void main(uint3 group : SV_GroupID, uint t : SV_GroupIndex) {
    uint piece = first + group.x;
    uint lo = piece * 65536u;
    lo = lo > skew ? lo - skew : 0u;
    uint hi = min((piece + 1u) * 65536u - skew, size);
    lo = lo & ~15u;
    hi = (hi + 15u) & ~15u;
    uint4 h = uint4(0x9E3779B9u, 0x85EBCA6Bu, 0xC2B2AE35u, 0x27D4EB2Fu) ^ ((t + 1u) * 0x9E3779B1u);
    [loop]
    for (uint at = lo + t * 16u; at < hi; at += 1024u) {
        uint w = at / 4u;
        uint4 v = uint4(now[w], now[w + 1u], now[w + 2u], now[w + 3u]);
        h = (h ^ v) * uint4(0x01000193u, 0x9E3779B1u, 0x85EBCA77u, 0xC2B2AE3Du);
        h = h.yzwx ^ (h >> 15);
    }
    // Two rounds in which every word goes into every other.
    h = (h ^ (h >> 16)) * 0x85EBCA6Bu;
    h += h.yzwx;
    h = (h ^ (h >> 13)) * 0xC2B2AE35u;
    h += h.zwxy;
    h ^= h >> 16;
    part[t] = h;
    GroupMemoryBarrierWithGroupSync();
    if (t != 0u || group.x >= pieces) return;
    uint4 all = uint4(0u, 0u, 0u, 0u);
    [loop]
    for (uint i = 0u; i < 64u; i++) {
        all += part[i];
    }
    uint hw = piece * 4u;
    if (compare != 0u) {
        uint4 old = uint4(hashes[hw], hashes[hw + 1u], hashes[hw + 2u], hashes[hw + 3u]);
        differs[(out_at / 4u) + group.x] = any(all != old) ? 1u : 0u;
        if (compare == 2u) {
            hashes[hw] = all.x;
            hashes[hw + 1u] = all.y;
            hashes[hw + 2u] = all.z;
            hashes[hw + 3u] = all.w;
        }
    } else {
        hashes[hw] = all.x;
        hashes[hw + 1u] = all.y;
        hashes[hw + 2u] = all.z;
        hashes[hw + 3u] = all.w;
    }
}
"#;

pub(in crate::Graphics::Host) fn inflight_fetch() -> bool {
    late()
}

pub(in crate::Graphics::Host) const INFLIGHT_FETCH_BYTES: u64 = 64 << 20;

pub(crate) const INFLIGHT_SLOT: u64 = (64 << 10) + 16;

pub(crate) fn inflight_slots(bytes: u64) -> u32 {
    let wanted = (bytes >> 16).clamp(1, 1 << 15);
    1u32 << (63 - wanted.leading_zeros())
}

pub(crate) const INFLIGHT_NONE: u32 = 0xffff_ffff;

pub(crate) fn inflight_piece_from(span: &crate::Graphics::Shadow::CardSpan, i: u32) -> usize {
    let lo = (span.first + i) as usize * 65536;
    let lo = lo.saturating_sub(span.skew as usize);
    lo & !15
}

pub(crate) fn inflight_gets_slot(k: u32, floor: u32, slots: u32) -> bool {
    k.wrapping_sub(floor) < slots
}

pub(crate) const CARD_FETCH: &str = r#"
#define SLOT 65552u
#define NONE 0xffffffffu
cbuffer Span : register(b0) {
    uint first;    // the first piece
    uint skew;     // where the copy starts in its piece 0
    uint size;     // the copy's buffer, in bytes (a multiple of 64 KiB)
    uint pieces;
    uint out_at;   // the first piece's dword in `differs`, in bytes
    uint landed;   // every ticket below it is landed
    uint slots;    // slots of `fetched`
    uint groups;   // groups dispatched
};
StructuredBuffer<uint> now : register(t0);
RWStructuredBuffer<uint> differs : register(u0);
RWStructuredBuffer<uint> table : register(u1);
RWStructuredBuffer<uint> fetched : register(u2);
groupshared uint ticket;
[numthreads(64, 1, 1)]
void main(uint3 group : SV_GroupID, uint t : SV_GroupIndex) {
    [loop]
    for (uint i = group.x; i < pieces; i += groups) {
        if (t == 0u) {
            uint entry = NONE;
            if (differs[(out_at / 4u) + i] != 0u) {
                uint k;
                InterlockedAdd(table[0], 1u, k);
                entry = k;
            }
            table[1u + (out_at / 4u) + i] = entry;
            ticket = entry;
        }
        GroupMemoryBarrierWithGroupSync();
        uint k = ticket;
        GroupMemoryBarrierWithGroupSync();
        if (k != NONE && (k - landed) < slots) {
            uint piece = first + i;
            uint lo = piece * 65536u;
            lo = lo > skew ? lo - skew : 0u;
            uint hi = min((piece + 1u) * 65536u - skew, size);
            lo = lo & ~15u;
            hi = (hi + 15u) & ~15u;
            uint into = (k % slots) * (SLOT / 4u);
            [loop]
            for (uint at = lo + t * 16u; at < hi; at += 1024u) {
                uint w = at / 4u;
                uint d = into + (at - lo) / 4u;
                fetched[d] = now[w];
                fetched[d + 1u] = now[w + 1u];
                fetched[d + 2u] = now[w + 2u];
                fetched[d + 3u] = now[w + 3u];
            }
        }
    }
}
"#;

pub(in crate::Graphics::Host) static CARD_PASSES: [std::sync::atomic::AtomicU64; 3] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 3];

pub(in crate::Graphics::Host) struct CardRange {
    pub(in crate::Graphics::Host) shadow: std::sync::Arc<crate::Graphics::Shadow::Shadow>,

    pub(in crate::Graphics::Host) declared: (usize, usize),
    pub(in crate::Graphics::Host) span: crate::Graphics::Shadow::CardSpan,

    pub(in crate::Graphics::Host) at: u32,

    pub(in crate::Graphics::Host) compared: bool,
}

pub(in crate::Graphics::Host) struct CardPlan {
    pub(in crate::Graphics::Host) ranges: Vec<CardRange>,

    pub(in crate::Graphics::Host) check: Option<ID3D12CommandList>,

    pub(in crate::Graphics::Host) _synced: Vec<std::sync::Arc<crate::Graphics::Shadow::Shadow>>,

    pub(in crate::Graphics::Host) lists: Vec<(bool, Prelude)>,

    pub(in crate::Graphics::Host) sent_as: u64,

    pub(in crate::Graphics::Host) inflight: bool,

    pub(in crate::Graphics::Host) inflight_landed: u32,

    pub(in crate::Graphics::Host) ring_id: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum StepFrom {
    CopyRegion,

    CopyResource,

    FillTable,

    FillRoot,

    FillUpload,

    FillFootprint,
}

impl StepFrom {

}
