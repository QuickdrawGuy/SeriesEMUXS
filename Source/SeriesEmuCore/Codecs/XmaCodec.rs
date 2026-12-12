mod Tables;

use std::sync::OnceLock;

use Tables::*;

#[cfg(test)]
mod Tests;

mod VlcMethods;
pub use self::VlcMethods::*;
mod RotationsMethods;
pub use self::RotationsMethods::*;
mod New;
mod Subframe;
use self::Subframe::*;
