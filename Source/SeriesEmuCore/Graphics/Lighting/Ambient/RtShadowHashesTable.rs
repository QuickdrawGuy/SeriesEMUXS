use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Role {
    Resolve,

    Radiance,

    Air,

    Alpha,

    Reflect,

    Miss,
}

pub(in crate::Graphics::Lighting::Ambient) const RT_SHADOW_HASHES: [&str; 34] = [
    "0275bde6a28e48ad",
    "08ef61b38bdc988b",
    "1250dc0656b3c091",
    "17829ac71aab4e8d",
    "221925bf9ed4e06e",
    "22f3f0f74693bff9",
    "43ce3255529b200a",
    "534b3645dd344ab2",
    "693d1d787d4a22eb",
    "7ec122fc9eedf367",
    "813783478ebb80e6",
    "881646f629ed5b13",
    "9701445db7a7e2f9",
    "9ad3577822ed8af2",
    "a0544eac81df1fc8",
    "a1b20bc47e3c9597",
    "a1e563ed5a217ebb",
    "a41f0b553a07e79d",
    "a96bb7e19625fc8d",
    "afeea48bbb9913ad",
    "b1e1f8b58b12a8bb",
    "b53dd5baea7ac7da",
    "ba263b6ab4b6d619",
    "c2d3fdeffa839418",
    "c331a83aa58c3d33",
    "d2f4f8e0e2610d8c",
    "d4c32d1ea3b676be",
    "d50c03da6d935d87",
    "e8c962358d862e3f",
    "e9c39e7efe3c508d",
    "f656e96a62bb116b",
    "fb515ca95d694c18",
    "ff6a098566877642",
    "ffd9788ba9fec033",
];

#[inline]
pub(crate) fn is_rt_shadow_hash(hash: &str) -> bool {
    RT_SHADOW_HASHES.binary_search(&hash).is_ok()
}

pub(crate) fn role_by_hash(hash: &str) -> Option<Role> {
    role_by_hash_with_opts(hash, alpha() > 0.0, reflect_cap() > 0.0)
}

pub(in crate::Graphics::Lighting::Ambient) fn role_by_hash_with_opts(hash: &str, alpha_on: bool, reflect_on: bool) -> Option<Role> {
    match hash {
        "2bed88a03a2f5558" | "2fc5d11ece80c884" | "34fb51b8a0312e82" | "3b4f6eb5edb79848"
        | "5053352ac4370ca1" | "cf76630573822d04" => Some(Role::Resolve),

        "e6d8226a6870f577" => Some(Role::Radiance),

        "b7de1a805fbbac3c" => Some(Role::Air),

        "0b922bb75dab88ed" if alpha_on => Some(Role::Alpha),

        "3c9d23fa83d63d43" | "4031c6c05fa7ec48" | "71883e40620a567a" | "81c535cf85fd9fd5"
            if reflect_on =>
        {
            Some(Role::Reflect)
        }

        "06bb6e728c7c99bf" => Some(Role::Miss),
        _ => None,
    }
}

#[allow(dead_code)]
pub(crate) fn role(container: &[u8]) -> Option<Role> {
    role_with_opts(container, alpha() > 0.0, reflect_cap() > 0.0)
}

#[cfg_attr(not(test), allow(dead_code))]
pub(in crate::Graphics::Lighting::Ambient) fn role_with_opts(container: &[u8], alpha_on: bool, reflect_on: bool) -> Option<Role> {
    let has = |name: &[u8]| container.windows(name.len()).any(|w| w == name);
    if has(b"CS_ScreenProbes_TemporalResolve") {
        Some(Role::Resolve)
    } else if has(b"CS_CacheScreenSpaceRadiance") {
        Some(Role::Radiance)
    } else if has(b"CS_AccumulateLocalLightInscatteringVolume") {
        Some(Role::Air)
    } else if alpha_on && has(b"CS_SpatialFilterAlpha") {
        Some(Role::Alpha)
    } else if reflect_on && (has(b"CS_TemporalResolve2_Opaque") || has(b"CS_TemporalResolveOpaque"))
    {
        Some(Role::Reflect)
    } else if is_miss(container) {
        Some(Role::Miss)
    } else {
        None
    }
}

#[cfg_attr(not(test), allow(dead_code))]
pub(in crate::Graphics::Lighting::Ambient) fn is_miss(container: &[u8]) -> bool {
    const NAME: &[u8] = b"CS_RayMiss_";
    container.windows(NAME.len() + 9).any(|w| {
        w.starts_with(NAME)
            && w[NAME.len()..NAME.len() + 8]
                .iter()
                .all(u8::is_ascii_hexdigit)
            && w[NAME.len() + 8] == b'_'
    })
}

pub(crate) const LIGHT: (u8, u32) = (1, 176);

pub(crate) const DEPTH: (u8, u32) = (0, 464);

pub(crate) const RADIANCE: (u8, u32) = (1, 16);

pub(crate) const AIR: (u8, u32) = (1, 32);

pub(crate) const ALPHA: (u8, u32) = (1, 24);

pub(crate) const REFLECT_PACKED: (u8, u32) = (1, 144);

pub(crate) const REFLECT_FLOAT: (u8, u32) = (1, 128);

pub(crate) const MISS_LIGHT: (u8, u32) = (1, 104);

pub(crate) const MISS_DEPTH: (u8, u32) = (0, 1000);

pub(crate) const MISS_OPAQUE: u32 = 0;

pub(crate) const MISS_ALPHA: u32 = 1;

pub(in crate::Graphics::Lighting::Ambient) const DEFAULT_AMBIENT_LEVEL: f32 = 0.8;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(in crate::Graphics::Lighting::Ambient) enum Set {
    Off,
    Estimate(f32),
    Constant(f32),
}

pub(in crate::Graphics::Lighting::Ambient) fn parse(set: &str) -> Set {
    let set = set.trim();
    let number = |t: &str| {
        t.trim()
            .parse::<f32>()
            .ok()
            .filter(|v| v.is_finite() && *v > 0.0)
    };
    match set.strip_prefix("constant:") {
        Some(level) => number(level).map_or(Set::Off, Set::Constant),
        None => number(set).map_or(Set::Off, Set::Estimate),
    }
}

pub(in crate::Graphics::Lighting::Ambient) fn set_from(raw: Option<&str>, hw_rt: bool) -> Set {
    if hw_rt {
        return Set::Off;
    }
    match raw {
        None => Set::Estimate(DEFAULT_AMBIENT_LEVEL),
        Some(s) => parse(s),
    }
}

pub(in crate::Graphics::Lighting::Ambient) fn set() -> Set {
    static SET: OnceLock<Set> = OnceLock::new();
    *SET.get_or_init(|| {
        set_from(
            None::<String>.as_deref(),
            crate::ShaderIr::Emit::hw_rt(),
        )
    })
}

pub(crate) fn on() -> bool {
    !crate::ShaderIr::Emit::hw_rt() && (set() != Set::Off || specular().is_some())
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(in crate::Graphics::Lighting::Ambient) struct Specular {
    pub(in crate::Graphics::Lighting::Ambient) share: f32,
    pub(in crate::Graphics::Lighting::Ambient) sky: f32,
    pub(in crate::Graphics::Lighting::Ambient) cap: f32,
}

#[cfg_attr(not(test), allow(dead_code))]
pub(in crate::Graphics::Lighting::Ambient) fn parse_specular(set: &str) -> Option<Specular> {
    let mut parts = set
        .split(',')
        .map(|t| t.trim().parse::<f32>().ok().filter(|v| v.is_finite()));
    let share = parts.next().flatten().filter(|v| *v > 0.0)?;
    let sky = parts.next().flatten().map_or(0.0, |v| v.clamp(0.0, 1.0));
    let cap = parts
        .next()
        .flatten()
        .filter(|v| *v > 0.0)
        .map_or(1.0, |v| v.clamp(0.1, 8.0));
    Some(Specular { share, sky, cap })
}

pub(in crate::Graphics::Lighting::Ambient) fn specular() -> Option<Specular>
{
    static SET: OnceLock<Option<Specular>> = OnceLock::new();
    *SET.get_or_init(|| {
        if crate::ShaderIr::Emit::hw_rt()
        {
            return None;
        }
        /*Enable directional screen-space reflection stand-in in RT-OFF (replaces glowing orange RT ray-miss sky bleed on indoor glass/walls with physically oriented room reflections).*/
        Some(Specular {
            share: 0.8,
            sky: 0.15,
            cap: 1.5,
        })
    })
}

pub(in crate::Graphics::Lighting::Ambient) fn opt_bool(raw: Option<&OsStr>, default_on: bool) -> bool {
    match raw.and_then(|v| v.to_str()).map(str::trim) {
        Some("1") => true,
        Some(v)
            if v.eq_ignore_ascii_case("true")
                || v.eq_ignore_ascii_case("on")
                || v.eq_ignore_ascii_case("yes") =>
        {
            true
        }
        Some("0") => false,
        Some(v)
            if v.eq_ignore_ascii_case("off")
                || v.eq_ignore_ascii_case("false")
                || v.eq_ignore_ascii_case("no") =>
        {
            false
        }
        _ => default_on,
    }
}

pub(in crate::Graphics::Lighting::Ambient) fn opt_pos_f32(raw: Option<&str>, default_val: f32, max_val: f32) -> f32 {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        None => default_val,
        Some(v) if v == "0" || v.eq_ignore_ascii_case("off") || v.eq_ignore_ascii_case("false") => {
            0.0
        }
        Some(v) => v
            .parse::<f32>()
            .ok()
            .filter(|x| x.is_finite() && *x > 0.0)
            .map_or(default_val, |x| x.min(max_val)),
    }
}

pub(crate) fn indoor_bloom_fix() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = indoor_bloom_fix_from(
            None::<OsString>.as_deref(),
            crate::ShaderIr::Emit::hw_rt(),
        );
        if on {
            tracing::info!(
                "indoor white-bloom & RT-OFF reflection/shadow fix enabled"
            );
        }
        on
    })
}

pub(in crate::Graphics::Lighting::Ambient) fn indoor_bloom_fix_from(fix: Option<&OsStr>, hw_rt: bool) -> bool {
    !hw_rt && opt_bool(fix, false)
}

pub(crate) fn rt_shadow_skip() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = rt_shadow_skip_from(
            None::<OsString>.as_deref(),
            crate::ShaderIr::Emit::hw_rt(),
        );
        if on {
            tracing::info!(
                "skipping unoccluded RT traced-shadow compute shaders while RT is off"
            );
        }
        on
    })
}

pub(in crate::Graphics::Lighting::Ambient) fn rt_shadow_skip_from(raw: Option<&OsStr>, hw_rt: bool) -> bool
{
    /*Skip the 34 hardware-RT traced-shadow compute shaders when RT is off to stop neon/wall shadow flicker.*/
    !hw_rt && opt_bool(raw, true)
}

pub(crate) fn raymiss_keep() -> bool {
    static KEEP: OnceLock<bool> = OnceLock::new();
    *KEEP.get_or_init(|| {
        raymiss_keep_from(
            None::<OsString>.as_deref(),
            crate::ShaderIr::Emit::hw_rt(),
        )
    })
}

pub(in crate::Graphics::Lighting::Ambient) fn raymiss_keep_from(raw: Option<&OsStr>, hw_rt: bool) -> bool {
    if hw_rt {
        return true;
    }
    opt_bool(raw, false)
}

pub(crate) fn fast() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = fast_from(None::<OsString>.as_deref());
        if on {
            tracing::info!("fast tiled ambient gather and point reuse enabled");
        }
        on
    })
}

pub(in crate::Graphics::Lighting::Ambient) fn fast_from(raw: Option<&OsStr>) -> bool {
    opt_bool(raw, true)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum MissSeed {
    Off,
    All,
    OpaqueOnly,
}

pub(crate) fn reflect_miss_seed() -> MissSeed {
    static MODE: OnceLock<MissSeed> = OnceLock::new();
    *MODE.get_or_init(|| {
        if crate::ShaderIr::Emit::hw_rt() {
            return MissSeed::Off;
        }
        reflect_miss_seed_for(None::<OsString>.as_deref())
    })
}

pub(in crate::Graphics::Lighting::Ambient) fn reflect_miss_seed_for(env: Option<&OsStr>) -> MissSeed {
    match env.and_then(|v| v.to_str()).map(str::trim) {
        Some("1") => MissSeed::All,
        Some(v) if v.eq_ignore_ascii_case("opaque") => MissSeed::OpaqueOnly,
        _ => MissSeed::Off,
    }
}

pub(crate) fn miss_seed_covers(mode: MissSeed, layer: u32) -> bool {
    match mode {
        MissSeed::Off => false,
        MissSeed::All => matches!(layer, MISS_OPAQUE | MISS_ALPHA),
        MissSeed::OpaqueOnly => layer == MISS_OPAQUE,
    }
}

pub(in crate::Graphics::Lighting::Ambient) fn miss_params(specular: Option<Specular>, force_zero_sky: bool) -> Option<(f32, f32, f32)> {
    let Specular { share, sky, cap } = specular?;
    Some((share, if force_zero_sky { 0.0 } else { sky }, cap))
}

pub(crate) fn guard() -> bool
{
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        /*Always guard ambient passes on GPU readiness so scene cuts never read uninitialized probe buffers.*/
        let on = opt_bool(
            None::<OsString>.as_deref(),
            true,
        );
        if on
        {
            tracing::info!("ambient lighting guarded on GPU readiness");
        }
        on
    })
}

pub(in crate::Graphics::Lighting::Ambient) fn air_room() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = opt_bool(
            None::<OsString>.as_deref(),
            indoor_bloom_fix(),
        );
        if on {
            tracing::info!("indoor near-air room cap enabled");
        }
        on
    })
}

pub(in crate::Graphics::Lighting::Ambient) fn hold() -> f32 {
    static SET: OnceLock<f32> = OnceLock::new();
    *SET.get_or_init(|| {
        let share = hold_from(
            None::<String>.as_deref(),
            indoor_bloom_fix(),
        );
        if share > 0.0 {
            tracing::info!(
                share,
                "the stand-in holds the room's light"
            );
        }
        share
    })
}

pub(in crate::Graphics::Lighting::Ambient) fn hold_from(raw: Option<&str>, _indoor_bloom_fix: bool) -> f32 {
    /*Keep 0.5 temporal room-mean hold on by default to prevent non-RT lighting flicker without enabling INDOOR_BLOOM_CAP/air_room black specks.*/
    opt_pos_f32(raw, 0.5, 0.9)
}

pub(in crate::Graphics::Lighting::Ambient) fn alpha() -> f32 {
    static SET: OnceLock<f32> = OnceLock::new();
    *SET.get_or_init(|| {
        let val = alpha_from(
            None::<String>.as_deref(),
            crate::ShaderIr::Emit::hw_rt(),
        );
        if val > 0.0 {
            tracing::info!(
                val,
                "bounding transparent/particle volume light"
            );
        }
        val
    })
}

pub(in crate::Graphics::Lighting::Ambient) fn alpha_from(raw: Option<&str>, hw_rt: bool) -> f32
{
    if hw_rt
    {
        return 0.0;
    }
    /*Sanitize translucent/alpha-tested volume froxels (CS_SpatialFilterAlpha) in RT-OFF to stop black blocks over foliage and windows.*/
    opt_pos_f32(raw, 2.0, 16.0)
}

pub(in crate::Graphics::Lighting::Ambient) fn reflect_cap() -> f32 {
    static SET: OnceLock<f32> = OnceLock::new();
    *SET.get_or_init(|| {
        reflect_cap_from(
            None::<String>.as_deref(),
            indoor_bloom_fix(),
        )
    })
}

pub(in crate::Graphics::Lighting::Ambient) fn reflect_cap_from(raw: Option<&str>, _indoor_bloom_fix: bool) -> f32
{
    /*Tighten RT-OFF reflection history cap (1.2) to reduce warm/reddish reflection tint on matte walls and floors.*/
    opt_pos_f32(raw, 1.2, 16.0)
}

pub(in crate::Graphics::Lighting::Ambient) fn most() -> f32 {
    static SET: OnceLock<f32> = OnceLock::new();
    *SET.get_or_init(|| {
        most_from(
            None::<String>.as_deref(),
            indoor_bloom_fix(),
        )
    })
}

pub(in crate::Graphics::Lighting::Ambient) fn most_from(raw: Option<&str>, indoor_bloom_fix: bool) -> f32 {
    let def = if indoor_bloom_fix { 1.5 } else { 4.0 };
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        None => def,
        Some(v) => v
            .parse::<f32>()
            .ok()
            .filter(|x| x.is_finite() && *x >= 0.0)
            .map_or(def, |x| x.min(16.0)),
    }
}

pub(in crate::Graphics::Lighting::Ambient) fn once() -> bool
{
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        /*Always exclude the stand-in's own light from keep() to prevent bright/dark feedback oscillation in non-RT.*/
        opt_bool(
            None::<OsString>.as_deref(),
            true,
        )
    })
}

pub(in crate::Graphics::Lighting::Ambient) fn air() -> f32
{
    static SET: OnceLock<f32> = OnceLock::new();
    *SET.get_or_init(|| {
        /*Cap RT-OFF volumetric inscattering blowout in foggy interiors and bright windows without darkening rooms.*/
        let def = if indoor_bloom_fix() { 1.5 } else { 1.8 };
        opt_pos_f32(
            None::<String>.as_deref(),
            def,
            16.0,
        )
    })
}
