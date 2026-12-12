
pub const ON: bool = false;

#[inline(always)]
pub fn connected() -> bool {
    {
        false
    }
}

pub fn wait_for_profiler() {
}

#[inline(always)]
pub fn fine() -> bool {
    {
        false
    }
}


pub struct Location;

#[must_use = "a zone ends when it is dropped"]
pub struct Zone {
}

impl Zone {
    #[inline(always)]
    pub fn off() -> Zone {
        Zone {
        }
    }

    #[inline(always)]
    pub fn at(location: &'static Location) -> Zone {
        let _ = location;
        Zone::off()
    }

    #[inline(always)]
    pub fn named(name: &str) -> Zone {
        let _ = name;
        Zone::off()
    }

    #[inline(always)]
    pub fn fine_at(location: &'static Location) -> Zone {
        if fine() {
            Zone::at(location)
        } else {
            Zone::off()
        }
    }

    #[inline(always)]
    pub fn on(&self) -> bool {
        {
            false
        }
    }

    #[inline(always)]
    pub fn text(&self, text: std::fmt::Arguments<'_>) {
        let _ = text;
    }

    #[inline(always)]
    pub fn value(&self, value: u64) {
        let _ = value;
    }
}





#[doc(hidden)]
#[inline(always)]
pub fn __unused(_: std::fmt::Arguments<'_>) {}


#[macro_export]
macro_rules! location {
    ($name:literal) => {
        &$crate::Profiling::Location
    };
}


#[macro_export]
macro_rules! zone {
    ($name:literal) => {
        $crate::Profiling::Zone::off()
    };
    ($name:literal, $($text:tt)+) => {{
        if false {
            $crate::Profiling::__unused(format_args!($($text)+));
        }
        $crate::Profiling::Zone::off()
    }};
}


#[macro_export]
macro_rules! zone_fine {
    ($($any:tt)+) => {
        $crate::Profiling::zone!($($any)+)
    };
}

#[inline(always)]
pub fn frame_mark() {
}


#[macro_export]
macro_rules! frame_mark_named {
    ($name:literal) => {};
}


#[macro_export]
macro_rules! plot {
    ($name:literal, $value:expr) => {
        if false {
            let _ = $value;
        }
    };
}


#[macro_export]
macro_rules! message {
    ($($text:tt)+) => {
        if false {
            $crate::Profiling::__unused(format_args!($($text)+));
        }
    };
}


#[inline(always)]
pub fn thread_name(name: &str) {
    let _ = name;
}

#[inline(always)]
pub fn title_thread_name(name: &str) {
    let _ = name;
}


pub struct CardRow {
}

impl CardRow {
    pub fn new(name: &str, now: i64, tick_ns: f32) -> Option<CardRow> {
        {
            let _ = (name, now, tick_ns);
            None
        }
    }

    #[inline(always)]
    pub fn sync(&self, now: i64) {
        let _ = now;
    }


    #[inline(always)]
    pub fn begin(&self, name: &str, at: i64) {
        let _ = (name, at);
    }

    #[inline(always)]
    pub fn end(&self, at: i64) {
        let _ = at;
    }
}

#[allow(unused_imports)]
pub use crate::{frame_mark_named, location, message, plot, zone, zone_fine};
