use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::ID3D12Device10;

const CASTS: [(u32, u32); 1] = [(42, 67)];

fn parse_enabled(raw: Option<&str>) -> bool {
    !matches!(
        raw.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("0" | "off" | "false")
    )
}

pub(crate) fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let raw = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            
            .ok();
        let on = parse_enabled(raw.as_deref());
        if !on {
            tracing::info!(
                "format views: disabled by environment; \
                 falling back to alias copies"
            );
        }
        on
    })
}

pub(crate) fn casting() -> Option<&'static ID3D12Device10> {
    if !enabled() {
        return None;
    }
    static SAID: std::sync::Once = std::sync::Once::new();
    let host = crate::Graphics::Host::host()?;
    let (device, relaxed, device10) = host.format_casting();
    SAID.call_once(|| {
        tracing::info!(
            relaxed_format_casting = relaxed,
            device10,
            "format views: a texture shaders write in a format the pair table casts is made castable to the format it \
             is read in, and the views placed at its memory in that format are views of it (without host \
             answer: copied into a texture of their own)"
        );
    });
    device
}

fn pair_with(on: bool, written: u32, read: u32) -> bool {
    on && CASTS.contains(&(written, read))
}

pub(crate) fn pair(written: u32, read: u32) -> bool {
    pair_with(enabled(), written, read)
}

fn casts_for_with(on: bool, format: u32, flags: u32, samples: u32, title: &[u32]) -> Vec<u32> {
    if !on {
        return Vec::new();
    }
    const DEPTH: u32 = 0x2;
    const UNORDERED: u32 = 0x4;
    let mut casts: Vec<u32> = if flags & UNORDERED != 0 && flags & DEPTH == 0 && samples <= 1 {
        CASTS
            .iter()
            .filter(|c| c.0 == format)
            .map(|c| c.1)
            .collect()
    } else {
        Vec::new()
    };
    for f in title.iter().map(|&f| crate::Graphics::Resource::pc_format(f)) {
        if f != 0 && f != format && !casts.contains(&f) {
            casts.push(f);
        }
    }
    casts
}

pub(crate) fn casts_for(format: u32, flags: u32, samples: u32, title: &[u32]) -> Vec<u32> {
    casts_for_with(enabled(), format, flags, samples, title)
}

#[derive(Clone, Copy)]
pub(crate) enum N {
    Made,

    Alive,
    AliveBytes,
    AliveViewed,

    NoCap,
    Failed,

    Views,

    LeftShape,
    LeftNotCastable,

    Copies,


    OtherFamily,


    TitleLists,
}
const COUNTS: usize = 14;
static COUNT: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];

pub(crate) fn add(n: N, by: u64) {
    COUNT[n as usize].fetch_add(by, Relaxed);
}

pub(crate) fn sub(n: N, by: u64) {
    COUNT[n as usize].fetch_sub(by, Relaxed);
}






#[cfg(test)]
mod Tests {
    use super::*;

    #[test]
    fn format_views_env_defaults_on_and_disables_cleanly() {
        assert!(parse_enabled(None));
        assert!(parse_enabled(Some("")));
        assert!(parse_enabled(Some("1")));
        assert!(parse_enabled(Some("on")));
        assert!(parse_enabled(Some("true")));
        assert!(!parse_enabled(Some("0")));
        assert!(!parse_enabled(Some(" 0 ")));
        assert!(!parse_enabled(Some("off")));
        assert!(!parse_enabled(Some("OFF")));
        assert!(!parse_enabled(Some("false")));
        assert!(!parse_enabled(Some(" False ")));

        assert!(pair_with(true, 42, 67));
        assert!(!pair_with(false, 42, 67));
        assert!(!pair_with(true, 28, 28));

        const UNORDERED: u32 = 0x4;
        const DEPTH: u32 = 0x2;
        assert_eq!(casts_for_with(true, 42, UNORDERED, 1, &[]), vec![67]);
        assert!(casts_for_with(false, 42, UNORDERED, 1, &[28]).is_empty());
        assert!(casts_for_with(true, 42, UNORDERED | DEPTH, 1, &[]).is_empty());
        assert!(casts_for_with(true, 42, UNORDERED, 4, &[]).is_empty());
    }
}
