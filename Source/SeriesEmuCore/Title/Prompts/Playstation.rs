use std::collections::HashMap;
use std::f64::consts::{FRAC_1_SQRT_2, TAU};

use crate::System::Pad::PadControl;
use crate::Codecs::Gfx::{self, Contour, Edge, Movie, Point, ShapeBody};

use super::{CELL_TWIPS, EmPoint, Glyph, Icons, Refusal, controls, read_icons};

#[cfg(test)]
mod Tests;

mod SymbolOps;
use self::SymbolOps::*;
mod Redrawn;
pub(crate) use self::Redrawn::*;
