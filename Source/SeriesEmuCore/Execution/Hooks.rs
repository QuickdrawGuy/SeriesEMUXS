const BUILD_1_0_2_1: &str = "b99f876b74d4a77f";

const HEARTBEAT: usize = 0x71b6338;

pub fn watchdog_heartbeat(base: usize, hash: &blake3::Hash) -> Option<usize> {
    hash.to_hex()
        .starts_with(BUILD_1_0_2_1)
        .then_some(base + HEARTBEAT)
}
