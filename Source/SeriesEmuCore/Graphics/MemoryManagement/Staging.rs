use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

use crate::Graphics::Host::host;

const ARENA: u64 = 8 << 20;
const ARENA_PIECE_MOST: u64 = 4 << 20;
const ARENA_IDLE_US: u64 = 1_500_000;
const MIN_HOT_ARENAS: usize = 1;

pub(crate) struct Piece {
    pub(crate) buffer: ID3D12Resource,
    pub(crate) offset: u64,
    pub(crate) data: *mut u8,
    pub(crate) arena: Option<usize>,
}

struct Arena {
    buffer: ID3D12Resource,
    data: *mut u8,
    used: u64,
    waiting: u32,
    sent_in: u64,
    last_used_us: u64,
}

pub(crate) struct Staging {
    arenas: Vec<Option<Arena>>,
    live_arenas: usize,
    current: Option<usize>,
    name: &'static str,
    made: fn(bool, u64),
}

// SAFETY: arena mappings are written only by the holder of `Staging`.
unsafe impl Send for Staging {}

impl Staging {
    #[inline(always)]
    pub(crate) const fn new(name: &'static str, made: fn(bool, u64)) -> Staging {
        Staging {
            arenas: Vec::new(),
            live_arenas: 0,
            current: None,
            name,
            made,
        }
    }

    #[inline]
    fn evict_idle(&mut self, finished: u64) {
        if self.live_arenas <= MIN_HOT_ARENAS {
            return;
        }
        let now = crate::Graphics::Host::now_us();
        let current = self.current;
        for (i, slot) in self.arenas.iter_mut().enumerate() {
            if self.live_arenas <= MIN_HOT_ARENAS {
                break;
            }
            let can_evict = slot.as_ref().is_some_and(|a| {
                Some(i) != current
                    && a.waiting == 0
                    && a.sent_in <= finished
                    && now.saturating_sub(a.last_used_us) >= ARENA_IDLE_US
            });
            if can_evict && let Some(evicted) = slot.take() {
                self.live_arenas -= 1;
                crate::Graphics::Host::drop_later(evicted.buffer);
            }
        }
    }

    #[inline]
    pub(crate) fn cut(&mut self, len: u64) -> Result<Piece, Want> {
        let (name, made) = (self.name, self.made);
        let want = |own| Want {
            len,
            own,
            name,
            made,
        };
        if len > ARENA_PIECE_MOST {
            return Err(want(true));
        }
        let finished = crate::Graphics::Host::finished();
        self.evict_idle(finished);
        let piece = len.max(1).next_multiple_of(16);
        let need_new = self.current.is_none_or(|i| {
            self.arenas
                .get(i)
                .and_then(Option::as_ref)
                .is_none_or(|a| a.used + piece > ARENA)
        });
        if need_new {
            let current = self.current;
            let mut best: Option<(u64, usize)> = None;
            for (i, slot) in self.arenas.iter().enumerate() {
                if Some(i) == current {
                    continue;
                }
                let Some(a) = slot.as_ref() else { continue };
                if a.waiting == 0
                    && a.sent_in <= finished
                    && best.is_none_or(|(best_used, _)| a.last_used_us > best_used)
                {
                    best = Some((a.last_used_us, i));
                }
            }
            let Some((_, i)) = best else {
                return Err(want(false));
            };
            if let Some(a) = self.arenas[i].as_mut() {
                a.used = 0;
            }
            self.current = Some(i);
        }
        Ok(self.cut_current(piece))
    }

    pub(crate) fn cut_with(&mut self, len: u64, made: Made) -> Result<Piece, Made> {
        if made.own {
            if made.len < len {
                return Err(made);
            }
            return Ok(Piece {
                buffer: made.buffer,
                offset: 0,
                data: made.data,
                arena: None,
            });
        }
        if len > ARENA_PIECE_MOST {
            return Err(made);
        }
        let arena = Arena {
            buffer: made.buffer,
            data: made.data,
            used: 0,
            waiting: 0,
            sent_in: 0,
            last_used_us: crate::Graphics::Host::now_us(),
        };
        let idx = match self.arenas.iter().position(Option::is_none) {
            Some(i) => {
                self.arenas[i] = Some(arena);
                i
            }
            None => {
                self.arenas.push(Some(arena));
                self.arenas.len() - 1
            }
        };
        self.live_arenas += 1;
        let piece = len.max(1).next_multiple_of(16);
        let need_new = self.current.is_none_or(|i| {
            self.arenas
                .get(i)
                .and_then(Option::as_ref)
                .is_none_or(|a| a.used + piece > ARENA)
        });
        if need_new {
            self.current = Some(idx);
        }
        Ok(self.cut_current(piece))
    }

    #[inline]
    pub(crate) fn cut_from(&mut self, len: u64, made: &mut Option<Made>) -> Result<Piece, Want> {
        match made.take().map(|m| self.cut_with(len, m)) {
            Some(Ok(piece)) => Ok(piece),
            Some(Err(m)) => {
                *made = Some(m);
                self.cut(len)
            }
            None => self.cut(len),
        }
    }

    #[inline]
    fn cut_current(&mut self, piece: u64) -> Piece {
        let i = self.current.expect("an arena with room is current");
        let a = self.arenas[i].as_mut().expect("current arena is live");
        let at = a.used;
        a.used += piece;
        a.waiting += 1;
        a.last_used_us = crate::Graphics::Host::now_us();
        // SAFETY: `at` is within the `ARENA`-byte mapping.
        Piece {
            buffer: a.buffer.clone(),
            offset: at,
            data: unsafe { a.data.add(at as usize) },
            arena: Some(i),
        }
    }

    #[inline]
    pub(crate) fn taken(&mut self, arena: Option<usize>, number: u64) {
        if let Some(i) = arena
            && let Some(Some(a)) = self.arenas.get_mut(i)
        {
            a.waiting = a.waiting.saturating_sub(1);
            a.sent_in = a.sent_in.max(number);
            a.last_used_us = crate::Graphics::Host::now_us();
        }
        if self.live_arenas > MIN_HOT_ARENAS {
            self.evict_idle(crate::Graphics::Host::finished());
        }
    }
}

pub(crate) struct Want {
    len: u64,
    own: bool,
    name: &'static str,
    made: fn(bool, u64),
}

impl Want {
    pub(crate) fn make(self) -> Option<Made> {
        let host = host()?;
        let bytes = if self.own { self.len } else { ARENA };
        let (buffer, data) = host.upload_buffer(crate::Graphics::HostMemory::Pool::Upload, bytes)?;
        if !self.own {
            let name = self.name;
            crate::Graphics::Host::name(&buffer, || name.into());
        }
        (self.made)(!self.own, bytes);
        Some(Made {
            buffer,
            data,
            own: self.own,
            len: bytes,
        })
    }
}

pub(crate) struct Made {
    buffer: ID3D12Resource,
    data: *mut u8,
    own: bool,
    len: u64,
}
