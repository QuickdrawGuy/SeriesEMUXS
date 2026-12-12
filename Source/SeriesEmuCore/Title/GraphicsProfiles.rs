//! The three graphics profiles offered by the launcher ("Low end", "Mid end",
//! "High end"). They replace the per-title settings.ini: the values are
//! compiled in, and nothing on disk or in the environment can change them.
//!
//! Every value is one the setting accepts (see `title::settings::SETTINGS`).
//! A key that a profile does not list keeps the title's own value ("default").

use std::sync::atomic::{AtomicU8, Ordering};

/// One of the three profiles. The discriminant is the value stored in the
/// launcher config (`graphics_profile`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum GraphicsProfile
{
    LowEnd = 0,
    MidEnd = 1,
    HighEnd = 2,
}

impl GraphicsProfile
{
    /// The profile stored as `index` in the launcher config; anything unknown
    /// is High end, the default.
    pub const fn FromIndex(index: u8) -> GraphicsProfile
    {
        match index
        {
            0 => GraphicsProfile::LowEnd,
            1 => GraphicsProfile::MidEnd,
            _ => GraphicsProfile::HighEnd,
        }
    }

    /// The `(key, value)` pairs this profile sets.
    pub const fn Values(self) -> &'static [(&'static str, &'static str)]
    {
        match self
        {
            GraphicsProfile::LowEnd => LOW_END,
            GraphicsProfile::MidEnd => MID_END,
            GraphicsProfile::HighEnd => HIGH_END,
        }
    }
}

/// Values forced in every profile and re-applied on every settings read of the
/// title, so neither the title nor its own menu can change them: subsurface
/// scattering high (lower qualities leave red fringes along the water's edge),
/// ray-traced shadows of moving objects off (they cover cars and what their lights
/// fall on with square blocks) and motion blur off.
pub const HARD_OVERRIDES: &[(&str, f64)] = &[
    ("subsurface_scatter_quality", 2.0),
    ("rt_dynamic_shadows", 0.0),
    ("motion_blur", 0.0),
    ("motion_blur_limit", 0.0),
    ("motion_blur_scale", 0.0),
];

/// The hard override for `key`, if it has one.
pub fn HardOverride(key: &str) -> Option<f64>
{
    HARD_OVERRIDES.iter().find(|(name, _)| *name == key).map(|(_, value)| *value)
}

/// Test tiers. High end is the title's own picture with the hard overrides above. Mid
/// and Low end lower quality the usual way, except where a lower value is a known
/// bug: reflections stay at the title's own (lower fill ray-traced reflections with
/// coloured specks) and ray-traced local shadows stay at medium (at low, hair lit from
/// behind glows through its whole volume).

/// High end: everything at the title's own values.
const HIGH_END: &[(&str, &str)] = &[
    ("subsurface_scatter_quality", "high"),
    ("rt_dynamic_shadows", "off"),
    ("motion_blur", "off"),
    ("motion_blur_limit", "0"),
    ("motion_blur_scale", "0"),
    ("frame_rate", "uncapped"),
    ("reflex", "boost"),
];

/// Mid end: medium shadows, volumetrics, particles and ray-traced sun shadows; shorter
/// detail and grass distance; one high-detail vehicle.
const MID_END: &[(&str, &str)] = &[
    ("lod_scale", "0.5"),
    ("grass_lod", "0.5"),
    ("small_cull_threshold", "2"),
    ("vehicle_hd_count", "1"),
    ("directional_shadow_quality", "medium"),
    ("local_shadow_quality", "medium"),
    ("volumetrics_quality", "medium"),
    ("particle_quality", "medium"),
    ("rt_directional_shadows", "medium"),
    ("rt_local_shadows", "medium"),
    ("shadow_grass_shadows", "low"),
    ("shadow_particle_shadows", "off"),
    ("hair_simulation_quality", "medium"),
    ("subsurface_scatter_quality", "high"),
    ("rt_dynamic_shadows", "off"),
    ("motion_blur", "off"),
    ("motion_blur_limit", "0"),
    ("motion_blur_scale", "0"),
    ("frame_rate", "uncapped"),
    ("reflex", "boost"),
];

/// Low end: low shadows, lighting, volumetrics, particles, decals, trees and mirrors,
/// ray-traced sun shadows low, textures a level down, no ray-traced shadows of
/// distant lights, the shortest grass, the most culling, no high-detail vehicles.
/// `small_cull_threshold` was asked as 5; the setting takes
/// 0 / 0.5 / 1 / 2 / 4, so the nearest allowed value, 4, is used.
const LOW_END: &[(&str, &str)] = &[
    ("texture_detail", "1 level down"),
    ("lod_scale", "0.5"),
    ("grass_lod", "0.25"),
    ("small_cull_threshold", "4"),
    ("vehicle_hd_count", "0"),
    ("directional_shadow_quality", "low"),
    ("local_shadow_quality", "low"),
    ("lighting_quality", "low"),
    ("volumetrics_quality", "low"),
    ("particle_quality", "low"),
    ("decal_quality", "low"),
    ("tree_quality", "low"),
    ("mirror_quality", "low"),
    ("rt_directional_shadows", "low"),
    ("rt_local_shadows", "medium"),
    ("rt_lod_light_shadows", "off"),
    ("shadow_grass_shadows", "low"),
    ("shadow_particle_shadows", "off"),
    ("hair_simulation_quality", "low"),
    ("fur_display_quality", "low"),
    ("subsurface_scatter_quality", "high"),
    ("rt_dynamic_shadows", "off"),
    ("motion_blur", "off"),
    ("motion_blur_limit", "0"),
    ("motion_blur_scale", "0"),
    ("frame_rate", "uncapped"),
    ("reflex", "boost"),
];

static SELECTED: AtomicU8 = AtomicU8::new(GraphicsProfile::HighEnd as u8);

/// Chooses the profile for this run; called once at start, before the title's
/// settings are loaded.
pub fn Select(profile: GraphicsProfile)
{
    SELECTED.store(profile as u8, Ordering::Release);
}

/// The profile chosen for this run.
pub fn Selected() -> GraphicsProfile
{
    GraphicsProfile::FromIndex(SELECTED.load(Ordering::Acquire))
}
