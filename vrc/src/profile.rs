//! How programs are optimized. The flags are in `config/profile.json`, which this program has in it.

use crate::json::{self, Value};
use translate::Sanitizer;

const PROFILE: &str = include_str!("../config/profile.json");

/// What a program is built for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// To try it after an edit
    Dev,
    /// To give it to others
    Release,
}

impl Level {
    /// The name of the level, which is also that of the folder for its programs.
    pub fn name(self) -> &'static str {
        match self {
            Level::Dev => "dev",
            Level::Release => "release",
        }
    }
}

/// The flags of clang for a level.
pub struct Profile {
    /// Those that a module is compiled with
    pub compile: Vec<String>,
    /// Those that a program is linked with
    pub link: Vec<String>,
}

impl Profile {
    /// The flags for a level, and for what the program checks while it runs.
    pub fn of(level: Level, sanitizer: Option<Sanitizer>) -> Self {
        let profile = json::parse(PROFILE).expect("a test reads the profile");
        let flags = |use_name: &str| {
            let parts = ["all", level.name()].into_iter();
            parts
                .chain(sanitizer.map(Sanitizer::name))
                .flat_map(|part| texts(&profile, part, use_name))
                .collect()
        };
        Profile {
            compile: flags("compile"),
            link: flags("link"),
        }
    }
}

fn texts(profile: &Value, part: &str, use_name: &str) -> Vec<String> {
    let text = |value: &Value| match value {
        Value::Text(text) => text.clone(),
        other => panic!("profile.json has {other} where a flag has to be"),
    };
    match profile.get(part).and_then(|part| part.get(use_name)) {
        Some(Value::List(flags)) => flags.iter().map(text).collect(),
        _ => panic!("profile.json has no list `{use_name}` in `{part}`"),
    }
}
