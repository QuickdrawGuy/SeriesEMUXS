#[derive(Clone, Copy)]
pub(super) enum Phase {
    Read,
    Inflate,

    Unpack,

    Write,

    Store,
}

#[derive(Clone, Copy)]
pub(super) enum Served {
    Plain,

    Decoded,

    Stored,
    Failed,
}


pub(super) use Off::*;

mod Off {
    use super::{Phase, Served};

    #[derive(Clone, Copy)]
    pub(crate) struct Stamp;

    impl Stamp {
        pub(crate) fn now() -> Stamp {
            Stamp
        }
    }

    pub(crate) fn timed<T>(_: Phase, f: impl FnOnce() -> T) -> T {
        f()
    }
    pub(crate) fn started(_: Stamp) {}
    pub(crate) fn finished(_: &super::super::Request, _: Served) {}
    pub(crate) fn status_written(_: Stamp) {}
    pub(crate) fn depth(_: usize) {}
    pub(crate) fn refused() {}
}

