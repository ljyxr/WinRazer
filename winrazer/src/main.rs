// SPDX-License-Identifier: GPL-2.0-or-later
// WinRazer entry point: CLI diagnostics + tray daemon + smart polling daemon.

mod cli;
mod tray;

use clap::{Parser, Subcommand};

#[derive(Parser, Debug)]
#[command(name = "winrazer", version, about = "Windows Razer mouse control with game-aware smart polling")]
struct Args {
    /// Use the simulated mouse (no hardware required).
    #[arg(long, global = true)]
    simulate: bool,

    /// Increase log verbosity (repeat: -v, -vv).
    #[arg(short, long, action = clap::ArgAction::Count, global = true)]
    verbose: u8,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Run the system tray app with smart polling (default when no subcommand).
    Tray,
    /// Enumerate connected Razer HID devices.
    Discover,
    /// Diagnostic: show each HID collection's feature-report length.
    Hidprobe,
    /// Show device information, battery and current polling rate.
    Info,
    /// Read or set polling rate (Hz): 125, 500, 1000, 2000, 4000, 8000.
    Poll { hz: Option<u32> },
    /// Read or set DPI stages, e.g. `dpi 400 800 1600 3200`.
    Dpi { stages: Vec<u32> },
    /// Read battery level (percent).
    Battery,
    /// Set an RGB effect: off|static|breathing|spectrum|wave, optional hex colour.
    Rgb { effect: String, color: Option<String> },
    /// Read or set brightness (0-100).
    Brightness { percent: Option<u32> },
    /// Manage game-aware smart polling: status|on|off.
    Smartpoll { action: Option<String> },
    /// Open the config file in Notepad.
    Config,
    /// Run a full device self-test against the simulated mouse.
    Selftest,
}

fn main() {
    let args = Args::parse();
    env_logger::Builder::new()
        .filter_level(match args.verbose {
            0 => log::LevelFilter::Info,
            1 => log::LevelFilter::Debug,
            _ => log::LevelFilter::Trace,
        })
        .init();

    let command = args.command.unwrap_or(Command::Tray);
    let result = match command {
        Command::Tray => tray::run(args.simulate),
        Command::Discover => cli::discover(),
        Command::Hidprobe => cli::hidprobe(),
        Command::Info => cli::info(args.simulate),
        Command::Poll { hz } => cli::poll(args.simulate, hz),
        Command::Dpi { stages } => cli::dpi(args.simulate, stages),
        Command::Battery => cli::battery(args.simulate),
        Command::Rgb { effect, color } => cli::rgb(args.simulate, &effect, color.as_deref()),
        Command::Brightness { percent } => cli::brightness(args.simulate, percent),
        Command::Smartpoll { action } => cli::smartpoll(args.simulate, action.as_deref()),
        Command::Config => cli::open_config(),
        Command::Selftest => cli::selftest(),
    };
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
