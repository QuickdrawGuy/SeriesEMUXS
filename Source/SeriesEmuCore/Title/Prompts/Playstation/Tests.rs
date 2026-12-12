use crate::System::Pad::PadControl;
use crate::Codecs::Gfx::{self, Contour, Edge, Movie, Point, ShapeLook};

use super::super::Fixtures::{icon_movie, known_icons};
use super::super::{Glyph, ICONS, Refusal, controls};
use super::{
    Redraw, Symbol, Twips, arrow, inset, options, playstation, polygon, redraw, ring, rounded,
    rounded_box, symbol, tag_fill, touchpad, triangle_corners, turning,
};

mod EveryIconBecomesASymbolALabelOrKeepsItsPicture;
use self::EveryIconBecomesASymbolALabelOrKeepsItsPicture::*;
mod EveryDrawnOutlineIsClosedAndStaysInTheCell;
