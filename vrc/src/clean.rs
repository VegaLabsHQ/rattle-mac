//! `vrc clean`: removes what the store has too much of. No build does that by itself.

use std::process::ExitCode;
use std::time::Duration;
use vrc::files::cannot;
use vrc::options::{Words, home, store};
use vrc::store::clean::{Cleaned, Limits, clean};

const DAYS: &str = "--days";
const MOST: &str = "--max-gib";
const STORE: &str = "--store";
const GIB: f64 = (1u64 << 30) as f64;
const SECONDS_PER_DAY: f64 = 86400.0;

/// What the command says about itself.
pub const USAGE: &str = "\
clean   remove from the store what is old, and then the oldest of the rest until it is small enough
  --days COUNT     how long an entry stays that nobody uses
  --max-gib COUNT  how large the store may be
  --store FOLDER   the store (default: ~/.cache/vega/rattle-store)";

/// Runs the command with the arguments after its name.
pub fn run(arguments: &[String]) -> ExitCode {
    let words = Words::read(arguments, &[], &[DAYS, MOST, STORE], false);
    let request = words.and_then(|words| Ok((limits(&words)?, store(&words, &home()?))));
    let (limits, store) = match request {
        Ok(request) => request,
        Err(problem) => return crate::refuse(&format!("vrc clean: {problem}")),
    };
    let cleaned = crate::check::start(&store)
        .and_then(|run| clean(&run, limits).map_err(|error| cannot("clean", &store, error)));
    match cleaned {
        Ok(Cleaned { removed, left }) => {
            let gib = |bytes: u64| bytes as f64 / GIB;
            println!(
                "removed {} entries with {:.2} GiB, {} with {:.2} GiB are left",
                removed.entries,
                gib(removed.bytes),
                left.entries,
                gib(left.bytes)
            );
            if left.bytes > limits.bytes {
                println!(
                    "more is left than was asked for, since builds that run may use it, or since it takes hours to make it again"
                );
            }
            ExitCode::SUCCESS
        }
        Err(problem) => crate::fail(&problem.into(), false),
    }
}

fn limits(words: &Words) -> Result<Limits, String> {
    Ok(Limits {
        unused: Duration::from_secs_f64(number(words, DAYS)? * SECONDS_PER_DAY),
        bytes: (number(words, MOST)? * GIB) as u64,
    })
}

/// Reads an option that has to be there, and that is a number from 0 to a million.
fn number(words: &Words, option: &str) -> Result<f64, String> {
    let number = words.value(option).and_then(|text| text.parse().ok());
    let number = number.filter(|number| (0.0..=1e6).contains(number));
    number.ok_or_else(|| format!("`{option}` has to be there, with a number from 0 to 1000000"))
}
