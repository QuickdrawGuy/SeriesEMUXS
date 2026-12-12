use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709, DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020,
    DXGI_FORMAT, DXGI_FORMAT_R10G10B10A2_UNORM,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_OUTPUT_DESC1, IDXGIFactory1, IDXGIOutput, IDXGIOutput6,
    IDXGISwapChain3,
};
use windows::core::Interface;

static HDR_ACTIVE: AtomicBool = AtomicBool::new(false);

pub fn hdr_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        None::<std::ffi::OsString>.is_some_and(|v| v == "1")
            || None::<std::ffi::OsString>.is_some_and(|v| v == "1")
            || None::<std::ffi::OsString>.is_some_and(|v| v == "1")
    })
}

pub fn hdr_active() -> bool {
    HDR_ACTIVE.load(Ordering::Relaxed)
}

pub fn paper_white() -> f32 {
    static NITS: OnceLock<f32> = OnceLock::new();
    *NITS.get_or_init(|| {
        Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            
            
            .ok()
            .and_then(|s| s.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(150.0)
            .clamp(80.0, 500.0)
    })
}

fn desc1(output: &IDXGIOutput) -> Option<DXGI_OUTPUT_DESC1> {
    // SAFETY: plain query on a live DXGI output.
    unsafe { output.cast::<IDXGIOutput6>().ok()?.GetDesc1().ok() }
}

pub(crate) fn pick_output<T>(all: &[T], hdr: impl Fn(&T) -> bool) -> Option<usize> {
    all.iter().position(hdr).or((!all.is_empty()).then_some(0))
}

fn output_desc() -> Option<DXGI_OUTPUT_DESC1> {
    // SAFETY: DXGI calls on interfaces we own.
    unsafe {
        let own =
            crate::Graphics::Dxgi::hardware_adapter().map(|(adapter, _, _)| adapter.EnumOutputs(0));
        if let Some(Ok(output)) = &own
            && let Some(d) = desc1(output)
        {
            return Some(d);
        }
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        let mut all = Vec::new();
        for a in 0.. {
            let Ok(adapter) = factory.EnumAdapters1(a) else {
                break;
            };
            for o in 0.. {
                let Ok(output) = adapter.EnumOutputs(o) else {
                    break;
                };
                all.extend(desc1(&output));
            }
        }
        let picked = pick_output(&all, |d| {
            d.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020
        })?;
        if own.is_some() {
            tracing::info!(
                displays = all.len(),
                "HDR: rendering adapter has no direct display; queried outputs across all DXGI adapters"
            );
        }
        Some(all[picked])
    }
}

pub fn display_info() -> Option<[f32; 3]> {
    static INFO: OnceLock<Option<[f32; 3]>> = OnceLock::new();
    *INFO.get_or_init(|| {
        if !hdr_enabled() {
            return None;
        }
        let Some(d) = output_desc() else {
            tracing::warn!("HDR: could not query DXGI output; falling back to SDR");
            return None;
        };
        tracing::info!(
            color_space = d.ColorSpace.0,
            min_nits = d.MinLuminance,
            max_nits = d.MaxLuminance,
            max_full_nits = d.MaxFullFrameLuminance,
            "HDR display output queried via DXGI"
        );
        if d.ColorSpace != DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020 {
            tracing::warn!(
                color_space = d.ColorSpace.0,
                "HDR: Windows display is not in HDR mode; falling back to SDR"
            );
            return None;
        }
        let override_max = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            
            
            .ok()
            .and_then(|v| v.trim().parse::<f32>().ok())
            .map(|n| n.clamp(200.0, 10_000.0));
        let min = if d.MinLuminance > 0.0 && d.MinLuminance.is_finite() {
            d.MinLuminance
        } else {
            0.001
        };
        let mut max = if d.MaxLuminance > 100.0 && d.MaxLuminance.is_finite() {
            d.MaxLuminance
        } else {
            1000.0
        };
        let mut max_full = if d.MaxFullFrameLuminance > 100.0 && d.MaxFullFrameLuminance.is_finite()
        {
            d.MaxFullFrameLuminance
        } else {
            max
        };
        if let Some(m) = override_max {
            max = m;
            max_full = max_full.min(m);
        }
        Some([min, max, max_full])
    })
}

pub(crate) fn apply_swap_chain(swap_chain: &IDXGISwapChain3, format: DXGI_FORMAT) {
    let want_hdr = display_info().is_some() && format == DXGI_FORMAT_R10G10B10A2_UNORM;
    let cs = if want_hdr {
        DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020
    } else {
        DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709
    };
    let ok = unsafe { swap_chain.SetColorSpace1(cs) }.is_ok();
    HDR_ACTIVE.store(want_hdr && ok, Ordering::Relaxed);
    if want_hdr {
        if ok {
            tracing::info!("swap chain: HDR10 (DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020) active");
        } else {
            tracing::warn!("swap chain: SetColorSpace1(HDR10) failed; presenting SDR");
        }
    }
}

#[cfg(test)]
mod Tests {
    use super::pick_output;

    #[test]
    fn hdr_multi_adapter_output_pick_prefers_hdr_display() {
        assert_eq!(pick_output(&[false, true, true], |&h| h), Some(1));
        assert_eq!(pick_output(&[false, false], |&h| h), Some(0));
        assert_eq!(pick_output(&[true, false], |&h| h), Some(0));
        assert_eq!(pick_output::<bool>(&[], |&h| h), None);
    }
}
