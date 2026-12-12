#[cfg(test)]
macro_rules! assert_layout {
    ($t:ty, $size:expr, { $($field:ident: $offset:expr),* $(,)? }) => {{
        assert_eq!(::core::mem::size_of::<$t>(), $size, "size of {}", stringify!($t));
        $(
            assert_eq!(
                ::core::mem::offset_of!($t, $field),
                $offset,
                "{}.{}",
                stringify!($t),
                stringify!($field)
            );
        )*
    }};
}

pub mod FirstPerson;
pub mod JoinWake;
mod Host;
pub mod MapMouse;
pub mod Modules;
pub mod MouseHook;
pub mod Profile;
pub mod RainRange;
mod Registry;
pub mod Runtime;
pub mod Settings;

pub use crate::Graphics::Bvh;
pub use crate::Graphics::CardMemory;
pub use crate::Graphics::CardZones;
pub use crate::Graphics::ConsoleModel;
pub use crate::Graphics::CopyBack;
pub use crate::Graphics::Descriptor::translate_as_host;
pub use crate::Graphics::Descriptor::view_slot_freed;
pub use crate::Graphics::Descriptor::view_slot_freeing;
pub use crate::Graphics::Dlss;
pub use crate::Graphics::DlssFrameGen;
pub use crate::Graphics::Ffx;
pub use crate::Graphics::Fsr;
pub use crate::Graphics::HeapFeed;
pub use crate::Graphics::Mips;
pub use crate::Graphics::Pager;
pub use crate::Graphics::Pieces;
pub use crate::Graphics::Reflex;
pub use crate::Graphics::RootSize;
pub use crate::Graphics::Sharpen;
pub use crate::Graphics::SlotFree;
pub use crate::Graphics::Streamed;
pub use crate::Graphics::TableFill;
pub use crate::Graphics::TextureEvents;
pub use crate::Graphics::title_wc_heap;
pub use crate::Graphics::Wcdemand;
pub use crate::Graphics::Wcheap;
pub use Host::HostPolicy;
pub use Modules::XMem::alias_pool_pages;
pub use Registry::{HleExport, HleModule, registry};

use crate::Execution::{ImportResolver, Provenance, Resolution};
use crate::Binary::ImportSymbol;

#[derive(Debug, Default)]
pub struct HleResolver {
    pub host: HostPolicy,
}

impl HleResolver {
    pub fn new(host: HostPolicy) -> Self {
        HleResolver { host }
    }

    pub fn classify(&self, dll: &str, symbol: &ImportSymbol) -> Option<Provenance> {
        match self.resolve(dll, symbol) {
            Resolution::Found { provenance, .. } => Some(provenance),
            Resolution::Missing => None,
        }
    }
}

impl ImportResolver for HleResolver {
    fn resolve(&self, dll: &str, symbol: &ImportSymbol) -> Resolution {
        if let Some(address) = Registry::lookup(dll, &symbol.to_string()) {
            return Resolution::Found {
                address,
                provenance: Provenance::Hle,
            };
        }
        match self.host.resolve(dll, symbol) {
            Some(address) => Resolution::Found {
                address,
                provenance: Provenance::Host,
            },
            None => Resolution::Missing,
        }
    }
}

pub(crate) use crate::hle_export;
