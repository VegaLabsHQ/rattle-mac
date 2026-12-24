//! Reads the calls in the official `BUILD.bazel` files, which have the settings of the standard library's crates and the order of
//! the logic's libraries.
//!
//! This reads only what is needed of that language: calls at the top of a file, with arguments that have names. A value of any
//! other kind than these is [`Value::Other`], and whoever needs that value has to refuse it.

/// The value of an argument.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Text(String),
    Number(u32),
    Flag(bool),
    List(Vec<Value>),
    /// The keys and values of a dictionary, in order
    Pairs(Vec<(Value, Value)>),
    /// Something that has to be computed
    Other,
}

/// A call at the top of a file, as `rattle_library(name = "core")` is.
#[derive(Debug)]
pub struct Call {
    pub rule: String,
    /// The arguments that have a name
    pub arguments: Vec<(String, Value)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Token {
    Text(String),
    /// A name or a number
    Word(String),
    Sign(char),
}

struct Tokens {
    all: Vec<Token>,
    at: usize,
}

impl Call {
    /// The value of an argument, if it is there.
    pub fn get(&self, name: &str) -> Option<&Value> {
        let own = self.arguments.iter().find(|(own, _)| own == name)?;
        Some(&own.1)
    }

    /// Whether this is the call of a rule for the target with this name.
    pub fn declares(&self, rule: &str, name: &str) -> bool {
        self.rule == rule && matches!(self.get("name"), Some(Value::Text(own)) if own == name)
    }
}

/// Reads the calls of a file, in order.
pub fn calls(text: &str) -> Result<Vec<Call>, String> {
    let mut tokens = Tokens {
        all: tokens(text)?,
        at: 0,
    };
    let mut calls = Vec::new();
    while let Some(token) = tokens.next() {
        match token {
            Token::Word(rule) if tokens.take('(') => {
                let arguments = tokens.arguments()?;
                calls.push(Call { rule, arguments });
            }
            Token::Sign('(' | '[' | '{') => tokens.skip_group()?,
            _ => {}
        }
    }
    Ok(calls)
}

fn tokens(text: &str) -> Result<Vec<Token>, String> {
    let (mut found, mut rest) = (Vec::new(), text);
    while let Some(first) = rest.chars().next() {
        let is_word = |it: char| it.is_alphanumeric() || it == '_';
        let length = if first.is_whitespace() {
            first.len_utf8()
        } else if first == '#' {
            rest.find('\n').unwrap_or(rest.len())
        } else if first == '"' {
            let length = rest[1..].find('"').ok_or("a string has no end")?;
            let own = &rest[1..=length];
            if own.contains(['\\', '\n']) || own.is_empty() && rest.starts_with("\"\"\"") {
                return Err(format!("this can't read a string like \"{own}\""));
            }
            found.push(Token::Text(own.to_string()));
            length + 2
        } else if is_word(first) {
            let length = rest.find(|it| !is_word(it)).unwrap_or(rest.len());
            found.push(Token::Word(rest[..length].to_string()));
            length
        } else {
            found.push(Token::Sign(first));
            first.len_utf8()
        };
        rest = &rest[length..];
    }
    Ok(found)
}

impl Tokens {
    fn next(&mut self) -> Option<Token> {
        let token = self.all.get(self.at).cloned();
        self.at += 1;
        token
    }

    fn peek(&self) -> Option<&Token> {
        self.all.get(self.at)
    }

    /// Takes a sign, if it is next.
    fn take(&mut self, sign: char) -> bool {
        let is_next = self.peek() == Some(&Token::Sign(sign));
        self.at += usize::from(is_next);
        is_next
    }

    /// Goes to the end of a group of brackets, whose first one was taken.
    fn skip_group(&mut self) -> Result<(), String> {
        let mut depth = 1;
        while depth > 0 {
            match self.next().ok_or("a bracket is never closed")? {
                Token::Sign('(' | '[' | '{') => depth += 1,
                Token::Sign(')' | ']' | '}') => depth -= 1,
                _ => {}
            }
        }
        Ok(())
    }

    /// The arguments of a call, whose first bracket was taken.
    fn arguments(&mut self) -> Result<Vec<(String, Value)>, String> {
        let mut arguments = Vec::new();
        while !self.take(')') {
            let name = match (self.peek(), self.all.get(self.at + 1)) {
                (Some(Token::Word(name)), Some(Token::Sign('='))) => Some(name.clone()),
                _ => None,
            };
            self.at += if name.is_some() { 2 } else { 0 };
            let value = self.value()?;
            arguments.extend(name.map(|name| (name, value)));
            self.take(',');
        }
        Ok(arguments)
    }

    fn value(&mut self) -> Result<Value, String> {
        let value = match self.next().ok_or("a value is missing")? {
            Token::Text(text) => Value::Text(text),
            Token::Word(word) => match word.as_str() {
                "True" => Value::Flag(true),
                "False" => Value::Flag(false),
                _ => word.parse().map_or(Value::Other, Value::Number),
            },
            Token::Sign('[') => return self.list(),
            Token::Sign('{') => return self.pairs(),
            Token::Sign(_) => Value::Other,
        };
        self.whole(value)
    }

    /// The value itself if it ends here. If something is done with it, goes to the end of that.
    fn whole(&mut self, value: Value) -> Result<Value, String> {
        let mut value = value;
        while !matches!(
            self.peek(),
            None | Some(Token::Sign(',' | ':' | ')' | ']' | '}'))
        ) {
            value = Value::Other;
            if let Some(Token::Sign('(' | '[' | '{')) = self.next() {
                self.skip_group()?;
            }
        }
        Ok(value)
    }

    fn list(&mut self) -> Result<Value, String> {
        let mut values = Vec::new();
        while !self.take(']') {
            values.push(self.value()?);
            self.take(',');
        }
        self.whole(Value::List(values))
    }

    fn pairs(&mut self) -> Result<Value, String> {
        let mut pairs = Vec::new();
        while !self.take('}') {
            let key = self.value()?;
            if !self.take(':') {
                return Err("a dictionary has a key with no value".to_string());
            }
            pairs.push((key, self.value()?));
            self.take(',');
        }
        self.whole(Value::Pairs(pairs))
    }
}

#[cfg(test)]
mod tests {
    use super::{Value, calls};

    fn text(text: &str) -> Value {
        Value::Text(text.to_string())
    }

    #[test]
    fn prove_reads_the_values_of_each_call() {
        let file = r#"
# rule(name = "in a comment")
load("//bazel:rules.bzl", "rattle_library")
[limit(name = name) for name in LIMITS]
rattle_library(
    name = "core",  # its name
    large = True,
    sliced = False,
    needs_type_depth = 12,
    unproved = ["a", "b"],
    deps = [],
    libraries = {
        "//antt:std": "std",
        "//logic/linux": "RattleLinux",
    },
    srcs = glob(["src/**/*.rt"], exclude = ["x"]),
    more = ["a"] + OTHERS,
    each = [it for it in OTHERS],
    last = -1
)
rattle_library(name = "os")
"#;
        let calls = calls(file).unwrap();
        let rules: Vec<&str> = calls.iter().map(|call| call.rule.as_str()).collect();
        assert_eq!(rules, ["load", "rattle_library", "rattle_library"]);
        let core = &calls[1];
        assert!(core.declares("rattle_library", "core") && !core.declares("logic", "core"));
        assert!(
            calls[2].declares("rattle_library", "os")
                && !calls[2].declares("rattle_library", "core")
        );
        let libraries = [("//antt:std", "std"), ("//logic/linux", "RattleLinux")];
        let expected = [
            ("large", Value::Flag(true)),
            ("sliced", Value::Flag(false)),
            ("needs_type_depth", Value::Number(12)),
            ("unproved", Value::List(vec![text("a"), text("b")])),
            ("deps", Value::List(Vec::new())),
            (
                "libraries",
                Value::Pairs(libraries.map(|(a, b)| (text(a), text(b))).into()),
            ),
            ("srcs", Value::Other),
            ("more", Value::Other),
            ("each", Value::List(vec![Value::Other])),
            ("last", Value::Other),
        ];
        for (name, value) in expected {
            assert_eq!(core.get(name), Some(&value), "{name}");
        }
        assert_eq!(core.get("exclude"), None);
    }

    #[test]
    fn prove_refuses_a_build_file_that_it_can_not_read() {
        for file in [
            "rule(",
            "rule(a = [1",
            "rule(a = {\"b\"})",
            "rule(a = \"b)",
            "x = \"a\\nb\"",
            "\"\"\"text\"\"\"",
        ] {
            assert!(calls(file).is_err(), "{file}");
        }
    }
}
