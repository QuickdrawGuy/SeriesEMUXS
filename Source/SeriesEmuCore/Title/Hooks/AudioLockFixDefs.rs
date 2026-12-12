use super::*;

#[derive(Debug, Clone, Copy)]
pub struct AudioLockFix {
    pub branch_rva: usize,

    pub old: [u8; 6],

    pub new: [u8; 6],

    pub epilogue_rva: usize,

    pub epilogue_bytes: &'static [u8],
}

#[derive(Debug, Clone, Copy)]
pub struct FirstPerson {
    pub select: Function,

    pub view_state: usize,
    pub view_mode_at: usize,
}

pub fn hooks(blake3_hex: &str) -> Option<&'static Hooks> {
    HOOKS
        .iter()
        .find(|h| h.blake3.eq_ignore_ascii_case(blake3_hex))
}
