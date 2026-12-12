use super::PadState;

const BUTTON_MASK: u16 = 0x3fff;
const LEFT_TRIGGER_BIT: u16 = 1 << 14;
const RIGHT_TRIGGER_BIT: u16 = 1 << 15;
const TRIGGER_THRESHOLD: f32 = 0.5;

/// Lifetime of an unread tap in clock microseconds.
const UNREAD_LIFETIME: u64 = 100_000;

/// Latches brief button and trigger presses between title input polls so fast taps
/// are observed once before expiring.
pub(in crate::Runtime::Modules::GameInput) struct Taps {
    previous: u16,
    pending: u16,
    next_expiry: u64,
    expires: [u64; 16],
}

impl Default for Taps {
    #[inline]
    fn default() -> Self {
        Self {
            previous: 0,
            pending: 0,
            next_expiry: u64::MAX,
            expires: [0; 16],
        }
    }
}

#[inline(always)]
fn encode_mask(pad: &PadState) -> u16 {
    ((pad.buttons as u16) & BUTTON_MASK)
        | (u16::from(pad.left_trigger > TRIGGER_THRESHOLD) << 14)
        | (u16::from(pad.right_trigger > TRIGGER_THRESHOLD) << 15)
}

impl Taps {
    #[inline]
    pub(in crate::Runtime::Modules::GameInput) fn poll(
        &mut self,
        mut keys: PadState,
        active: bool,
        now: u64,
    ) -> PadState {
        if !active {
            self.previous = 0;
            self.pending = 0;
            self.next_expiry = u64::MAX;
            return keys;
        }

        let down = encode_mask(&keys);
        let rising = down & !self.previous;
        self.previous = down;

        let mut pending = self.pending;
        if (pending | rising) == 0 {
            return keys;
        }

        // Only scan `expires` once the earliest tracked deadline is reached.
        let stale = pending & !rising;
        if stale == 0 {
            self.next_expiry = u64::MAX;
        } else if now >= self.next_expiry {
            let mut scan = stale;
            let mut earliest = u64::MAX;
            while scan != 0 {
                let idx = scan.trailing_zeros() as usize;
                let bit = 1u16 << idx;
                scan &= scan - 1;
                let exp = self.expires[idx];
                if now >= exp {
                    pending &= !bit;
                } else if exp < earliest {
                    earliest = exp;
                }
            }
            self.next_expiry = earliest;
        }

        if rising != 0 {
            let exp = now.saturating_add(UNREAD_LIFETIME);
            pending |= rising;
            if exp < self.next_expiry {
                self.next_expiry = exp;
            }
            let mut fresh = rising;
            while fresh != 0 {
                let idx = fresh.trailing_zeros() as usize;
                fresh &= fresh - 1;
                self.expires[idx] = exp;
            }
        }

        self.pending = pending;

        if pending != 0 {
            keys.buttons |= u32::from(pending & BUTTON_MASK);
            if (pending & LEFT_TRIGGER_BIT) != 0 {
                keys.left_trigger = 1.0;
            }
            if (pending & RIGHT_TRIGGER_BIT) != 0 {
                keys.right_trigger = 1.0;
            }
        }
        keys
    }

    /// Clears pending taps already observed by the title in `pad`.
    #[inline]
    pub(in crate::Runtime::Modules::GameInput) fn read(&mut self, pad: PadState) {
        if self.pending != 0 {
            self.pending &= !encode_mask(&pad);
            if self.pending == 0 {
                self.next_expiry = u64::MAX;
            }
        }
    }
}

#[cfg(test)]
mod Tests {
    use super::*;

    #[test]
    fn a_tap_between_two_reads_is_seen_once() {
        let neutral = PadState::default();
        let held = PadState {
            buttons: 0x10,
            right_trigger: 1.,
            ..neutral
        };
        let mut t = Taps::default();
        t.poll(held, true, 8_000);
        let read = t.poll(neutral, true, 24_000);
        assert_eq!(read, held);
        t.read(read);
        assert_eq!(t.poll(neutral, true, 32_000), neutral);
    }

    #[test]
    fn unread_taps_expire() {
        let mut t = Taps::default();
        let rest = PadState::default();
        t.poll(PadState { buttons: 0x10, ..rest }, true, 5);
        assert_eq!(t.poll(rest, true, 100_005), rest);
    }
}