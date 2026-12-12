use std::borrow::Cow;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use windows::Win32::Graphics::Direct3D::ID3DBlob;
use windows::Win32::Graphics::Direct3D12::{
    D3D_ROOT_SIGNATURE_VERSION_1, D3D12_COMPARISON_FUNC, D3D12_FILTER,
    D3D12_ROOT_SIGNATURE_DESC, D3D12_SHADER_VISIBILITY_ALL, D3D12_STATIC_BORDER_COLOR,
    D3D12_STATIC_SAMPLER_DESC, D3D12_TEXTURE_ADDRESS_MODE, D3D12SerializeRootSignature,
    ID3D12Device, ID3D12RootSignature,
};

const NVIDIA_VENDOR_ID: u32 = 0x10DE;
const STABLE_SALT: &str = "sampler places v1";

/// Compact immutable representation of a D3D12 static sampler configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct SamplerSpec {
    filter: u16,
    addr_u: u8,
    addr_v: u8,
    addr_w: u8,
    max_anisotropy: u8,
    comparison: u8,
    border: u8,
    mip_lod_bias_bits: u32,
    min_lod_bits: u32,
    max_lod_bits: u32,
}

impl SamplerSpec {
    const fn new(
        filter: u16,
        addr: [u8; 3],
        mip_lod_bias_bits: u32,
        max_anisotropy: u8,
        comparison: u8,
        border: u8,
        min_lod_bits: u32,
        max_lod_bits: u32,
    ) -> Self {
        Self {
            filter,
            addr_u: addr[0],
            addr_v: addr[1],
            addr_w: addr[2],
            max_anisotropy,
            comparison,
            border,
            mip_lod_bias_bits,
            min_lod_bits,
            max_lod_bits,
        }
    }

    #[inline]
    fn to_d3d12_desc(self) -> D3D12_STATIC_SAMPLER_DESC {
        D3D12_STATIC_SAMPLER_DESC {
            Filter: D3D12_FILTER(i32::from(self.filter)),
            AddressU: D3D12_TEXTURE_ADDRESS_MODE(i32::from(self.addr_u)),
            AddressV: D3D12_TEXTURE_ADDRESS_MODE(i32::from(self.addr_v)),
            AddressW: D3D12_TEXTURE_ADDRESS_MODE(i32::from(self.addr_w)),
            MipLODBias: f32::from_bits(self.mip_lod_bias_bits),
            MaxAnisotropy: u32::from(self.max_anisotropy),
            ComparisonFunc: D3D12_COMPARISON_FUNC(i32::from(self.comparison)),
            BorderColor: D3D12_STATIC_BORDER_COLOR(i32::from(self.border)),
            MinLOD: f32::from_bits(self.min_lod_bits),
            MaxLOD: f32::from_bits(self.max_lod_bits),
            ShaderRegister: 0,
            RegisterSpace: 0,
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        }
    }
}

/// Ordered catalog of static samplers used by the title.
/// Append-only: index order determines driver-assigned hardware sampler slots.
const SAMPLER_CATALOG: [SamplerSpec; 25] = [
    SamplerSpec::new(0x15, [3, 3, 3], 0x0, 1, 1, 0, 0x0, 0x41400000),
    SamplerSpec::new(0x15, [1, 1, 1], 0x0, 1, 1, 0, 0x0, 0x41400000),
    SamplerSpec::new(0x00, [3, 3, 3], 0x0, 1, 1, 0, 0x0, 0x41400000),
    SamplerSpec::new(0x14, [3, 3, 3], 0x0, 1, 1, 0, 0x0, 0x41400000),
    SamplerSpec::new(0x95, [4, 4, 3], 0x0, 1, 4, 2, 0x0, 0x41400000),
    SamplerSpec::new(0x15, [4, 4, 3], 0x0, 1, 1, 2, 0x0, 0x41400000),
    SamplerSpec::new(0x15, [4, 4, 4], 0x0, 1, 1, 0, 0x0, 0x41400000),
    SamplerSpec::new(0x00, [1, 1, 1], 0x0, 1, 1, 0, 0x0, 0x41400000),
    SamplerSpec::new(0x95, [3, 3, 3], 0x0, 1, 4, 0, 0x0, 0x41400000),
    SamplerSpec::new(0x14, [1, 1, 1], 0x0, 1, 1, 0, 0x0, 0x41400000),
    SamplerSpec::new(0x55, [1, 1, 1], 0x0, 4, 1, 0, 0x0, 0x41400000),
    SamplerSpec::new(0x00, [4, 4, 4], 0x0, 1, 1, 0, 0x0, 0x41400000),
    SamplerSpec::new(0x15, [3, 1, 1], 0x0, 1, 1, 0, 0x0, 0x41400000),
    SamplerSpec::new(0x14, [1, 1, 4], 0x0, 1, 1, 0, 0x0, 0x41400000),
    SamplerSpec::new(0x55, [4, 4, 4], 0x0, 4, 1, 0, 0x0, 0x41400000),
    SamplerSpec::new(0x14, [4, 4, 4], 0x0, 1, 1, 0, 0x0, 0x41400000),
    SamplerSpec::new(0x55, [3, 3, 3], 0x0, 4, 1, 0, 0x0, 0x41400000),
    SamplerSpec::new(0x55, [3, 3, 3], 0x0, 8, 1, 0, 0x0, 0x41400000),
    SamplerSpec::new(0x55, [1, 1, 1], 0xbfc00000, 2, 1, 0, 0x0, 0x41400000),
    SamplerSpec::new(0x15, [4, 4, 4], 0x0, 1, 1, 2, 0x0, 0x41400000),
    SamplerSpec::new(0x15, [1, 1, 1], 0xbf000000, 1, 1, 0, 0x0, 0x41400000),
    SamplerSpec::new(0x15, [3, 4, 1], 0x0, 1, 1, 0, 0x0, 0x41400000),
    SamplerSpec::new(0x15, [4, 4, 1], 0x0, 1, 1, 0, 0x0, 0x41400000),
    SamplerSpec::new(0x00, [4, 4, 1], 0x0, 1, 1, 0, 0x0, 0x41400000),
    SamplerSpec::new(0x15, [3, 3, 1], 0x0, 1, 1, 0, 0x0, 0x41400000),
];

/// Retains pinned root signatures for the device lifetime so NVIDIA's driver
/// preserves deterministic hardware sampler slot indices.
struct SamplerPins {
    _roots: Box<[ID3D12RootSignature]>,
    cache_salt: Cow<'static, str>,
}

// SAFETY: `ID3D12RootSignature` is free-threaded and remains immutable once stored.
unsafe impl Send for SamplerPins {}
unsafe impl Sync for SamplerPins {}

static PINS: OnceLock<SamplerPins> = OnceLock::new();

/// Pre-registers the title's static samplers in deterministic order immediately
/// after device creation on native Windows NVIDIA adapters.
pub(crate) fn prime(device: &ID3D12Device) {
    if PINS.get().is_some()
        || crate::Graphics::Host::on_wine()
        || crate::Graphics::Device::adapter_vendor_id() != NVIDIA_VENDOR_ID
    {
        return;
    }

    let mut roots = Vec::with_capacity(SAMPLER_CATALOG.len());
    for &spec in &SAMPLER_CATALOG {
        match create_single_sampler_root(device, spec) {
            Ok(root) => roots.push(root),
            Err(err) => {
                record_unstable_pins(roots, spec, &err);
                return;
            }
        }
    }

    tracing::info!(
        samplers = roots.len(),
        "static samplers pinned in deterministic order (NVIDIA)"
    );
    let _ = PINS.set(SamplerPins {
        _roots: roots.into_boxed_slice(),
        cache_salt: Cow::Borrowed(STABLE_SALT),
    });
}

#[cold]
#[inline(never)]
fn record_unstable_pins(
    roots: Vec<ID3D12RootSignature>,
    failed_spec: SamplerSpec,
    err: &windows::core::Error,
) {
    tracing::warn!(
        error = %err,
        sampler = ?failed_spec,
        "static sampler pinning incomplete; isolating pipeline cache keys for this session"
    );
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let _ = PINS.set(SamplerPins {
        _roots: roots.into_boxed_slice(),
        cache_salt: Cow::Owned(format!("sampler places unstable {nonce}")),
    });
}

/// Returns the pipeline cache discriminator tied to the pinned sampler layout,
/// or an empty string when deterministic slot ordering is not required.
#[inline(always)]
pub(crate) fn salt() -> &'static str {
    PINS.get().map_or("", |pins| pins.cache_salt.as_ref())
}

fn create_single_sampler_root(
    device: &ID3D12Device,
    spec: SamplerSpec,
) -> windows::core::Result<ID3D12RootSignature> {
    let sampler = spec.to_d3d12_desc();
    let desc = D3D12_ROOT_SIGNATURE_DESC {
        NumStaticSamplers: 1,
        pStaticSamplers: &sampler,
        ..Default::default()
    };

    let mut blob: Option<ID3DBlob> = None;
    // SAFETY: `sampler` outlives the serialization call; `blob` buffer is read before drop.
    unsafe {
        D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)?;
        let blob = blob.ok_or_else(windows::core::Error::empty)?;
        let bytes = std::slice::from_raw_parts(
            blob.GetBufferPointer().cast::<u8>(),
            blob.GetBufferSize(),
        );
        device.CreateRootSignature(0, bytes)
    }
}

#[cfg(test)]
mod Tests {
    use super::*;

    #[test]
    fn sampler_catalog_entries_are_unique() {
        let unique: std::collections::HashSet<_> = SAMPLER_CATALOG.iter().collect();
        assert_eq!(unique.len(), SAMPLER_CATALOG.len());
    }
}