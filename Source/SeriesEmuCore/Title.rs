pub mod GraphicsProfiles;
pub mod Hooks;
pub mod Mips;
pub mod Prompts;
pub mod Settings;
pub mod Sgd5;
pub mod SubRender;

#[derive(Debug, Clone, Copy)]
pub struct KnownBuild {
    pub label: &'static str,

    pub blake3: &'static str,

    pub key_prompts: Prompts::HookOffsets,
}

pub const KNOWN_BUILDS: &[KnownBuild] = &[KnownBuild {
    label: "Xbox Series master",
    blake3: "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93",
    key_prompts: Prompts::HookOffsets {
        movie_address_builder: Prompts::PointerOffset(0x62f_3388),
        string_assign: Prompts::CodeOffset(0xeb_ba60),
    },
}];

pub fn identify(blake3_hex: &str) -> Option<&'static KnownBuild> {
    KNOWN_BUILDS
        .iter()
        .find(|b| b.blake3.eq_ignore_ascii_case(blake3_hex))
}
