//! What is wrong with a program, for a person or for another program.

use crate::json::Value;
use std::fmt;

/// Something that is wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// Where it is, unless it is in no source
    pub place: Option<Place>,
    /// What it is. The first line says it, and more may explain it.
    pub message: String,
}

/// A place in a source, as the compiler writes it. Lines and columns count from 1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// The path from the manifest's folder
    pub file: String,
    /// The line
    pub line: u32,
    /// The column
    pub column: u32,
}

/// What is wrong with a crate, or with the whole program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    /// The name of the crate, unless it is about more than one
    pub crate_name: Option<String>,
    /// What to show to a person, which is what the compiler wrote
    pub text: String,
    /// The same, one by one
    pub problems: Vec<Problem>,
    /// How many more the compiler has found. It only writes the first 100 (`MAX_PRINTED_ERRORS` in `compiler/limits/src/lib.rt`).
    pub not_shown: usize,
}

/// Which part of an error the next line can belong to.
#[derive(PartialEq, Eq)]
enum Part {
    /// None, since a blank line has ended the last one
    Nothing,
    Message,
    /// The sources that it is about, and notes between them
    Excerpt,
}

impl Report {
    /// Something that is in no source.
    pub fn plain(crate_name: Option<&str>, message: String) -> Self {
        Report {
            crate_name: crate_name.map(str::to_string),
            text: format!("error: {message}"),
            problems: vec![Problem {
                place: None,
                message,
            }],
            not_shown: 0,
        }
    }

    /// Reads what the compiler wrote about a crate. `errors` and `excerpt` in `compiler/cli/src/render.rt` write it.
    pub fn read(crate_name: &str, text: &str) -> Self {
        let (mut problems, mut found): (Vec<Problem>, _) = (Vec::new(), None);
        let mut part = Part::Nothing;
        for line in text.lines() {
            if let Some(message) = line.strip_prefix("error: ") {
                problems.push(new_problem(message));
                part = Part::Message;
            } else if line.is_empty() {
                part = Part::Nothing;
            } else if part == Part::Nothing && count_in(line).is_some() {
                found = count_in(line);
            } else if part == Part::Nothing {
                // Whatever else it writes, such as why it ended itself.
                problems.push(new_problem(line));
                part = Part::Message;
            } else if let Some(problem) = problems.last_mut() {
                match place_in(line) {
                    Some(place) if part == Part::Message => {
                        problem.place = Some(place);
                        part = Part::Excerpt;
                    }
                    _ if part == Part::Message || line.starts_with("note: ") => {
                        problem.message.push('\n');
                        problem.message.push_str(line);
                    }
                    _ => {}
                }
            }
        }
        Report {
            crate_name: Some(crate_name.to_string()),
            text: text.trim_end().to_string(),
            not_shown: found.map_or(0, |found| found.saturating_sub(problems.len())),
            problems,
        }
    }

    /// A line of JSON for each problem. If the compiler has found more, the last line says how many.
    pub fn json_lines(&self) -> Vec<String> {
        let text = |text: &str| Value::Text(text.to_string());
        let number = |number: u32| Value::Number(f64::from(number));
        let crate_name = || self.crate_name.as_deref().map_or(Value::Null, text);
        let line = |problem: &Problem| {
            let place = problem.place.as_ref();
            object(vec![
                ("file", place.map_or(Value::Null, |it| text(&it.file))),
                ("line", place.map_or(Value::Null, |it| number(it.line))),
                ("column", place.map_or(Value::Null, |it| number(it.column))),
                ("message", text(&problem.message)),
                ("crate", crate_name()),
            ])
        };
        let mut lines: Vec<String> = self.problems.iter().map(line).collect();
        if self.not_shown > 0 {
            let count = Value::Number(self.not_shown as f64);
            lines.push(object(vec![("crate", crate_name()), ("notShown", count)]));
        }
        lines
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

fn object(fields: Vec<(&str, Value)>) -> String {
    let fields = fields.into_iter();
    Value::Object(
        fields
            .map(|(name, value)| (name.to_string(), value))
            .collect(),
    )
    .to_string()
}

fn new_problem(message: &str) -> Problem {
    Problem {
        place: None,
        message: message.to_string(),
    }
}

/// How many errors the last line of the compiler's report says that there are.
fn count_in(line: &str) -> Option<usize> {
    let count = line.strip_prefix("found ")?;
    count
        .strip_suffix(" errors")
        .or(count.strip_suffix(" error"))?
        .parse()
        .ok()
}

/// The place in a line like `  --> src/main.rs:3:21`.
fn place_in(line: &str) -> Option<Place> {
    let mut parts = line.trim_start().strip_prefix("--> ")?.rsplitn(3, ':');
    let (column, line) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
    let file = parts.next()?.to_string();
    Some(Place { file, line, column })
}
