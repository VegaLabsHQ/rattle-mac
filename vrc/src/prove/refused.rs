//! Says more of a function that a verdict refuses than the compiler does.
//!
//! A verdict reads theorems and no sources, so the compiler gives only the name of the function. This looks for where the sources
//! have it, and says what to do about an import that isn't among the axioms.

use crate::prove::inputs::source_files;
use std::fs;
use std::path::{Path, PathBuf};
use vrc::files::{cannot, if_there};
use vrc::manifest::Crate;
use vrc::report::{Place, Report};

/// What stands before and after the name of a function that is refused, in the first line of an error. `sources.rt` and `axioms.rt`
/// in `compiler/cli/rattle/src` write them.
const NOT_LISTED: [(&str, &str); 2] = [
    (
        "the program takes the contract of `",
        "` as an axiom, and no `--axiom` allows that",
    ),
    (
        "the program needs `",
        "`, which is foreign or which its crate's theorem leaves out",
    ),
];
const IMPOSSIBLE: (&str, &str) = (
    "a proved program with foreign code can't have `",
    "`, since ",
);

/// The reason that only an `extern "C" fn` with a body has.
const CALLED_BY_C: &str = "foreign code may call it";

/// The sources in which the functions are.
pub struct Sources<'a> {
    pub folder: &'a Path,
    pub crates: &'a [Crate],
    /// What is written meanwhile, which is no source
    pub outputs: &'a [PathBuf],
}

/// A token that may name a function, by where it is in a text.
struct Found {
    offset: usize,
    /// Whether it is after `extern "C" fn`, and not only after `fn`
    is_for_c: bool,
}

impl Sources<'_> {
    /// Adds to each error of a verdict what is known of the function that it is about.
    pub fn explain(&self, report: Report) -> Result<Report, String> {
        let Some(name) = report.crate_name.clone() else {
            return Ok(report);
        };
        let mut text = String::new();
        let mut rest = report.text.as_str();
        while !rest.is_empty() {
            // Another error ends one, or a blank line. The compiler doesn't put that between all of them.
            let ends = ["\nerror: ", "\n\n"].map(|end| rest.find(end));
            let end = ends.into_iter().flatten().min().unwrap_or(rest.len());
            text += &rest[..end];
            if let Some(message) = rest[..end].strip_prefix("error: ") {
                text += &self.more_of(message)?;
            }
            let next = rest[end..].trim_start_matches('\n');
            text += &rest[end..rest.len() - next.len()];
            rest = next;
        }
        Ok(Report::read(&name, &text))
    }

    fn more_of(&self, message: &str) -> Result<String, String> {
        let after = |(before, after): (&str, &str)| {
            let (function, rest) = message.strip_prefix(before)?.split_once(after)?;
            Some((function.to_string(), rest.to_string()))
        };
        let (function, is_for_c, note) = if let Some((function, reason)) = after(IMPOSSIBLE) {
            (function, reason.starts_with(CALLED_BY_C), String::new())
        } else if let Some((function, _)) = NOT_LISTED.into_iter().find_map(after) {
            let note = format!(
                "\nnote: if it is foreign and its contract is true, add `{function}` to `axioms` in the manifest. Nothing checks such a contract"
            );
            (function, false, note)
        } else {
            return Ok(String::new());
        };
        let mut more = String::new();
        for (number, place) in self.places_of(&function, is_for_c)?.iter().enumerate() {
            let Place { file, line, column } = place;
            // The compiler writes the first place of an error so, and others as notes.
            let lead = if number == 0 { "  -->" } else { "note: or at" };
            more += &format!("\n{lead} {file}:{line}:{column}");
        }
        Ok(more + &note)
    }

    /// Where the crate of a function has some with its name. There is none if a macro makes the name, and there may be more in
    /// other modules, since this doesn't know which file has which module.
    fn places_of(&self, path: &str, is_for_c: bool) -> Result<Vec<Place>, String> {
        let mut places = Vec::new();
        let Some((name, function)) = path
            .split_once("::")
            .and_then(|(name, rest)| Some((name, rest.rsplit("::").next()?)))
        else {
            return Ok(places);
        };
        let Some(own) = self.crates.iter().find(|own| own.name == name) else {
            return Ok(places);
        };
        for file in source_files(self.folder, &own.root, self.outputs)? {
            let full = self.folder.join(&file);
            let bytes = if_there(fs::read(&full));
            let bytes = bytes.map_err(|error| cannot("read", &full, error))?;
            // A file that is no text is no module, and the compiler has not read it.
            let text = String::from_utf8(bytes.unwrap_or_default()).unwrap_or_default();
            for Found { offset, .. } in functions(&text, function)
                .into_iter()
                .filter(|found| found.is_for_c || !is_for_c)
            {
                let before = &text[..offset];
                let line = before.rfind('\n').map_or(0, |end| end + 1);
                places.push(Place {
                    file: file.clone(),
                    line: 1 + before.matches('\n').count() as u32,
                    column: 1 + before[line..].chars().count() as u32,
                });
            }
        }
        Ok(places)
    }
}

/// Finds the functions with this name in a source.
fn functions(text: &str, name: &str) -> Vec<Found> {
    let (mut found, mut last, mut offset) = (Vec::new(), ["", "", ""], 0);
    while offset < text.len() {
        let rest = &text[offset..];
        let (length, is_blank) = token(rest);
        let own = &rest[..length];
        if !is_blank {
            if own == name && last[2] == "fn" {
                found.push(Found {
                    offset,
                    is_for_c: last[1] == "extern" || last[..2] == ["extern", "\"C\""],
                });
            }
            last = [last[1], last[2], own];
        }
        offset += length;
    }
    found
}

/// The length of the token or the comment that a text starts with, and whether it is a comment or a space. A text that no
/// compiler would take gives tokens too.
fn token(text: &str) -> (usize, bool) {
    let is_word = |it: char| it.is_alphanumeric() || it == '_';
    let end = |found: Option<usize>| found.unwrap_or(text.len());
    let first = text.chars().next().unwrap_or(' ');
    if first.is_whitespace() {
        (end(text.find(|it: char| !it.is_whitespace())), true)
    } else if text.starts_with("//") {
        (end(text.find('\n')), true)
    } else if text.starts_with("/*") {
        (comment(text), true)
    } else if first == '"' {
        (quoted(text, '"'), false)
    } else if is_word(first) {
        let word = end(text.find(|it| !is_word(it)));
        let rest = &text[word..];
        let hashes = rest.len() - rest.trim_start_matches('#').len();
        if text[..word].ends_with('r') && word < 3 && rest[hashes..].starts_with('"') {
            // Only the same number of signs ends such a string.
            let start = word + hashes + 1;
            let last = format!("\"{}", "#".repeat(hashes));
            let length = text[start..].find(&last).map(|at| start + at + last.len());
            (end(length), false)
        } else {
            (word, false)
        }
    } else if first == '\'' {
        let mut after = text[1..].chars();
        // What isn't a character is a lifetime.
        match (after.next(), after.next()) {
            (Some('\\'), _) | (Some(_), Some('\'')) => (quoted(text, '\''), false),
            _ => (1, false),
        }
    } else {
        (first.len_utf8(), false)
    }
}

/// The length of a comment, in which there may be others.
fn comment(text: &str) -> usize {
    let (mut depth, mut offset) = (0, 0);
    while offset < text.len() {
        let rest = &text[offset..];
        let length = if rest.starts_with("/*") {
            depth += 1;
            2
        } else if rest.starts_with("*/") {
            depth -= 1;
            2
        } else {
            rest.chars().next().map_or(1, char::len_utf8)
        };
        offset += length;
        if depth == 0 {
            break;
        }
    }
    offset
}

/// The length of a string or a character, whose first and last sign is this one.
fn quoted(text: &str, sign: char) -> usize {
    let mut is_escaped = false;
    for (offset, it) in text.char_indices().skip(1) {
        if it == sign && !is_escaped {
            return offset + 1;
        }
        is_escaped = it == '\\' && !is_escaped;
    }
    text.len()
}

#[cfg(test)]
mod tests {
    use super::functions;

    /// The lines with a function of this name, and whether each is one for C.
    fn lines(text: &str) -> Vec<(usize, bool)> {
        let found = functions(text, "f").into_iter();
        found
            .map(|it| (text[..it.offset].matches('\n').count() + 1, it.is_for_c))
            .collect()
    }

    #[test]
    fn prove_finds_a_function_only_where_the_source_has_one() {
        let source = r####"// fn f() {}
/* fn f() /* fn f() */ fn f() */
const A: &str = "\" fn f() {}";
const B: &str = r#"" fn f() {}"#;
const C: &[u8] = br"\"; fn f() {}
const D: [char; 3] = ['"', '\'', 'x'];
fn g<'a>(x: &'a u8) {} fn f<'f>(f: fn(u8)) {}
pub unsafe extern "C" fn f() {}
extern
    fn f() {}
fn ff() { f() }
/* fn f()"####;
        assert_eq!(
            lines(source),
            [(5, false), (7, false), (8, true), (10, true)]
        );
        assert_eq!(lines("fn f"), [(1, false)]);
        for broken in ["\"", "'", "r#\"", "'\\", "/*", "/"] {
            assert_eq!(lines(broken), []);
        }
    }
}
