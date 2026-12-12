#[derive(Clone, Copy)]
#[allow(dead_code)]
pub(crate) enum Vm {
    Watch,

    WatchFailed,

    Protect,

    Query,

    Read,

    Write,

    Map,

    Unmap,

    Split,

    SplitFailed,

    ReadInPlace,
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) enum Phase {
    #[allow(dead_code)]
    Outside,

    Begin,

    AskOnce,

    Refresh,

    Snapshot,

    CardBefore,

    Card,

    Back,

    HeapPass,

    RelayWait,

    RelayLand,

    RefreshOne,

    RefreshSmall,

    RefreshWide,

    Steps,

    Declare,
}


#[inline]
pub(crate) fn timed<T>(f: impl FnOnce() -> T, kind: impl FnOnce(&T) -> Vm) -> T {
    {
        let _ = kind;
        f()
    }
}

#[inline]
pub(crate) fn spared() {
}






pub(crate) struct Entered();


#[inline]
pub(crate) fn enter(p: Phase) -> Entered {
    {
        let _ = p;
        Entered()
    }
}

#[inline]
pub(crate) fn set(p: Phase) {
    let _ = p;
}

impl Drop for Entered {
    fn drop(&mut self) {
    }
}

