// This file is part of Valve Oil and a port of parts of klipper-phase-correction
// (https://github.com/tetsu97/klipper-phase-correction, f1fda5617af3b0f7cf6e26de6681c8fa03c2d6b7),
// Copyright (C) tetsu97, which follows parts of Prusa Research's Buddy firmware.
// It may be distributed under the terms of the GNU GPLv3 license.

//! `vo-services phase-correction start <session-dir>` and `next <session-dir> <capture>`: phase correction's
//! measurement planning and analysis for Valve Oil's Klipper module (`installer/klipper/extras/phase_correction.py`),
//! which makes each run this asks for and records it to a capture. `README.md` describes the files and actions.

mod calibrate;
mod lockin;
mod metrics;
mod models;
pub(crate) mod num;
mod plan;
mod profiles;
mod report;
mod session;
mod setup;
mod verify;

#[cfg(test)]
mod reference;

use std::fs;
use std::io::Write;
use std::path::Path;

use vo_common::paths;

use session::Outcome;

const USAGE: &str = "usage: vo-services phase-correction start <session-dir> | next <session-dir> <capture>";

/// Writes `text` to `path` through `.<name>.tmp`, `fsync` and a rename.
pub fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| format!("{} has no file name.", path.display()))?;
    let temporary = path.with_file_name(format!(".{name}.tmp"));
    let written = (|| {
        let mut file = fs::File::create(&temporary)?;
        file.write_all(text.as_bytes())?;
        file.write_all(b"\n")?;
        file.sync_all()?;
        fs::rename(&temporary, path)
    })();
    written.map_err(|e| {
        let _ = fs::remove_file(&temporary);
        format!("Can't write {}: {e}", path.display())
    })
}

fn finish(outcome: Outcome) -> u8 {
    match outcome {
        Outcome::Action(action) => {
            println!("{}", serde_json::to_string(&action).unwrap_or_default());
            0
        }
        Outcome::Fatal(message) => {
            eprintln!("{}", message.replace('\n', " "));
            1
        }
    }
}

pub fn main(args: &[String]) -> u8 {
    match args {
        [command, dir] if command == "start" => {
            crate::shaketune::lower_priority();
            let dir = paths::host(dir);
            if !dir.is_dir() {
                eprintln!("The session folder {} doesn't exist.", dir.display());
                return 1;
            }
            finish(session::start(&dir))
        }
        [command, dir, capture] if command == "next" => {
            crate::shaketune::lower_priority();
            let dir = paths::host(dir);
            if !dir.is_dir() {
                eprintln!("The session folder {} doesn't exist.", dir.display());
                return 1;
            }
            finish(session::next(&dir, &paths::host(capture)))
        }
        _ => {
            eprintln!("{USAGE}");
            2
        }
    }
}
