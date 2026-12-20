// This file is part of Valve Oil. The analysis ports parts of chopper-autotune
// (https://github.com/anton-vinogradov/chopper-autotune, b569440cba6c5b975436d9fe27467b4ab4621a7b, v0.3.0),
// Copyright (C) Anton Vinogradov, under the MIT license (THIRD_PARTY_NOTICES.md).
// This file may be distributed under the terms of the GNU GPLv3 license.

//! `vo-services chopper-tuning start <session-dir>` and `next <session-dir> <capture>`: chopper tuning's run planning
//! and scoring for Valve Oil's Klipper module (`installer/klipper/extras/chopper_tuning.py`), which makes each run this
//! asks for and records it to a capture. `README.md` describes the files and actions.

mod engine;
mod metrics;
mod peaks;
mod plan;
mod report;
mod search;
mod session;
mod setup;
mod tmc;
mod verify;

#[cfg(test)]
mod reference;

use vo_common::paths;

use crate::phase_correction::write_atomic;
use session::Outcome;

const USAGE: &str = "usage: vo-services chopper-tuning start <session-dir> | next <session-dir> <capture>";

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
    let (dir, capture) = match args {
        [command, dir] if command == "start" => (dir, None),
        [command, dir, capture] if command == "next" => (dir, Some(capture)),
        _ => {
            eprintln!("{USAGE}");
            return 2;
        }
    };
    crate::shaketune::lower_priority();
    let dir = paths::host(dir);
    if !dir.is_dir() {
        eprintln!("The session folder {} doesn't exist.", dir.display());
        return 1;
    }
    finish(match capture {
        None => session::start(&dir),
        Some(capture) => session::next(&dir, &paths::host(capture)),
    })
}
