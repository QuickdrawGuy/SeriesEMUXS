use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use crate::PipelineCache::{Cache, CacheKey};
use crate::ShaderIr::Emit::{HostShader, StaticSampler, UserData};
use crate::ShaderIr::Resource::RootIndexedView;
use crate::ShaderIr::{HwStage, RootType};

static CACHE: OnceLock<Cache> = OnceLock::new();
static HITS: AtomicU64 = AtomicU64::new(0);
static MISSES: AtomicU64 = AtomicU64::new(0);
static PENDING_WRITES: AtomicU64 = AtomicU64::new(0);

const SHADER_WRITER_SHARDS: usize = 4;

struct WriteJob {
    cache: Cache,
    key: CacheKey,
    bytes: Vec<u8>,
}

fn resolve_shader_writer_channel_bound(total_phys: Option<u64>) -> usize {
    match total_phys {
        Some(total) if total > 0 && total < (20 << 30) => 64,
        _ => 256,
    }
}

fn shader_writers() -> &'static [Option<Mutex<SyncSender<WriteJob>>>; SHADER_WRITER_SHARDS] {
    static WRITERS: OnceLock<[Option<Mutex<SyncSender<WriteJob>>>; SHADER_WRITER_SHARDS]> =
        OnceLock::new();
    WRITERS.get_or_init(|| {
        let bound = resolve_shader_writer_channel_bound(
            crate::Graphics::Pipeline::host_memory_status().map(|(total, _, _)| total),
        );
        std::array::from_fn(|shard| {
            let (tx, rx) = sync_channel::<WriteJob>(bound);
            let spawned = std::thread::Builder::new()
                .name(format!("SeriesEmu-shader-cache-{shard}"))
                .spawn(move || {
                    for job in rx {
                        if let Err(e) = job.cache.write_bytes(&job.key, &job.bytes) {
                            tracing::debug!(error = %e, "shader cache: background write failed");
                        }
                        PENDING_WRITES.fetch_sub(1, Ordering::Relaxed);
                    }
                });
            match spawned {
                Ok(_) => Some(Mutex::new(tx)),
                Err(e) => {
                    tracing::warn!(error = %e, shard, "shader cache: writer thread not started");
                    None
                }
            }
        })
    })
}

fn enqueue_write(cache: &Cache, key: CacheKey, bytes: Vec<u8>) {
    let hex_first = key.to_hex().as_bytes().first().copied().unwrap_or(0) as usize;
    let shard = hex_first % SHADER_WRITER_SHARDS;
    if let Some(sender) = &shader_writers()[shard] {
        PENDING_WRITES.fetch_add(1, Ordering::Relaxed);
        let sent = sender
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .send(WriteJob {
                cache: cache.clone(),
                key,
                bytes,
            })
            .is_ok();
        if sent {
            return;
        }
        PENDING_WRITES.fetch_sub(1, Ordering::Relaxed);
    } else if let Err(e) = cache.write_bytes(&key, &bytes) {
        tracing::debug!(error = %e, "shader cache: direct write failed");
    }
}

pub(crate) fn flush_writer() {
    while PENDING_WRITES.load(Ordering::Relaxed) > 0 {
        std::thread::sleep(Duration::from_millis(10));
    }
}

pub fn use_shader_cache(dir: PathBuf) {
    match Cache::open(dir) {
        Ok(cache) => {
            let _ = CACHE.set(cache);
        }
        Err(e) => {
            tracing::warn!(error = %e, "shader cache: cannot be opened, every shader is translated afresh")
        }
    }
}

const SHADER_CACHE_FORMAT_TAG: &[u8] = b"semu-vsh1-format-v4";

fn normalized_bool(option: Option<crate::System::LaunchOptions::LaunchOption>, default_on: bool) -> u8 {
    let raw = option.and_then(crate::System::LaunchOptions::Get).filter(|s| !s.trim().is_empty());
    let on = match raw.as_deref().map(str::trim) {
        Some("1") => true,
        Some("0") => false,
        _ => default_on,
    };
    u8::from(on)
}

pub(crate) fn build_digest() -> &'static [u8; 32] {
    build()
}

fn build() -> &'static [u8; 32] {
    static BUILD: OnceLock<[u8; 32]> = OnceLock::new();
    BUILD.get_or_init(|| {
        let limit = crate::ShaderIr::Emit::loop_limit();
        if limit != crate::ShaderIr::Emit::DEFAULT_LOOP_LIMIT {
            tracing::info!(
                limit,
                "shader loop limit: translated loops stop sooner"
            );
        }
        let mut hash = blake3::Hasher::new();
        for source in crate::ShaderIr::sources().iter().copied() {
            hash.update(&(source.len() as u64).to_le_bytes());
            hash.update(source.as_bytes());
        }
        hash.update(&(SHADER_CACHE_FORMAT_TAG.len() as u64).to_le_bytes());
        hash.update(SHADER_CACHE_FORMAT_TAG);
        hash.update(env!("CARGO_PKG_VERSION").as_bytes());
        hash.update(&limit.to_le_bytes());

        crate::Graphics::Descriptor::Host::probe_view_limit();
        hash.update(&crate::ShaderIr::Emit::view_heap_limit().to_le_bytes());
        hash.update(&crate::ShaderIr::Emit::view_title_limit().to_le_bytes());

        hash.update(&[u8::from(crate::ShaderIr::Emit::host_uses_wave32())]);

        let norm: &[(&str, u8)] = &[
            ("hw_rt", normalized_bool(Some(crate::System::LaunchOptions::LaunchOption::HardwareRayTracing), false)),
            (
                "hw_rt_lift",
                normalized_bool(None, true),
            ),
            (
                "hwrt_min_t",
                normalized_bool(None, true),
            ),
            (
                "bvh_miss",
                normalized_bool(None, true),
            ),
        ];
        for &(name, val) in norm {
            hash.update(name.as_bytes());
            hash.update(b"=");
            hash.update(&[val, 0]);
        }
        hash.update(&crate::ShaderIr::Emit::shader_opt().to_le_bytes());
        *hash.finalize().as_bytes()
    })
}

pub(crate) fn host_shader(container: &[u8]) -> Result<HostShader, String> {
    let translate = |c: &[u8]| crate::ShaderIr::Emit::translate(c).map_err(|e| e.to_string());

    let id = if crate::ShaderIr::Emit::hw_rt_lift() {
        "shader.dxil"
    } else {
        "shader-unlifted.dxil"
    };
    translation(container, id, translate)
}

pub(crate) fn host_shader_quad_masked(container: &[u8]) -> Result<HostShader, String> {
    let translate =
        |c: &[u8]| crate::ShaderIr::Emit::translate_quad_masked(c).map_err(|e| e.to_string());
    let id = if crate::ShaderIr::Emit::hw_rt_lift() {
        "shader-quad-mask.dxil"
    } else {
        "shader-quad-mask-unlifted.dxil"
    };
    translation(container, id, translate)
}

fn translation(
    container: &[u8],
    id: &'static str,
    translate: impl Fn(&[u8]) -> Result<HostShader, String> + Send + Sync,
) -> Result<HostShader, String> {
    match CACHE.get() {
        Some(cache) => cached(
            cache,
            id,
            build(),
            crate::ShaderIr::Emit::host_uses_wave32(),
            crate::ShaderIr::Emit::differs_by_diagnostics(container),
            &crate::ShaderIr::Emit::rules_for(container),
            container,
            translate,
        ),
        None => translate(container),
    }
}

const SHADER_CACHE_VERSION: u32 = 6;

fn cached(
    cache: &Cache,
    id: &'static str,
    build: &[u8; 32],
    wave32: bool,
    diagnostics: bool,
    rules: &[u8; 32],
    container: &[u8],
    translate: impl Fn(&[u8]) -> Result<HostShader, String> + Send + Sync,
) -> Result<HostShader, String> {
    // The AMD translations (`ShaderIr::Emit::host_is_amd`) in their own entries; on other
    // cards the key is what it was.
    let wave_b = [u8::from(wave32) | u8::from(crate::ShaderIr::Emit::host_is_amd()) << 1];
    let diag_b = [u8::from(diagnostics)];
    let key = {
        let _zone = crate::Profiling::zone!("shader cache: key");
        CacheKey::from_parts(
            id,
            SHADER_CACHE_VERSION,
            &[&build[..], &wave_b, &diag_b, &rules[..], container],
        )
    };

    {
        let _zone = crate::Profiling::zone!("shader cache: read");
        if let Some(bytes) = cache.read_bytes(&key) {
            if let Some(shader) = decode(&bytes) {
                HITS.fetch_add(1, Ordering::Relaxed);
                tracing::trace!(key = %key.to_hex(), "shader cache: from the cache");
                return Ok(shader);
            }
            tracing::debug!(key = %key.to_hex(), "shader cache: entry unreadable, translated again");
            cache.remove(&key);
        }
    }

    let shader = translate(container)?;
    let encoded = {
        let _zone = crate::Profiling::zone!("shader cache: encode");
        encode(&shader)
    };
    enqueue_write(cache, key, encoded);
    MISSES.fetch_add(1, Ordering::Relaxed);
    tracing::trace!(key = %key.to_hex(), "shader cache: translated and cached");
    Ok(shader)
}

const MAGIC: &[u8; 4] = b"VSH1";
const STAGES: [HwStage; 8] = [
    HwStage::Ls,
    HwStage::Hs,
    HwStage::Es,
    HwStage::Gs,
    HwStage::Vs,
    HwStage::Ps,
    HwStage::Ms,
    HwStage::Cs,
];

fn root_code(r: RootType) -> u32 {
    match r {
        RootType::Constants => 0,
        RootType::Descriptor => 1,
        RootType::Table => 2,
        RootType::ImmediateSampler => 3,
        RootType::ResourceHeap => 4,
        RootType::SamplerHeap => 5,
        RootType::Other(x) => 6 + x,
    }
}

fn root_type(code: u32) -> RootType {
    match code {
        0 => RootType::Constants,
        1 => RootType::Descriptor,
        2 => RootType::Table,
        3 => RootType::ImmediateSampler,
        4 => RootType::ResourceHeap,
        5 => RootType::SamplerHeap,
        x => RootType::Other(x - 6),
    }
}

fn encode(s: &HostShader) -> Vec<u8> {
    let mut out = Vec::with_capacity(
        64 + s.dxil.len()
            + s.user_data.len() * 16
            + s.samplers.len() * 16
            + s.static_samplers.len() * 40,
    );
    out.extend_from_slice(MAGIC);
    let word = |out: &mut Vec<u8>, v: u32| out.extend(v.to_le_bytes());
    let stage = STAGES.iter().position(|&x| x == s.stage).unwrap_or(0) as u32;
    word(&mut out, stage);
    word(&mut out, s.dxil.len() as u32);
    out.extend(&s.dxil);
    word(&mut out, s.user_data.len() as u32);
    for u in &s.user_data {
        for v in [u.index, u32::from(u.slot), root_code(u.root), u.dword] {
            word(&mut out, v);
        }
    }
    word(&mut out, s.samplers.len() as u32);
    for sampler in &s.samplers {
        for &v in sampler {
            word(&mut out, v);
        }
    }
    word(&mut out, s.static_samplers.len() as u32);
    for t in &s.static_samplers {
        let [u, v, w] = t.address;
        let words = [
            t.filter,
            u,
            v,
            w,
            t.mip_lod_bias.to_bits(),
            t.max_anisotropy,
            t.comparison,
            t.border,
            t.min_lod.to_bits(),
            t.max_lod.to_bits(),
        ];
        for v in words {
            word(&mut out, v);
        }
    }
    for slots in [&s.root_cbvs, &s.root_srvs, &s.root_uavs] {
        word(&mut out, slots.len() as u32);
        out.extend(slots);
    }
    word(&mut out, s.root_indexed_views.len() as u32);
    for view in &s.root_indexed_views {
        for value in [
            u32::from(view.table_slot),
            u32::from(view.constant_slot),
            view.constant_dword,
            view.byte_offset,
            u32::from(view.shift),
        ] {
            word(&mut out, value);
        }
    }
    word(&mut out, s.half_views.len() as u32);
    for &(slot, dword) in &s.half_views {
        word(&mut out, u32::from(slot));
        word(&mut out, dword);
    }
    word(&mut out, s.half_accesses);
    for n in s.lds_meetings {
        word(&mut out, n);
    }
    word(&mut out, s.constant_reads.len() as u32);
    for &(slot, dword, end, computed) in &s.constant_reads {
        for value in [u32::from(slot), dword, end, computed] {
            word(&mut out, value);
        }
    }
    word(&mut out, s.slot_views.len() as u32);
    for &(slot, entry) in &s.slot_views {
        word(&mut out, u32::from(slot));
        word(&mut out, entry);
    }
    out
}

fn decode(bytes: &[u8]) -> Option<HostShader> {
    struct Reader<'a>(&'a [u8]);
    impl<'a> Reader<'a> {
        fn take(&mut self, n: usize) -> Option<&'a [u8]> {
            let (head, rest) = self.0.split_at_checked(n)?;
            self.0 = rest;
            Some(head)
        }
        fn word(&mut self) -> Option<u32> {
            Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
        }
        fn list(&mut self) -> Option<Vec<u8>> {
            let n = self.word()? as usize;
            Some(self.take(n)?.to_vec())
        }
    }
    let mut r = Reader(bytes);
    if r.take(4)? != MAGIC {
        return None;
    }
    let stage = *STAGES.get(r.word()? as usize)?;
    let dxil = r.list()?;
    let n = r.word()? as usize;
    let mut user_data = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        user_data.push(UserData {
            index: r.word()?,
            slot: u8::try_from(r.word()?).ok()?,
            root: root_type(r.word()?),
            dword: r.word()?,
        });
    }
    let n = r.word()? as usize;
    let mut samplers = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        samplers.push([r.word()?, r.word()?, r.word()?, r.word()?]);
    }
    let n = r.word()? as usize;
    let mut static_samplers = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        static_samplers.push(StaticSampler {
            filter: r.word()?,
            address: [r.word()?, r.word()?, r.word()?],
            mip_lod_bias: f32::from_bits(r.word()?),
            max_anisotropy: r.word()?,
            comparison: r.word()?,
            border: r.word()?,
            min_lod: f32::from_bits(r.word()?),
            max_lod: f32::from_bits(r.word()?),
        });
    }
    let root_cbvs = r.list()?;
    let root_srvs = r.list()?;
    let root_uavs = r.list()?;
    let n = r.word()? as usize;
    let mut root_indexed_views = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        root_indexed_views.push(RootIndexedView {
            table_slot: u8::try_from(r.word()?).ok()?,
            constant_slot: u8::try_from(r.word()?).ok()?,
            constant_dword: r.word()?,
            byte_offset: r.word()?,
            shift: u8::try_from(r.word()?).ok().filter(|&s| s < 32)?,
        });
    }
    let n = r.word()? as usize;
    let mut half_views = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        half_views.push((u8::try_from(r.word()?).ok()?, r.word()?));
    }
    let half_accesses = r.word()?;
    let lds_meetings = [r.word()?, r.word()?];
    let n = r.word()? as usize;
    let mut constant_reads = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        constant_reads.push((
            u8::try_from(r.word()?).ok()?,
            r.word()?,
            r.word()?,
            r.word()?,
        ));
    }
    let n = r.word()? as usize;
    let mut slot_views = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        slot_views.push((u8::try_from(r.word()?).ok()?, r.word()?));
    }
    r.0.is_empty().then_some(HostShader {
        stage,
        dxil,
        user_data,
        samplers,
        static_samplers,
        root_cbvs,
        root_srvs,
        root_uavs,
        root_indexed_views,
        half_views,
        half_accesses,
        lds_meetings,
        constant_reads,
        slot_views,
    })
}

#[cfg(test)]
mod Tests {
    use super::*;

    #[test]
    fn shader_writer_channel_bound_scales_with_ram() {
        let gib = 1u64 << 30;
        assert_eq!(resolve_shader_writer_channel_bound(Some(16 * gib)), 64);
        assert_eq!(resolve_shader_writer_channel_bound(Some(19 * gib)), 64);
        assert_eq!(resolve_shader_writer_channel_bound(Some(20 * gib)), 256);
        assert_eq!(resolve_shader_writer_channel_bound(Some(32 * gib)), 256);
        assert_eq!(resolve_shader_writer_channel_bound(Some(64 * gib)), 256);
        assert_eq!(resolve_shader_writer_channel_bound(None), 256);
        assert_eq!(resolve_shader_writer_channel_bound(Some(0)), 256);
    }
}
