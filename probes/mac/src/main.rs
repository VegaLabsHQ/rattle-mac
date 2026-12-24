//! Uses what a game needs of macOS, with no Objective-C and no Rust crate in between: a window, Metal, sound, callbacks and generated code.
//! `rustc` and `vrc` compile the same source. `run.ts` says what each command has to do.
//! usage: mac_probe values
//!        mac_probe window STEP=SECONDS...
//!        mac_probe sound SECONDS
//!        mac_probe crash panic|overflow|read
//!        mac_probe misuse thread|metal

mod crash;
mod frames;
mod objc;
mod sound;
mod steps;
mod system;
mod values;
mod window;

use std::process::ExitCode;

const USAGE: &str = "usage: mac_probe values | window STEP=SECONDS... | sound SECONDS | crash panic|overflow|read | misuse thread|metal";

/// The seconds that an argument asks for.
fn seconds(argument: Option<&String>) -> u64 {
    argument
        .and_then(|text| text.parse().ok())
        .expect("a number of seconds")
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let is_good = match arguments.first().map_or("", String::as_str) {
        "values" => values::print(),
        "window" => window::run(steps::read_plan(&arguments[1..]).expect("steps like idle=60")),
        "sound" => sound::play(seconds(arguments.get(1))),
        "crash" => crash::fail(arguments.get(1).map_or("", String::as_str)),
        "misuse" => window::misuse(arguments.get(1).map_or("", String::as_str)),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    if is_good {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
