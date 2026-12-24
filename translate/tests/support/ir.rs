//! Reads the calls and definitions of functions in LLVM's textual IR, ours and clang's.

use std::collections::HashMap;

/// How a function is called or defined. Only the types and what changes how a value is passed are kept.
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    /// The type of the result, with the attribute that widens it.
    pub result: String,
    pub arguments: Vec<String>,
}

/// Where the bracket ends that some text starts with.
fn end_of_bracket(text: &str) -> usize {
    let mut depth = 0;
    for (at, sign) in text.char_indices() {
        match sign {
            '(' | '[' | '{' | '<' => depth += 1,
            ')' | ']' | '}' | '>' => {
                depth -= 1;
                if depth == 0 {
                    return at + 1;
                }
            }
            _ => {}
        }
    }
    panic!("a bracket has no end: {text}");
}

/// Splits a list at its own commas.
pub fn split_list(list: &str) -> Vec<&str> {
    let (mut depth, mut start, mut out) = (0, 0, Vec::new());
    for (at, sign) in list.char_indices() {
        match sign {
            '(' | '[' | '{' | '<' => depth += 1,
            ')' | ']' | '}' | '>' => depth -= 1,
            ',' if depth == 0 => {
                out.push(list[start..at].trim());
                start = at + 1;
            }
            _ => {}
        }
    }
    let last = list[start..].trim();
    if !last.is_empty() {
        out.push(last);
    }
    out
}

/// The type that some text starts with, and the rest.
fn split_type(text: &str) -> (&str, &str) {
    let end = if text.starts_with(['[', '{', '<']) {
        end_of_bracket(text)
    } else {
        text.find(' ').unwrap_or(text.len())
    };
    (&text[..end], text[end..].trim())
}

/// An argument without its value and the attributes that say nothing of where it is.
fn argument(text: &str) -> String {
    let (ty, rest) = split_type(text);
    if let Some(at) = rest.find("sret(") {
        let align = rest
            .split("align ")
            .nth(1)
            .unwrap()
            .split([' ', ','])
            .next()
            .unwrap();
        assert!(rest[at..].contains(')'));
        return format!("{ty} sret align {align}");
    }
    let is_kept = |word: &&str| ["signext", "zeroext"].contains(word);
    let kept = rest.split(' ').find(is_kept);
    kept.map_or(ty.to_string(), |word| format!("{ty} {word}"))
}

/// Reads a function's result and arguments, from the text around its name and the list after that.
fn read(before: &str, list: &str) -> Call {
    // A function that takes any number of arguments has the types of the first here too.
    let before = before.split(" (").next().unwrap();
    let words = [
        "signext",
        "zeroext",
        "noundef",
        "hidden",
        "dso_local",
        "noalias",
    ];
    let mut rest = before.trim();
    let mut kept = String::new();
    while let Some((word, more)) = rest.split_once(' ')
        && words.contains(&word)
    {
        if word.ends_with("ext") {
            kept = format!("{word} ");
        }
        rest = more;
    }
    let list = &list[1..end_of_bracket(list) - 1];
    Call {
        result: format!("{kept}{rest}"),
        arguments: split_list(list).into_iter().map(argument).collect(),
    }
}

/// The calls of the function with this name.
pub fn calls_in(text: &str, name: &str) -> Vec<Call> {
    let own = format!(" @{name}(");
    let read_line = |line: &str| {
        let (_, call) = line.split_once("call ")?;
        let at = call.find(&own)?;
        Some(read(&call[..at], &call[at + own.len() - 1..]))
    };
    text.lines().filter_map(read_line).collect()
}

/// The definition of the only function in whose line this is.
pub fn definition_in(text: &str, name: &str) -> Call {
    let is_own = |line: &&str| line.starts_with("define ") && line.contains(name);
    let line = text
        .lines()
        .find(is_own)
        .unwrap_or_else(|| panic!("nothing defines {name}"));
    let line = line.strip_prefix("define ").unwrap();
    let at = line.find('@').unwrap();
    // A name in quotes may have a parenthesis, but none of these does.
    let list = at + line[at..].find('(').unwrap();
    read(&line[..at], &line[list..])
}

/// The parts of each struct that has a name.
pub fn structs_in(text: &str) -> HashMap<String, String> {
    let read = |line: &str| {
        let (name, parts) = line.split_once(" = type ")?;
        name.starts_with('%')
            .then(|| (name.to_string(), parts.to_string()))
    };
    text.lines().filter_map(read).collect()
}

/// The numbers that a type has, one after the other. A pointer counts as a number of its size.
pub fn flat(ty: &str, structs: &HashMap<String, String>) -> Vec<String> {
    let ty = ty
        .trim_start_matches("signext ")
        .trim_start_matches("zeroext ");
    if let Some(parts) = structs.get(ty) {
        return flat(parts, structs);
    }
    if let Some(inner) = ty.strip_prefix('{') {
        let parts = split_list(inner.strip_suffix('}').unwrap());
        return parts
            .into_iter()
            .flat_map(|part| flat(part, structs))
            .collect();
    }
    if let Some(inner) = ty.strip_prefix('[') {
        let (count, element) = inner.strip_suffix(']').unwrap().split_once(" x ").unwrap();
        let count: usize = count.parse().unwrap();
        return (0..count).flat_map(|_| flat(element, structs)).collect();
    }
    vec![if ty == "ptr" { "i64" } else { ty }.to_string()]
}
