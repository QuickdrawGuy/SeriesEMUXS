use super::*;

pub fn is_integrated_gpu(name: &str) -> bool {
    if name.trim().is_empty() {
        return false;
    }
    if is_virtual_gpu(name) {
        return true;
    }
    let u = name.to_ascii_uppercase();
    if is_known_discrete_name(&u) {
        return false;
    }

    if u.starts_with("AMD RADEON(TM) GRAPHICS") || u.starts_with("AMD RADEON GRAPHICS") {
        return true;
    }

    if let Some(at) = u.find("RADEON") {
        let rest = u[at + 6..].trim_start_matches("(TM)").trim_start();
        if rest.starts_with("VEGA") && rest.contains("GRAPHICS") {
            return true;
        }
        if rest.starts_with("8050S") || rest.starts_with("8060S") {
            return true;
        }
        let token = rest.split_whitespace().next().unwrap_or("");
        if token.len() == 4
            && token.ends_with('M')
            && token[..3].bytes().all(|b| b.is_ascii_digit())
        {
            return true;
        }
    }

    if u.contains("INTEL")
        && (u.contains("UHD GRAPHICS")
            || u.contains("IRIS")
            || u.contains("HD GRAPHICS")
            || u == "INTEL(R) GRAPHICS"
            || u == "INTEL GRAPHICS"
            || u.contains("ARC(TM) GRAPHICS")
            || u.contains("ARC GRAPHICS")
            || u.contains("130V")
            || u.contains("140V")
            || u.contains("130T")
            || u.contains("140T"))
    {
        return true;
    }
    false
}

pub(in crate::Graphics::Presentation::Dxgi) fn is_discrete_candidate<A>(c: &AdapterCandidate<A>) -> bool {
    if is_integrated_gpu(&c.name) {
        return false;
    }
    c.dedicated_bytes >= CARD_MEMORY || is_known_discrete_name(&c.name.to_ascii_uppercase())
}

pub fn adapter_override() -> Option<String> {
    Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
        
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

pub(crate) fn rank_adapters<A>(
    all: Vec<AdapterCandidate<A>>,
    named: Option<&str>,
) -> Vec<SelectedAdapter<A>> {
    fn sort_pool<A>(mut pool: Vec<AdapterCandidate<A>>) -> Vec<AdapterCandidate<A>> {
        let monitor_winner = if pool.len() > 1 {
            pool.iter()
                .position(|c| c.has_monitor && c.dedicated_bytes >= CARD_MEMORY)
        } else {
            None
        };
        let mut ordered = Vec::with_capacity(pool.len());
        if let Some(pos) = monitor_winner {
            ordered.push(pool.remove(pos));
        }
        pool.sort_by(|a, b| {
            b.dedicated_bytes
                .cmp(&a.dedicated_bytes)
                .then_with(|| a.high_perf_rank.cmp(&b.high_perf_rank))
        });
        ordered.extend(pool);
        ordered
    }

    let to_selected = |c: AdapterCandidate<A>| SelectedAdapter {
        adapter: c.adapter,
        name: c.name,
        dedicated_bytes: c.dedicated_bytes,
        luid: c.luid,
    };

    let named = named
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_ascii_lowercase);
    let mut all = all;
    let mut out = Vec::with_capacity(all.len());
    if let Some(ref needle) = named
        && let Some(pos) = all
            .iter()
            .position(|c| c.name.to_ascii_lowercase().contains(needle.as_str()))
    {
        out.push(to_selected(all.remove(pos)));
    }

    let has_non_virtual = all.iter().any(|c| !is_virtual_gpu(&c.name));
    let hw: Vec<AdapterCandidate<A>> = if has_non_virtual {
        all.into_iter()
            .filter(|c| !is_virtual_gpu(&c.name))
            .collect()
    } else {
        all
    };
    let (discrete, integrated): (Vec<_>, Vec<_>) = hw.into_iter().partition(is_discrete_candidate);
    out.extend(sort_pool(discrete).into_iter().map(to_selected));
    out.extend(sort_pool(integrated).into_iter().map(to_selected));
    out
}

pub fn select_adapter<A>(
    all: Vec<AdapterCandidate<A>>,
    named: Option<&str>,
) -> Option<SelectedAdapter<A>> {
    rank_adapters(all, named).into_iter().next()
}

pub(crate) fn ranked_hardware_adapters() -> Vec<SelectedAdapter<IDXGIAdapter1>> {
    // SAFETY: plain DXGI queries.
    unsafe {
        let Ok(factory): Result<IDXGIFactory1, _> = CreateDXGIFactory1() else {
            return Vec::new();
        };
        let mut all = Vec::new();
        let mut rank = 0usize;

        if let Ok(factory6) = factory.cast::<IDXGIFactory6>() {
            for i in 0.. {
                let Ok(adapter): Result<IDXGIAdapter1, _> =
                    factory6.EnumAdapterByGpuPreference(i, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE)
                else {
                    break;
                };
                let Ok(desc) = adapter.GetDesc1() else {
                    continue;
                };
                if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                    continue;
                }
                let len = desc
                    .Description
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(desc.Description.len());
                let name = String::from_utf16_lossy(&desc.Description[..len]);
                let has_monitor = adapter.EnumOutputs(0).is_ok();
                all.push(AdapterCandidate {
                    adapter,
                    name,
                    dedicated_bytes: desc.DedicatedVideoMemory as u64,
                    has_monitor,
                    luid: desc.AdapterLuid,
                    high_perf_rank: rank,
                });
                rank += 1;
            }
        }

        if all.is_empty() {
            for i in 0.. {
                let Ok(adapter) = factory.EnumAdapters1(i) else {
                    break;
                };
                let Ok(desc) = adapter.GetDesc1() else {
                    continue;
                };
                if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                    continue;
                }
                let len = desc
                    .Description
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(desc.Description.len());
                let name = String::from_utf16_lossy(&desc.Description[..len]);
                let has_monitor = adapter.EnumOutputs(0).is_ok();
                all.push(AdapterCandidate {
                    adapter,
                    name,
                    dedicated_bytes: desc.DedicatedVideoMemory as u64,
                    has_monitor,
                    luid: desc.AdapterLuid,
                    high_perf_rank: rank,
                });
                rank += 1;
            }
        }

        rank_adapters(all, adapter_override().as_deref())
    }
}

pub fn hardware_adapter_with_luid() -> Option<(IDXGIAdapter1, String, u64, LUID)> {
    let sel = ranked_hardware_adapters().into_iter().next()?;
    Some((sel.adapter, sel.name, sel.dedicated_bytes, sel.luid))
}

pub fn hardware_adapter() -> Option<(IDXGIAdapter1, String, u64)> {
    hardware_adapter_with_luid().map(|(a, name, bytes, _)| (a, name, bytes))
}

pub fn selected_card() -> Option<(String, u64)> {
    hardware_adapter_with_luid().map(|(_, name, bytes, _)| (name, bytes >> 20))
}

pub const DXGI_ERROR_DEVICE_REMOVED_CODE: u32 = 0x887A_0005;

pub const DXGI_ERROR_DEVICE_HUNG_CODE: u32 = 0x887A_0006;

pub const DXGI_ERROR_DEVICE_RESET_CODE: u32 = 0x887A_0007;

pub const DXGI_ERROR_DRIVER_INTERNAL_ERROR_CODE: u32 = 0x887A_0020;

pub const DXGI_STATUS_OCCLUDED_CODE: u32 = 0x087A_0001;

pub(in crate::Graphics::Presentation::Dxgi) static PRESENT_TEARING_REFUSED: AtomicBool = AtomicBool::new(false);

pub const fn is_device_removed_hr(hr: windows::core::HRESULT) -> bool {
    matches!(
        hr.0 as u32,
        DXGI_ERROR_DEVICE_REMOVED_CODE
            | DXGI_ERROR_DEVICE_HUNG_CODE
            | DXGI_ERROR_DEVICE_RESET_CODE
            | DXGI_ERROR_DRIVER_INTERNAL_ERROR_CODE
    )
}

pub const fn is_occluded_hr(hr: windows::core::HRESULT) -> bool {
    hr.0 as u32 == DXGI_STATUS_OCCLUDED_CODE
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresentOutcome {
    Ok,
    Occluded,
    DeviceLost(u32),
    TearingRefused(u32),
    OtherError(u32),
}

pub const fn classify_present_result(
    hr: windows::core::HRESULT,
    used_tearing: bool,
) -> PresentOutcome {
    if hr.0 == 0 {
        PresentOutcome::Ok
    } else if is_occluded_hr(hr) {
        PresentOutcome::Occluded
    } else if is_device_removed_hr(hr) {
        PresentOutcome::DeviceLost(hr.0 as u32)
    } else if hr.0 < 0 && used_tearing {
        PresentOutcome::TearingRefused(hr.0 as u32)
    } else if hr.0 < 0 {
        PresentOutcome::OtherError(hr.0 as u32)
    } else {
        PresentOutcome::Ok
    }
}

pub fn tearing_env_disabled() -> bool {
    static DISABLED: OnceLock<bool> = OnceLock::new();
    *DISABLED.get_or_init(|| {
        let off = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            
            .is_ok_and(|v| v.trim() == "0");
        if off {
            tracing::info!("swap chain: tearing disabled");
        }
        off
    })
}

pub fn present_tearing_refused() -> bool {
    PRESENT_TEARING_REFUSED.load(Ordering::Relaxed)
}

pub fn mark_tearing_refused() {
    PRESENT_TEARING_REFUSED.store(true, Ordering::Relaxed);
}

pub fn tearing_allowed(factory: &IDXGIFactory2) -> bool {
    if tearing_env_disabled() || present_tearing_refused() {
        return false;
    }
    let Ok(factory5) = factory.cast::<IDXGIFactory5>() else {
        return false;
    };
    let mut allowed = windows::core::BOOL(0);
    // SAFETY: a BOOL-sized answer for DXGI_FEATURE_PRESENT_ALLOW_TEARING.
    let asked = unsafe {
        factory5.CheckFeatureSupport(
            DXGI_FEATURE_PRESENT_ALLOW_TEARING,
            std::ptr::from_mut(&mut allowed).cast(),
            size_of_val(&allowed) as u32,
        )
    };
    let ok = asked.is_ok() && allowed.as_bool();
    tracing::info!(
        tearing = ok,
        "swap chain: frames shown as soon as presented"
    );
    ok
}

pub fn effective_present_flags(tearing_enabled: bool) -> DXGI_PRESENT {
    if tearing_enabled && !present_tearing_refused() {
        DXGI_PRESENT_ALLOW_TEARING
    } else {
        DXGI_PRESENT(0)
    }
}

pub fn handle_present_result(
    hr: windows::core::HRESULT,
    frame: u64,
    used_tearing: bool,
) -> PresentOutcome {
    static REFUSED_LOGGED: AtomicBool = AtomicBool::new(false);
    let outcome = classify_present_result(hr, used_tearing);
    match outcome {
        PresentOutcome::Ok | PresentOutcome::Occluded => {}
        PresentOutcome::DeviceLost(code) => {
            tracing::error!(
                code = format_args!("{code:#010x}"),
                message = %hr.message(),
                frame,
                "swap chain: host GPU device lost at Present"
            );
        }
        PresentOutcome::TearingRefused(code) => {
            mark_tearing_refused();
            tracing::warn!(
                code = format_args!("{code:#010x}"),
                frame,
                "swap chain: tearing Present refused; falling back to VSync for the rest of the run"
            );
        }
        PresentOutcome::OtherError(code) => {
            if !REFUSED_LOGGED.swap(true, Ordering::Relaxed) {
                tracing::warn!(
                    code = format_args!("{code:#010x}"),
                    message = %hr.message(),
                    frame,
                    "swap chain: Present refused (logged once)"
                );
            }
        }
    }
    outcome
}

pub fn check_present_hr_or_fail(hr: windows::core::HRESULT, frame: u64) {
    if is_device_removed_hr(hr) {
        crate::Graphics::Host::fail(format_args!(
            "host GPU device removed at Present ({:#010x}: {}) on frame {frame}",
            hr.0 as u32,
            hr.message()
        ));
    }
}

pub fn primary_gpu_summary() -> Option<(String, u64, u32)>
{
    let adapters = ranked_hardware_adapters();
    let a = adapters.first()?;
    // SAFETY: live IDXGIAdapter1 from ranked_hardware_adapters.
    let vendor_id = unsafe { a.adapter.GetDesc1().ok().map_or(0, |d| d.VendorId) };
    Some((a.name.clone(), a.dedicated_bytes, vendor_id))
}

pub fn present_checked(swap_chain: &IDXGISwapChain3, frame: u64, allow_tearing: bool) {
    let use_tearing = allow_tearing && !present_tearing_refused();
    let flags = if use_tearing {
        DXGI_PRESENT_ALLOW_TEARING
    } else {
        DXGI_PRESENT(0)
    };
    // SAFETY: live swap chain with back buffer ready to present.
    let hr = unsafe { swap_chain.Present(0, flags) };
    match handle_present_result(hr, frame, use_tearing) {
        PresentOutcome::DeviceLost(_) => check_present_hr_or_fail(hr, frame),
        PresentOutcome::TearingRefused(_) => {
            // SAFETY: retry once without tearing flag.
            let retry = unsafe { swap_chain.Present(0, DXGI_PRESENT(0)) };
            check_present_hr_or_fail(retry, frame);
        }
        PresentOutcome::Ok | PresentOutcome::Occluded | PresentOutcome::OtherError(_) => {}
    }
}
