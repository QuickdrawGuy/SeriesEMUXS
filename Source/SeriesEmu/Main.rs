#![cfg_attr(windows, windows_subsystem = "windows")]
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

mod Dx12Abi;
mod CopyBack;
mod HeapEvents;
mod Patches;
#[cfg(windows)]
mod Icons;
#[cfg(windows)]
mod Launcher;
#[cfg(windows)]
mod NvDrs;
mod Mips;
mod Pieces;
mod Warmup;
mod Session;
mod Workers;

use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand, ValueEnum};

#[derive(Parser)]
#[command(name = "SeriesEmu", version = "1.0.0")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Unimplemented {
    Trap,
    Zero,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Console {
    SeriesX,
    SeriesS,
}

#[derive(Subcommand)]
enum Command {
    Play {
        exe: PathBuf,
        #[arg(long, value_enum)]
        console: Option<Console>,
        #[arg(long)]
        series_s: bool,
        #[arg(long)]
        stream_budget: Option<u64>,
        #[arg(long)]
        card_budget: Option<u64>,
        #[arg(long)]
        debug_mode: bool,
        #[arg(long)]
        gpu_validation: bool,
        #[arg(last = true)]
        title_args: Vec<String>,
    },

    Preload {
        #[arg(long)]
        jobs: Option<usize>,
        #[arg(long)]
        again: bool,
        #[arg(long)]
        used: bool,
        #[arg(long)]
        all: bool,
        #[arg(long)]
        hw_rt: bool,
    },
}

fn main() -> Result<()> {
    #[cfg(windows)]
    if std::env::args().nth(1).as_deref() == Some("--fix-nv-profile") {
        let game_exe = std::env::args().nth(2).unwrap_or_default();
        NvDrs::ensure_shader_heap_elevated(&game_exe);
        return Ok(());
    }

    // First start after the rename: copy saves and config from the old
    // folder. A failed copy stops here rather than starting with empty saves.
    if let Err(error) = SeriesEmuCore::System::LegacyMigration::Run() {
        let text = format!("SeriesEmu could not copy your saves and settings to the new folder:\n\n{error:#}");
        #[cfg(windows)]
        let _ = rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("SeriesEmu")
            .set_description(text.as_str())
            .set_buttons(rfd::MessageButtons::Ok)
            .show();
        anyhow::bail!(text);
    }

    #[cfg(windows)]
    if std::env::args_os().len() == 1 {
        Launcher::show();
        return Ok(());
    }

    // Shader replacements travel inside the binary: no folder and no cache file
    // beside it are needed for them to be used.
    SeriesEmuCore::Runtime::Modules::D3D12x::ShaderReplace::embed(include_bytes!("ShaderBundle.bin"));

    let cli = Cli::parse();

    // The launcher config is the only thing a user changes; read it here.
    #[cfg(windows)]
    let launcherConfig = Launcher::ApplyLauncherConfig();
    SeriesEmuCore::Profiling::thread_name("SeriesEmuMain");

    let result = match cli.command {
        Command::Play {
            exe,
            console,
            series_s,
            stream_budget,
            card_budget,
            debug_mode,
            gpu_validation,
            title_args,
        } => {
            if debug_mode {
                SeriesEmuCore::System::LaunchOptions::Set(
                    SeriesEmuCore::System::LaunchOptions::LaunchOption::DebugMode,
                    "1",
                );
            }
            if gpu_validation {
                SeriesEmuCore::System::LaunchOptions::Set(
                    SeriesEmuCore::System::LaunchOptions::LaunchOption::DebugMode,
                    "1",
                );
                SeriesEmuCore::System::LaunchOptions::Set(
                    SeriesEmuCore::System::LaunchOptions::LaunchOption::GpuBasedValidation,
                    "1",
                );
            }
            SeriesEmuCore::System::DebugMode::init();
            // The game process runs at high priority.
            #[cfg(windows)]
            {
                // SAFETY: raising our own process priority class on Windows.
                unsafe {
                    use windows_sys::Win32::System::Threading::{
                        GetCurrentProcess, HIGH_PRIORITY_CLASS, SetPriorityClass,
                    };
                    let _ = SetPriorityClass(GetCurrentProcess(), HIGH_PRIORITY_CLASS);
                }
            }
            #[cfg(windows)]
            let fromLauncher = if launcherConfig.IsSeriesX() { Console::SeriesX } else { Console::SeriesS };
            #[cfg(not(windows))]
            let fromLauncher = Console::SeriesX;
            let console = if series_s { Console::SeriesS } else { console.unwrap_or(fromLauncher) };
            // Stream budget 2816 MB: trims distant off-screen city blocks while
            // rooms and characters stay full-poly.
            let stream_budget = stream_budget.or(Some(2816));
            Session::run(
                &exe,
                Unimplemented::Trap,
                false,
                true,
                console,
                stream_budget,
                card_budget,
                None,
                &title_args,
            )
        }
        Command::Preload {
            jobs,
            again,
            used,
            all,
            hw_rt,
        } => Warmup::run(jobs, again, used, all, hw_rt),
    };

    SeriesEmuCore::System::DebugMode::shutdown();
    result
}
