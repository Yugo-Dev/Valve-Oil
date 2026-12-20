//! `vo-services`: Valve Oil's background services, one subcommand each. Each runs as its own systemd unit.
//!
//! - `vo-services qidi-block [clear]`: keeps the printer from reaching QIDI (vo-qidi-block.service).
//! - `vo-services remote-screen`: serves the touchscreen to the Printer screen card (vo-remote-screen.service).
//! - `vo-services qidi-agent`: does QIDI's touchscreen app's duties besides drawing the screen (vo-qidi-agent.service).
//! - `vo-services addons`: lists, installs, and removes Valve Oil's add-ons for Valve Oil UI (vo-addons.service).
//! - `vo-services filaments`: serves and edits Valve Oil's filament library (vo-filaments.service).
//! - `vo-services ssh-console`: the SSH console's shells for Valve Oil UI (vo-ssh-console.service, socket-activated).
//! - `vo-services status`: Valve Oil's status, updates, and settings for Valve Oil UI and Fluidd (vo-status.service).
//! - `vo-services shaketune analyze <capture> <result>`: analyzes a Shake&Tune recording for Valve Oil's Klipper module.
//! - `vo-services phase-correction start|next ...`: plans and analyzes phase correction runs for Valve Oil's Klipper module.
//! - `vo-services chopper-tuning start|next ...`: plans and scores chopper tuning runs for Valve Oil's Klipper module.
//! - `vo-services screen`: the VO screen, Valve Oil's touchscreen app (vo-screen.service), in `crates/vo-screen`.
//! - `vo-services --version`: the version and the package marker the installer recognizes this program by.

mod addons;
mod chopper_tuning;
mod filaments;
mod phase_correction;
mod qidi_agent;
mod qidi_block;
mod remote_screen;
mod shaketune;
mod ssh_console;
mod status;

use std::process::ExitCode;

/// What the installer looks for to know a file at the program's path is this package's build.
pub const MARKER: &str = "vo:services-program";
const VERSION: &str = env!("CARGO_PKG_VERSION");
const USAGE: &str =
    "usage: vo-services <qidi-block [clear] | remote-screen | qidi-agent | addons | filaments | ssh-console | status | shaketune analyze <capture> <result> | phase-correction start|next ... | chopper-tuning start|next ... | screen | --version>";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(String::as_str) {
        Some("--version") if args.len() == 1 => {
            println!("vo-services {VERSION} {MARKER}");
            0
        }
        Some("qidi-block") => qidi_block::main(&args[1..]),
        Some("remote-screen") => remote_screen::main(&args[1..]),
        Some("qidi-agent") => qidi_agent::main(&args[1..]),
        Some("addons") => addons::main(&args[1..]),
        Some("filaments") => filaments::main(&args[1..]),
        Some("ssh-console") => ssh_console::main(&args[1..]),
        Some("status") => status::main(&args[1..]),
        Some("shaketune") => shaketune::main(&args[1..]),
        Some("phase-correction") => phase_correction::main(&args[1..]),
        Some("chopper-tuning") => chopper_tuning::main(&args[1..]),
        Some("screen") => return vo_screen::run(&args[1..]),
        _ => {
            eprintln!("{USAGE}");
            2
        }
    };
    ExitCode::from(code)
}
