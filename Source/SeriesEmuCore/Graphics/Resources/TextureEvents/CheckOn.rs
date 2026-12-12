use super::*;

pub(in crate::Graphics::Resources::TextureEvents) const fn check_on() -> bool {
    false
}

pub(in crate::Graphics::Resources::TextureEvents) static FRAME: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];

#[inline]
pub(in crate::Graphics::Resources::TextureEvents) fn add(i: usize, n: u64) {
    let _ = (i, n, &FRAME);
}

pub(crate) fn nulled() {
    add(NULLED, 1);
}
