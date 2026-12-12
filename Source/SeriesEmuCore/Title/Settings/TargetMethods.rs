pub const BLOCK_SIZE: usize = 0x6F8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Bool,
    U32,
    I32,
    F32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Field { at: usize, kind: Kind },

    UpscalerScale,

    Reflex,

    Upscaler,

    Sharpening,

    Exposure,

    FrameGeneration,

    FrameGenerator,

    TextureDetail,

    NvapiCvv,

    FirstPerson,

    Language,

    OutputSize { width_at: usize, height_at: usize },
}

impl Target {
    pub const fn layer_default(self) -> Option<&'static str> {
        match self {
            Target::Field { .. } | Target::OutputSize { .. } => None,
            Target::Upscaler => Some("DLSS where the card has it, else FSR"),
            Target::UpscalerScale => Some("performance"),
            Target::Sharpening => Some("off"),
            Target::Exposure => Some("0.0 EV"),
            Target::Reflex => Some("on"),
            Target::FrameGeneration => Some("off"),
            Target::FrameGenerator => Some("DLSS where the card has it, else FSR"),
            Target::TextureDetail => Some("full"),
            Target::NvapiCvv => Some("off"),
            Target::Language => Some("auto"),
            Target::FirstPerson => Some("off"),
        }
    }

    pub const fn in_block(self) -> bool {
        match self {
            Target::Field { .. } | Target::OutputSize { .. } => true,
            Target::UpscalerScale
            | Target::Reflex
            | Target::Upscaler
            | Target::Sharpening
            | Target::Exposure
            | Target::FrameGeneration
            | Target::FrameGenerator
            | Target::TextureDetail
            | Target::NvapiCvv
            | Target::FirstPerson
            | Target::Language => false,
        }
    }
}

pub const fn size(width: u32, height: u32) -> f64 {
    (width as u64 * 65536 + height as u64) as f64
}

pub fn size_of(v: f64) -> (u32, u32) {
    let n = v as u64;
    ((n >> 16) as u32, (n & 0xFFFF) as u32)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    Now,

    Reset,

    Start(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Picture,

    Untested,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Choice {
    pub text: &'static str,
    pub value: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct Setting {
    pub key: &'static str,
    pub page: Page,
    pub label: &'static str,

    pub about: &'static str,
    pub target: Target,
    pub choices: &'static [Choice],
    pub when: When,

    pub env: Option<crate::System::LaunchOptions::LaunchOption>,
}

pub(in crate::Title::Settings) const fn c(text: &'static str, value: f64) -> Choice {
    Choice { text, value }
}

pub(in crate::Title::Settings) const SWITCH: &[Choice] = &[c("off", 0.0), c("on", 1.0)];

pub(in crate::Title::Settings) const QUALITY: &[Choice] = &[
    c("low", 0.0),
    c("medium", 1.0),
    c("high", 2.0),
    c("ultra", 3.0),
];

pub(in crate::Title::Settings) const fn field(at: usize, kind: Kind) -> Target {
    Target::Field { at, kind }
}

pub(in crate::Title::Settings) const fn untested(
    key: &'static str,
    label: &'static str,
    about: &'static str,
    at: usize,
    kind: Kind,
    choices: &'static [Choice],
    when: When,
) -> Setting {
    Setting {
        key,
        page: Page::Untested,
        label,
        about,
        target: field(at, kind),
        choices,
        when,
        env: None,
    }
}
