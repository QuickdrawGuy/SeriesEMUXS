use super::*;

pub(in crate::Graphics::Lighting::Ambient) fn chroma_scrub() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        chroma_scrub_for(
            None::<OsString>.as_deref(),
        )
    })
}

pub(in crate::Graphics::Lighting::Ambient) fn chroma_scrub_for(env: Option<&OsStr>) -> bool {
    env.is_some_and(|v| v == "1")
}

pub(in crate::Graphics::Lighting::Ambient) fn ambient_filter() -> u32 {
    static SET: OnceLock<u32> = OnceLock::new();
    *SET.get_or_init(|| {
        let raw = None::<String>;
        let default_kinds = default_ambient_filter(indoor_bloom_fix());
        let kinds = parse_ambient_filter(raw.as_deref(), default_kinds);
        if raw.is_some() || kinds != 0 {
            tracing::info!(
                kinds,
                "probe colours taken as garbage: 0 none, 1 magenta and deep blue, 2 neon green too"
            );
        }
        kinds
    })
}

pub(in crate::Graphics::Lighting::Ambient) fn default_ambient_filter(_indoor_bloom_fix: bool) -> u32
{
    /*Scrub neon-green RT-OFF screen-probe garbage (bit 2) while skipping the magenta/blue killer (bit 4) so blue police lights stay clean.*/
    3
}

pub(in crate::Graphics::Lighting::Ambient) fn parse_ambient_filter(raw: Option<&str>, default_kinds: u32) -> u32
{
    raw.and_then(|v| v.trim().parse::<u32>().ok())
        .filter(|&v| v <= 3)
        .unwrap_or(default_kinds)
}

pub(in crate::Graphics::Lighting::Ambient) fn probe_filter_flags(chroma: bool, filter: u32) -> u32
{
    let mut flags = u32::from(chroma);
    match filter
    {
        0 => flags |= 4,
        1 => {}
        2 => flags |= 2,
        _ => flags |= 4 | 2,
    }
    flags
}

pub(in crate::Graphics::Lighting::Ambient) fn shade() -> [f32; 2] {
    static SET: OnceLock<[f32; 2]> = OnceLock::new();
    *SET.get_or_init(|| {
        let mut shade = [0.0, 0.6];
        let set = None::<String>.unwrap_or_default();
        for (to, v) in shade.iter_mut().zip(set.split(',')) {
            if let Ok(v) = v.trim().parse() {
                *to = v;
            }
        }
        shade
    })
}

pub(crate) fn specular_alpha() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        !None::<String>
            .is_some_and(|v| v.trim() == "0")
    })
}
