#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]
//! Expose the original pure codecs without modifying or replacing them.
#[path = "../../../Source/SeriesEmuCore/Codecs"]
pub mod Codecs {
    pub mod BcPack;
    pub mod Gfx;
    pub mod Texture;
    pub mod XmaCodec;
}
pub use Codecs::{BcPack as bcpack, Gfx as gfx, Texture as texture, XmaCodec as xma};
