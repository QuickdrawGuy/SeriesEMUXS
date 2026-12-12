#![allow(dead_code)]

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(u8)]
pub(crate) enum Who {
    RootSrvSized,

    RootSrv,
    RootCbv,
    RootUav,
    Vertex,
    Index,

    TableSrv,
    TableUav,
    TableCbv,
    TableOther,

    HeapViews,

    Indirect,

    CopySource,

    CopyDest,

    Fill,

    RtRange,

    RtWhole,
}


#[derive(Clone, Copy)]
pub(crate) struct Ask {

}

impl Ask {

    #[inline]
    pub(crate) fn new(who: Who, declared: Option<u64>) -> Ask {
        let _ = (who, declared);
        Ask {}
    }

    #[inline]
    pub(crate) fn sized(who: Who, bytes: u64) -> Ask {
        Ask::new(who, Some(bytes))
    }

    #[inline]
    pub(crate) fn sizeless(who: Who) -> Ask {
        Ask::new(who, None)
    }



}


