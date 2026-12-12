use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use eframe::egui::{self, Color32, CornerRadius, FontId, Margin, RichText, Stroke, Vec2};
use serde::{Deserialize, Serialize};

mod LaunchChoices;
pub(crate) use self::LaunchChoices::*;
mod DrawPrewarmModal;
use self::DrawPrewarmModal::*;
mod LauncherAppMethods;
mod LauncherAppTraits;
pub use self::LauncherAppTraits::*;
