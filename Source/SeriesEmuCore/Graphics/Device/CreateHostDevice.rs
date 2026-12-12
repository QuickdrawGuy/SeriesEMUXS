use super::*;

pub fn create_host_device() -> windows::core::Result<(
    windows::Win32::Graphics::Direct3D12::ID3D12Device,
    Option<Dxgi::SelectedAdapterInfo>,
)> {
    use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
    use windows::Win32::Graphics::Direct3D12::{D3D12CreateDevice, ID3D12Device};
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory2, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter1,
        IDXGIFactory4,
    };

    let mut device: Option<ID3D12Device> = None;
    let mut info: Option<Dxgi::SelectedAdapterInfo> = None;
    let mut last_err: Option<windows::core::Error> = None;

    // SAFETY: D3D12CreateDevice with valid DXGI adapters (or None for fallback).
    unsafe {
        for sel in Dxgi::ranked_hardware_adapters() {
            let desc = sel.adapter.GetDesc1().ok();
            if let Some(ref d) = desc
                && (d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0
            {
                continue;
            }
            let vendor = desc.as_ref().map_or(0, |d| d.VendorId);
            let dev_id = desc.as_ref().map_or(0, |d| d.DeviceId);
            let mut candidate: Option<ID3D12Device> = None;
            let created = D3D12CreateDevice(&sel.adapter, D3D_FEATURE_LEVEL_12_0, &mut candidate)
                .and_then(|()| candidate.ok_or_else(windows::core::Error::empty));
            match created {
                Ok(dev) => match check_enhanced_barriers(&dev) {
                    Ok(()) => {
                        let (_, _, min_lanes) = record_adapter_metadata(&dev, Some(&sel.adapter));
                        let selected = Dxgi::SelectedAdapterInfo::from_parts(
                            sel.name,
                            sel.dedicated_bytes,
                            sel.luid,
                        );
                        let override_active = Dxgi::adapter_override().is_some();
                        tracing::info!(
                            adapter = %selected.name,
                            vendor = format_args!("{vendor:#06x}"),
                            device = format_args!("{dev_id:#06x}"),
                            own_memory_mb = selected.dedicated_mb(),
                            vram_tier = selected.tier.label(),
                            recommended_fg_cap = selected.tier.recommended_fg_cap(),
                            wave_lane_count_min = min_lanes,
                            override_active,
                            "SeriesEmu host device: created on high-performance adapter"
                        );
                        let _ = ACTIVE_ADAPTER.set(selected.clone());
                        info = Some(selected);
                        device = Some(dev);
                        break;
                    }
                    Err(e) => {
                        tracing::info!(
                            adapter = %sel.name,
                            vendor = format_args!("{vendor:#06x}"),
                            vram_mb = sel.dedicated_bytes >> 20,
                            error = %e,
                            "SeriesEmu host device: skipping adapter without enhanced barriers"
                        );
                        last_err = Some(e);
                    }
                },
                Err(e) => {
                    tracing::warn!(
                        adapter = %sel.name,
                        vendor = format_args!("{vendor:#06x}"),
                        vram_mb = sel.dedicated_bytes >> 20,
                        error = %e,
                        "SeriesEmu host device: skipping adapter (D3D12CreateDevice failed)"
                    );
                    last_err = Some(e);
                }
            }
        }
        if device.is_none() {
            D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device)
                .map_err(|e| last_err.clone().unwrap_or(e))?;
            let dev = device
                .as_ref()
                .ok_or_else(|| last_err.clone().unwrap_or_else(windows::core::Error::empty))?;
            check_enhanced_barriers(dev).map_err(|e| last_err.unwrap_or(e))?;
            let fallback_adapter =
                CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0))
                    .and_then(|factory| {
                        factory.EnumAdapterByLuid::<IDXGIAdapter1>(dev.GetAdapterLuid())
                    })
                    .ok();
            let (vendor, dev_id, min_lanes) =
                record_adapter_metadata(dev, fallback_adapter.as_ref());
            if let Some(ref adapter) = fallback_adapter
                && let Ok(desc) = adapter.GetDesc1()
            {
                let end = desc
                    .Description
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(desc.Description.len());
                let name = String::from_utf16_lossy(&desc.Description[..end]);
                let selected = Dxgi::SelectedAdapterInfo::from_parts(
                    name,
                    desc.DedicatedVideoMemory as u64,
                    desc.AdapterLuid,
                );
                let _ = ACTIVE_ADAPTER.set(selected.clone());
                info = Some(selected);
            }
            tracing::info!(
                vendor = format_args!("{vendor:#06x}"),
                device = format_args!("{dev_id:#06x}"),
                wave_lane_count_min = min_lanes,
                "SeriesEmu host device: created on default D3D12 adapter"
            );
        }
    }

    let device = device.ok_or_else(windows::core::Error::empty)?;
    Ok((device, info))
}

pub fn active_adapter() -> Option<&'static Dxgi::SelectedAdapterInfo> {
    ACTIVE_ADAPTER.get()
}

pub fn active_vram_tier() -> Option<Dxgi::VramTier> {
    if let Some(info) = ACTIVE_ADAPTER.get() {
        return Some(info.tier);
    }
    Dxgi::detected_vram_tier().map(|(tier, _)| tier)
}

pub fn host_device_removed_reason(
    device: &windows::Win32::Graphics::Direct3D12::ID3D12Device,
) -> Option<windows::core::HRESULT> {
    // SAFETY: plain COM query on a live D3D12 device.
    let hr = unsafe { device.GetDeviceRemovedReason() };
    hr.err().map(|e| e.code())
}
