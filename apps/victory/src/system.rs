// Use SeriesEmu's migration before accepting XSEmu's selected executable.
// Creating launcher.toml first would incorrectly skip legacy save migration.
#[path = "../../../Source/SeriesEmuCore/System/AppPaths.rs"]
pub mod AppPaths;
#[path = "../../../Source/SeriesEmuCore/System/LegacyMigration.rs"]
pub mod LegacyMigration;
