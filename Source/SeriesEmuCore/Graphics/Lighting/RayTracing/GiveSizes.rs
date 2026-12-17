use super::*;

pub(in crate::Graphics::Lighting::RayTracing) const MOST_GROUPS: u32 = 65535;
pub(in crate::Graphics::Lighting::RayTracing) const HEADER: u64 = 32;

pub(in crate::Graphics::Lighting::RayTracing) fn give_sizes(
    l: &HostList,
    post: Option<&Arc<PostBuild>>,
    jobs: &[Job],
    descs: &[(
        D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC,
        usize,
        Option<u32>,
    )],
)
{
    if let Some(post) = post
    {
        unsafe {
            l.list.ResourceBarrier(&[
                transition(
                    &post.resource,
                    D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                    D3D12_RESOURCE_STATE_COPY_SOURCE,
                ),
                uav_barrier(),
            ]);
        }
        l.keep(&post.resource);
    }

    let mut postGiven = 0u64;
    let mut postNoCopy = 0u64;

    for (_, k, slot) in descs
    {
        let job = &jobs[*k];
        if job.posts.is_empty()
        {
            continue;
        }
        let (Some(post), Some(slot)) = (post, slot) else
        {
            let why = if job.flags & ALLOW_COMPACTION == 0
            {
                C_POST_UNFLAGGED
            }
            else
            {
                C_POST_NO_BUFFER
            };
            C[why].fetch_add(job.posts.len() as u64, Ordering::Relaxed);
            continue;
        };

        for &dest in &job.posts
        {
            if crate::Graphics::Pieces::holds(dest, 8)
            {
                crate::Graphics::Pieces::refused(
                    crate::Graphics::Pieces::Refused::PostBuild,
                    dest,
                    8,
                );
                continue;
            }
            crate::Graphics::BufferObjects::destination(dest as usize, 8);

            if crate::Graphics::Regions::owned(dest as usize, 8)
            {
                let from = post.data as usize + 8 * *slot as usize;
                l.defer_write(
                    dest as *mut u8,
                    crate::Graphics::Queue::Written::Mapped(from),
                    8,
                );
                SLOTS
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(dest, (post.clone(), from));
                continue;
            }

            let Some(copy) = crate::Graphics::Shadow::find(dest, 8)
                .filter(|c| c.left(dest) >= 8 && !c.owned() && !c.uploaded())
            else
            {
                postNoCopy += 1;
                continue;
            };
            copy.refresh(l, dest, 8, Ask::sized(Who::RtRange, 8));
            copy.gpu_writes(l, dest, 8);
            unsafe {
                l.list.CopyBufferRegion(
                    &copy.buffer,
                    copy.offset(dest),
                    &post.resource,
                    8 * u64::from(*slot),
                    8,
                )
            };
            postGiven += 1;
        }
    }

    if postNoCopy > 0
    {
        C[C_POST_NO_COPY].fetch_add(postNoCopy, Ordering::Relaxed);
    }
    if postGiven > 0
    {
        C[C_POST_GIVEN].fetch_add(postGiven, Ordering::Relaxed);
        unsafe { l.list.ResourceBarrier(&[uav_barrier()]) };
    }
}

pub(in crate::Graphics::Lighting::RayTracing) static TOP_ASKS: Mutex<BTreeMap<u64, u32>> =
    Mutex::new(BTreeMap::new());

#[inline(always)]
pub(in crate::Graphics::Lighting::RayTracing) fn top_asks()
-> std::sync::MutexGuard<'static, BTreeMap<u64, u32>>
{
    TOP_ASKS.lock().unwrap_or_else(|e| e.into_inner())
}

pub(in crate::Graphics::Lighting::RayTracing) static ARRAYS: Mutex<BTreeMap<u64, Arc<Range>>> =
    Mutex::new(BTreeMap::new());

#[inline(always)]
pub(in crate::Graphics::Lighting::RayTracing) fn arrays()
-> std::sync::MutexGuard<'static, BTreeMap<u64, Arc<Range>>>
{
    ARRAYS.lock().unwrap_or_else(|e| e.into_inner())
}

pub(in crate::Graphics::Lighting::RayTracing) fn arrays_end(at: u64, len: u64)
{
    let ended: Vec<Arc<Range>> = {
        let mut a = arrays();
        let names: Vec<u64> = a.range(at..at + len.max(1)).map(|(&n, _)| n).collect();
        names.into_iter().filter_map(|n| a.remove(&n)).collect()
    };
    drop(ended);
}

pub(in crate::Graphics::Lighting::RayTracing) fn instance_array(job: &Job) -> Option<Arc<Range>>
{
    let len = u64::from(job.count) * 4;
    if let Some(r) = arrays().get(&job.dest).filter(|r| r.len >= len)
    {
        return Some(r.clone());
    }

    let given = range_at(job.dest).map_or(0, |r| r.1);
    let most = top_asks()
        .range(..=given)
        .map(|(_, &count)| count)
        .max()
        .unwrap_or(0);
    let made = allocate(u64::from(most.max(job.count)) * 4, 0, true);
    match &made
    {
        Some(r) =>
        {
            if arrays().insert(job.dest, r.clone()).is_some()
            {
                POS[X_ARRAYS_MOVED].fetch_add(1, Ordering::Relaxed);
            }
        }
        None =>
        {
            map().as_mut().and_then(|m| gone(m, job.dest));
        }
    }
    made
}

pub(in crate::Graphics::Lighting::RayTracing) fn write_copies(
    copies: &Copies,
    l: &HostList,
    jobs: &[Job],
    writes: &[(usize, Arc<Range>)],
)
{
    static RT_COPY_NAME: std::sync::OnceLock<std::sync::Arc<str>> = std::sync::OnceLock::new();
    l.used_pipeline(RT_COPY_NAME.get_or_init(|| std::sync::Arc::from("[layer: position copies]")));
    crate::Graphics::CardZones::own(l, "layer: position copies for the builds");
    copies.triangles.bind(l);

    let align = |a: u64| (a & !15, (a & 15) as u32);
    let mut totalTriangles = 0u64;

    for (k, range) in writes
    {
        let job = &jobs[*k];
        let geometries = job.geometries.len() as u32;
        let mut first = 0u32;

        unsafe {
            l.list
                .SetComputeRootUnorderedAccessView(4, copies.gpu + range.at);
        }

        for (g, d) in job.geometries.iter().enumerate()
        {
            let triangles = triangles_of(d);
            let t = unsafe { d.Anonymous.Triangles };
            let indexSize = match t.IndexFormat
            {
                DXGI_FORMAT_R16_UINT => 2,
                DXGI_FORMAT_R32_UINT => 4,
                _ => 0,
            };

            let any = if t.VertexBuffer.StartAddress != 0
            {
                t.VertexBuffer.StartAddress
            }
            else
            {
                copies.gpu
            };
            let (vb, vbias) = align(any);
            let (ib, ibias) = align(if indexSize != 0 && t.IndexBuffer != 0
            {
                t.IndexBuffer
            }
            else
            {
                any
            });
            let (tf, tbias) = align(if t.Transform3x4 != 0
            {
                t.Transform3x4
            }
            else
            {
                any
            });
            let groups = triangles.div_ceil(64).clamp(1, MOST_GROUPS);
            let constants = [
                triangles,
                first,
                g as u32,
                geometries,
                t.VertexFormat.0 as u32,
                t.VertexBuffer.StrideInBytes as u32,
                t.VertexCount,
                vbias,
                indexSize,
                ibias,
                u32::from(t.Transform3x4 != 0),
                tbias,
                groups * 64,
                0,
                0,
                0,
            ];

            unsafe {
                l.list.SetComputeRoot32BitConstants(
                    0,
                    constants.len() as u32,
                    constants.as_ptr().cast(),
                    0,
                );
                l.list.SetComputeRootShaderResourceView(1, vb);
                l.list.SetComputeRootShaderResourceView(2, ib);
                l.list.SetComputeRootShaderResourceView(3, tf);
                l.list.Dispatch(groups, 1, 1);
            }
            first += triangles;
        }
        l.hold(Box::new(range.clone()));
        totalTriangles += u64::from(first);
    }

    if !writes.is_empty()
    {
        POS[X_WRITTEN].fetch_add(writes.len() as u64, Ordering::Relaxed);
        POS[X_TRIANGLES].fetch_add(totalTriangles, Ordering::Relaxed);
    }
}

#[inline(always)]
pub(in crate::Graphics::Lighting::RayTracing) fn uav_barrier() -> D3D12_RESOURCE_BARRIER
{
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER {
                pResource: std::mem::ManuallyDrop::new(None),
            }),
        },
    }
}

pub(in crate::Graphics::Lighting::RayTracing) struct Pass
{
    pub(in crate::Graphics::Lighting::RayTracing) root: ID3D12RootSignature,
    pub(in crate::Graphics::Lighting::RayTracing) pso: ID3D12PipelineState,
}

impl Pass
{
    #[inline(always)]
    pub(in crate::Graphics::Lighting::RayTracing) fn bind(&self, l: &HostList)
    {
        unsafe {
            l.list.SetComputeRootSignature(&self.root);
            l.list.SetPipelineState(&self.pso);
        }
    }
}

pub(in crate::Graphics::Lighting::RayTracing) struct RootShape
{
    pub(in crate::Graphics::Lighting::RayTracing) constants: u32,
    pub(in crate::Graphics::Lighting::RayTracing) srvs: u32,
    pub(in crate::Graphics::Lighting::RayTracing) uavs: u32,
}

pub(in crate::Graphics::Lighting::RayTracing) const DECODE_ROOT: RootShape = RootShape {
    constants: 5,
    srvs: 1,
    uavs: 1,
};

pub(in crate::Graphics::Lighting::RayTracing) const POSITIONS_ROOT: RootShape = RootShape {
    constants: 4,
    srvs: 1,
    uavs: 1,
};

pub(in crate::Graphics::Lighting::RayTracing) const INSTANCES_ROOT: RootShape = RootShape {
    constants: 4,
    srvs: 3,
    uavs: 3,
};

pub(in crate::Graphics::Lighting::RayTracing) const TRIANGLES_ROOT: RootShape = RootShape {
    constants: 16,
    srvs: 3,
    uavs: 1,
};

pub(in crate::Graphics::Lighting::RayTracing) const COPY_ROOT: RootShape = RootShape {
    constants: 4,
    srvs: 0,
    uavs: 1,
};

pub(in crate::Graphics::Lighting::RayTracing) fn pass(
    device: &ID3D12Device,
    what: &str,
    source: &str,
    shape: &RootShape,
) -> Option<Pass>
{
    const D3DCOMPILE_OPTIMIZATION_LEVEL3: u32 = 1 << 15;
    let mut code: Option<ID3DBlob> = None;
    let mut errors: Option<ID3DBlob> = None;

    let compiled = unsafe {
        D3DCompile(
            source.as_ptr().cast(),
            source.len(),
            PCSTR::null(),
            None,
            None,
            s!("main"),
            s!("cs_5_1"),
            D3DCOMPILE_OPTIMIZATION_LEVEL3,
            0,
            &mut code,
            Some(&mut errors),
        )
    };
    if compiled.is_err()
    {
        let text = errors.map(|e| {
            let b = unsafe {
                std::slice::from_raw_parts(e.GetBufferPointer().cast::<u8>(), e.GetBufferSize())
            };
            String::from_utf8_lossy(b).into_owned()
        });
        tracing::warn!(
            what,
            errors = text.unwrap_or_default(),
            "host ray tracing: a pass of ours does not compile"
        );
        return None;
    }

    let code = code?;
    let mut params = Vec::with_capacity(1 + (shape.srvs + shape.uavs) as usize);
    params.push(crate::Graphics::Host::root_param_constants(
        0,
        shape.constants,
    ));
    params.extend((0..shape.srvs).map(|r| {
        crate::Graphics::Host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, r)
    }));
    params.extend((0..shape.uavs).map(|r| {
        crate::Graphics::Host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, r)
    }));

    let root = crate::Graphics::Host::root_signature_from_params(device, &params).ok()?;
    let pso = unsafe {
        let bytes =
            std::slice::from_raw_parts(code.GetBufferPointer().cast::<u8>(), code.GetBufferSize());
        device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::transmute_copy(&root),
            CS: D3D12_SHADER_BYTECODE {
                pShaderBytecode: bytes.as_ptr().cast(),
                BytecodeLength: bytes.len(),
            },
            ..Default::default()
        })
    };
    match pso
    {
        Ok(pso) => Some(Pass { root, pso }),
        Err(e) =>
        {
            tracing::warn!(what, error = %e, "host ray tracing: a pass of ours has no pipeline");
            None
        }
    }
}

#[inline(always)]
pub(in crate::Graphics::Lighting::RayTracing) const fn decoded_indices(triangles: u32) -> u64
{
    (triangles.div_ceil(2) as u64 * 12).next_multiple_of(256)
}

pub(in crate::Graphics::Lighting::RayTracing) const DECODE: &str = r"
cbuffer C : register(b0) { uint triangles; uint swap; uint bias; uint vertex_count; uint ib_bytes; };
ByteAddressBuffer ib : register(t0);
RWByteAddressBuffer outb : register(u0);
uint u16at(uint o) {
    uint a = bias + o;
    uint w = ib.Load(a & ~3u);
    return (w >> ((a & 2u) * 8u)) & 0xFFFFu;
}
uint3 corners(uint t, uint blocks, uint first, uint words) {
    if (t >= triangles || t >= words || vertex_count == 0u) return uint3(0u, 0u, 0u);
    uint tri_off = first + 4u * t;
    if (tri_off + 4u > ib_bytes) return uint3(0u, 0u, 0u);
    uint tri = ib.Load(bias + tri_off);
    uint block_id = tri >> 21;
    if (block_id >= blocks) return uint3(0u, 0u, 0u);
    uint2 rec = ib.Load2(bias + 12u + 16u * block_id);
    uint base = (((rec.x >> 14) & 1u) << 16) | (rec.y & 0xFFFFu);
    uint at = first + 4u * words;
    uint c0 = tri & 0x7Fu;
    uint c1 = (tri >> 7) & 0x7Fu;
    uint c2 = (tri >> 14) & 0x7Fu;
    if (swap != 0u) { uint c = c0; c0 = c2; c2 = c; }
    uint max_idx = base + max(c0, max(c1, c2));
    if (at + 2u * max_idx + 2u > ib_bytes) return uint3(0u, 0u, 0u);
    uint3 v = uint3(u16at(at + 2u * (base + c0)), u16at(at + 2u * (base + c1)), u16at(at + 2u * (base + c2)));
    if (v.x >= vertex_count || v.y >= vertex_count || v.z >= vertex_count) return uint3(0u, 0u, 0u);
    return v;
}
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint p = id.x;
    if (2u * p >= triangles) return;
    if (ib_bytes < 12u) { outb.Store3(12u * p, uint3(0u, 0u, 0u)); return; }
    uint blocks = ib.Load(bias) & 0x1FFFFu;
    uint words = ib.Load(bias + 4u);
    uint first = 12u + 16u * blocks;
    if (first > ib_bytes) { outb.Store3(12u * p, uint3(0u, 0u, 0u)); return; }
    uint3 a = corners(2u * p, blocks, first, words);
    uint3 b = corners(2u * p + 1u, blocks, first, words);
    outb.Store3(12u * p, uint3(a.x | (a.y << 16), a.z | (b.x << 16), b.y | (b.z << 16)));
}
";

pub(in crate::Graphics::Lighting::RayTracing) const POSITIONS: &str = r"
cbuffer C : register(b0) { uint vertices; uint stride; uint bias; uint unused; };
ByteAddressBuffer vb : register(t0);
RWByteAddressBuffer outb : register(u0);
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint v = id.x;
    if (v >= vertices) return;
    uint4 head = vb.Load4(bias);
    float3 offset = asfloat(head.xyz);
    float3 scale = asfloat(vb.Load3(bias + 16u));
    uint2 d = vb.Load2(bias + 32u + stride * v);
    float3 q = float3(float(d.x >> 8), float(((d.y & 0xFFFFu) << 8) | (d.x & 0xFFu)), float(d.y >> 16));
    float3 p = q * scale + offset;
    float3 o = head.w == 0u ? p.zyx : (head.w == 1u ? p.yzx : p);
    outb.Store3(12u * v, asuint(o));
}
";

pub(in crate::Graphics::Lighting::RayTracing) const INSTANCES: &str = r"
cbuffer C : register(b0) { uint count; uint entries; uint bias; uint unused; };
ByteAddressBuffer src : register(t0);
ByteAddressBuffer table : register(t1);
RWByteAddressBuffer outb : register(u0);
RWByteAddressBuffer misses : register(u1);
ByteAddressBuffer copies : register(t2);
RWByteAddressBuffer arrayb : register(u2);
bool before(uint2 a, uint2 b) { return a.y < b.y || (a.y == b.y && a.x < b.x); }
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint i = id.x;
    if (i >= count) return;
    uint at = bias + 64u * i;
    uint4 d0 = src.Load4(at);
    uint4 d1 = src.Load4(at + 16u);
    uint4 d2 = src.Load4(at + 32u);
    uint4 d3 = src.Load4(at + 48u);
    d3.y &= 0x0FFFFFFFu;
    uint2 blas = d3.zw;
    uint copy = 4294967295u;
    if (blas.x != 0u || blas.y != 0u) {
        uint lo = 0u;
        uint hi = entries;
        while (lo < hi) {
            uint mid = (lo + hi) / 2u;
            if (before(table.Load2(16u * mid), blas)) lo = mid + 1u; else hi = mid;
        }
        bool found = false;
        if (lo < entries) {
            uint2 k = table.Load2(16u * lo);
            found = k.x == blas.x && k.y == blas.y;
        }
        if (found) {
            d3.zw = table.Load2(16u * lo + 8u);
            copy = copies.Load(4u * lo);
        } else {
            d3.x &= 0x00FFFFFFu;
            d3.zw = uint2(0u, 0u);
            uint was;
            misses.InterlockedAdd(0, 1u, was);
        }
    }
    outb.Store4(64u * i, d0);
    outb.Store4(64u * i + 16u, d1);
    outb.Store4(64u * i + 32u, d2);
    outb.Store4(64u * i + 48u, d3);
    arrayb.Store(4u * i, copy);
}
";

pub(in crate::Graphics::Lighting::RayTracing) const TRIANGLES: &str = r"
cbuffer C : register(b0) {
    uint triangles; uint first; uint geometry; uint geometries;
    uint format; uint stride; uint vertices; uint vbias;
    uint index_size; uint ibias; uint transform; uint tbias;
    uint threads; uint unused0; uint unused1; uint unused2;
};
ByteAddressBuffer vb : register(t0);
ByteAddressBuffer ib : register(t1);
ByteAddressBuffer tf : register(t2);
RWByteAddressBuffer outb : register(u0);
uint byte_at(uint a) { return (vb.Load(a & ~3u) >> ((a & 3u) * 8u)) & 0xFFu; }
uint half_at(uint a) { return (vb.Load(a & ~3u) >> ((a & 2u) * 8u)) & 0xFFFFu; }
float unorm16(uint h) { return float(h) / 65535.0; }
float snorm16(uint h) { return max(float(asint(h << 16u) >> 16) / 32767.0, -1.0); }
float unorm8(uint b) { return float(b) / 255.0; }
float snorm8(uint b) { return max(float(asint(b << 24u) >> 24) / 127.0, -1.0); }
float3 vertex(uint v) {
    uint a = vbias + stride * min(v, vertices - 1u);
    if (format == 6u) return asfloat(vb.Load3(a));
    if (format == 10u) return f16tof32(uint3(half_at(a), half_at(a + 2u), half_at(a + 4u)));
    if (format == 34u) return float3(f16tof32(uint2(half_at(a), half_at(a + 2u))), 0.0);
    if (format == 13u) return float3(snorm16(half_at(a)), snorm16(half_at(a + 2u)), snorm16(half_at(a + 4u)));
    if (format == 37u) return float3(snorm16(half_at(a)), snorm16(half_at(a + 2u)), 0.0);
    if (format == 11u) return float3(unorm16(half_at(a)), unorm16(half_at(a + 2u)), unorm16(half_at(a + 4u)));
    if (format == 35u) return float3(unorm16(half_at(a)), unorm16(half_at(a + 2u)), 0.0);
    if (format == 24u) {
        uint w = vb.Load(a);
        return float3(float(w & 0x3FFu), float((w >> 10) & 0x3FFu), float((w >> 20) & 0x3FFu)) / 1023.0;
    }
    if (format == 28u) return float3(unorm8(byte_at(a)), unorm8(byte_at(a + 1u)), unorm8(byte_at(a + 2u)));
    if (format == 31u) return float3(snorm8(byte_at(a)), snorm8(byte_at(a + 1u)), snorm8(byte_at(a + 2u)));
    if (format == 49u) return float3(unorm8(byte_at(a)), unorm8(byte_at(a + 1u)), 0.0);
    if (format == 51u) return float3(snorm8(byte_at(a)), snorm8(byte_at(a + 1u)), 0.0);
    return float3(0.0, 0.0, 0.0);
}
uint index_of(uint k) {
    if (index_size == 0u) return k;
    if (index_size == 2u) {
        uint a = ibias + 2u * k;
        return (ib.Load(a & ~3u) >> ((a & 2u) * 8u)) & 0xFFFFu;
    }
    return ib.Load(ibias + 4u * k);
}
float3 placed(float3 p, float4 r0, float4 r1, float4 r2) {
    if (transform == 0u) return p;
    return float3(dot(r0.xyz, p) + r0.w, dot(r1.xyz, p) + r1.w, dot(r2.xyz, p) + r2.w);
}
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (id.x == 0u) {
        if (geometry == 0u) outb.Store(0u, geometries);
        outb.Store(4u + 4u * geometry, first);
        if (geometry + 1u == geometries) outb.Store(8u + 4u * geometry, first + triangles);
    }
    float4 r0 = float4(0.0, 0.0, 0.0, 0.0);
    float4 r1 = float4(0.0, 0.0, 0.0, 0.0);
    float4 r2 = float4(0.0, 0.0, 0.0, 0.0);
    if (transform != 0u && id.x < triangles) {
        r0 = asfloat(tf.Load4(tbias));
        r1 = asfloat(tf.Load4(tbias + 16u));
        r2 = asfloat(tf.Load4(tbias + 32u));
    }
    uint area = 4u * (geometries + 2u);
    for (uint t = id.x; t < triangles; t += threads) {
        float3 p0 = placed(vertex(index_of(3u * t)), r0, r1, r2);
        float3 p1 = placed(vertex(index_of(3u * t + 1u)), r0, r1, r2);
        float3 p2 = placed(vertex(index_of(3u * t + 2u)), r0, r1, r2);
        uint at = area + 36u * (first + t);
        outb.Store3(at, asuint(p0));
        outb.Store3(at + 12u, asuint(p1));
        outb.Store3(at + 24u, asuint(p2));
    }
}
";
