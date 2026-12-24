//! JSON values, read from a text and written to one. Reading refuses all that the standard does. It also refuses an
//! object with two fields of one name and a whole number that an `f64` may not hold exactly, since either would lose
//! data in silence.

use std::fmt::{self, Write as _};

/// One value. The fields of an object keep their order.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// `null`
    Null,
    /// `true` or `false`
    Bool(bool),
    /// A number. JSON has none that is infinite or not a number, so writing one of those is an error.
    Number(f64),
    /// A string
    Text(String),
    /// An array
    List(Vec<Value>),
    /// An object
    Object(Vec<(String, Value)>),
}

/// Why a text can't be read, and where. Lines and columns count from 1, and a column is a character.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JsonError {
    /// The line of the problem
    pub line: usize,
    /// The column of the problem
    pub column: usize,
    /// What is wrong there
    pub problem: String,
}

impl fmt::Display for JsonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.line, self.column, self.problem)
    }
}

impl std::error::Error for JsonError {}

impl Value {
    /// The value of the field with this name, if this is an object that has one.
    pub fn get(&self, name: &str) -> Option<&Value> {
        match self {
            Value::Object(fields) => fields.iter().find(|(own, _)| own == name).map(|it| &it.1),
            _ => None,
        }
    }
}

/// How deeply lists and objects may nest. Each level takes some of the stack.
const MAX_DEPTH: usize = 128;

/// Up to here, no two whole numbers have the same `f64`. The second one above it is already read as the first.
const MAX_WHOLE: f64 = 9_007_199_254_740_991.0;

/// Reads a text that holds one value.
///
/// # Errors
///
/// Says where the text stops being a value that can be read.
pub fn parse(text: &str) -> Result<Value, JsonError> {
    let mut reader = Reader { text, at: 0 };
    let value = reader.value(0)?;
    reader.skip_space();
    match reader.peek() {
        None => Ok(value),
        Some(_) => Err(reader.error(reader.at, "expected the end of the text after the value")),
    }
}

struct Reader<'a> {
    text: &'a str,
    /// Where the next character starts, in bytes
    at: usize,
}

impl Reader<'_> {
    fn error(&self, at: usize, problem: impl Into<String>) -> JsonError {
        let before = &self.text[..at];
        let line_start = before.rfind('\n').map_or(0, |end| end + 1);
        JsonError {
            line: before.matches('\n').count() + 1,
            column: before[line_start..].chars().count() + 1,
            problem: problem.into(),
        }
    }

    fn peek(&self) -> Option<char> {
        self.text[self.at..].chars().next()
    }

    fn next(&mut self) -> Option<char> {
        let next = self.peek()?;
        self.at += next.len_utf8();
        Some(next)
    }

    fn eat(&mut self, wanted: char) -> bool {
        let found = self.peek() == Some(wanted);
        if found {
            self.at += wanted.len_utf8();
        }
        found
    }

    fn skip_space(&mut self) {
        while matches!(self.peek(), Some(' ' | '\t' | '\n' | '\r')) {
            self.at += 1;
        }
    }

    fn value(&mut self, depth: usize) -> Result<Value, JsonError> {
        self.skip_space();
        let start = self.at;
        match self.peek() {
            Some('{' | '[') if depth == MAX_DEPTH => {
                Err(self.error(start, format!("more than {MAX_DEPTH} levels of nesting")))
            }
            Some('{') => self.object(depth + 1),
            Some('[') => {
                let mut values = Vec::new();
                self.sequence(']', |reader| {
                    values.push(reader.value(depth + 1)?);
                    Ok(())
                })?;
                Ok(Value::List(values))
            }
            Some('"') => Ok(Value::Text(self.string()?)),
            Some('-' | '0'..='9') => self.number(),
            _ => self.word(),
        }
    }

    fn word(&mut self) -> Result<Value, JsonError> {
        let words = [
            ("null", Value::Null),
            ("true", Value::Bool(true)),
            ("false", Value::Bool(false)),
        ];
        for (word, value) in words {
            if self.text[self.at..].starts_with(word) {
                self.at += word.len();
                return Ok(value);
            }
        }
        Err(self.error(self.at, "expected a value"))
    }

    fn object(&mut self, depth: usize) -> Result<Value, JsonError> {
        let mut fields: Vec<(String, Value)> = Vec::new();
        self.sequence('}', |reader| {
            reader.skip_space();
            let start = reader.at;
            if reader.peek() != Some('"') {
                return Err(reader.error(start, "expected the name of a field"));
            }
            let name = reader.string()?;
            if fields.iter().any(|(other, _)| *other == name) {
                return Err(reader.error(start, format!("the object has two fields `{name}`")));
            }
            reader.skip_space();
            if !reader.eat(':') {
                return Err(
                    reader.error(reader.at, format!("expected `:` after the name `{name}`"))
                );
            }
            fields.push((name, reader.value(depth)?));
            Ok(())
        })?;
        Ok(Value::Object(fields))
    }

    /// Reads from an opening bracket to the closing one, with a comma between items.
    fn sequence(
        &mut self,
        close: char,
        mut item: impl FnMut(&mut Self) -> Result<(), JsonError>,
    ) -> Result<(), JsonError> {
        self.at += 1;
        self.skip_space();
        if self.eat(close) {
            return Ok(());
        }
        loop {
            item(self)?;
            self.skip_space();
            if self.eat(close) {
                return Ok(());
            }
            if !self.eat(',') {
                return Err(self.error(self.at, format!("expected `,` or `{close}`")));
            }
        }
    }

    fn number(&mut self) -> Result<Value, JsonError> {
        let start = self.at;
        self.eat('-');
        if !self.eat('0') {
            self.digits()?;
        }
        let end_of_whole = self.at;
        if self.eat('.') {
            self.digits()?;
        }
        if self.eat('e') || self.eat('E') {
            let _signed = self.eat('+') || self.eat('-');
            self.digits()?;
        }
        let literal = &self.text[start..self.at];
        let number: f64 = literal
            .parse()
            .expect("Rust reads every number that JSON has");
        if !number.is_finite() || (self.at == end_of_whole && number.abs() > MAX_WHOLE) {
            return Err(self.error(
                start,
                format!("the number {literal} is too large to be held"),
            ));
        }
        Ok(Value::Number(number))
    }

    fn digits(&mut self) -> Result<(), JsonError> {
        let start = self.at;
        while matches!(self.peek(), Some('0'..='9')) {
            self.at += 1;
        }
        if self.at == start {
            Err(self.error(start, "expected a digit"))
        } else {
            Ok(())
        }
    }

    fn string(&mut self) -> Result<String, JsonError> {
        let opening = self.at;
        self.at += 1;
        let mut string = String::new();
        loop {
            let start = self.at;
            match self.next() {
                None => return Err(self.error(opening, "the string has no closing quote")),
                Some('"') => return Ok(string),
                Some('\\') => string.push(self.escape(start)?),
                Some('\0'..='\u{1F}') => {
                    return Err(
                        self.error(start, "a control character in a string has to be escaped")
                    );
                }
                Some(other) => string.push(other),
            }
        }
    }

    /// Reads the rest of an escape whose backslash is at `start`.
    fn escape(&mut self, start: usize) -> Result<char, JsonError> {
        match self.next() {
            Some(same @ ('"' | '\\' | '/')) => Ok(same),
            Some('b') => Ok('\u{8}'),
            Some('f') => Ok('\u{C}'),
            Some('n') => Ok('\n'),
            Some('r') => Ok('\r'),
            Some('t') => Ok('\t'),
            Some('u') => {
                let mut units = vec![self.unit(start)?];
                // A character above U+FFFF takes two escapes, and the first is in this range.
                if (0xD800..0xDC00).contains(&units[0]) && self.eat('\\') && self.eat('u') {
                    units.push(self.unit(start)?);
                }
                match char::decode_utf16(units).next() {
                    Some(Ok(character)) => Ok(character),
                    _ => Err(self.error(start, "the escape is only half of a character")),
                }
            }
            _ => Err(self.error(start, "JSON has no such escape")),
        }
    }

    fn unit(&mut self, start: usize) -> Result<u16, JsonError> {
        let digits = self.text.get(self.at..self.at + 4);
        let Some(digits) = digits.filter(|it| it.bytes().all(|byte| byte.is_ascii_hexdigit()))
        else {
            return Err(self.error(start, "expected four hexadecimal digits after `\\u`"));
        };
        self.at += 4;
        Ok(u16::from_str_radix(digits, 16).expect("four hexadecimal digits fit"))
    }
}

/// Writes the value on one line, without spaces.
impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Null => f.write_str("null"),
            Self::Bool(value) => write!(f, "{value}"),
            Self::Number(value) => write_number(f, *value),
            Self::Text(value) => write_string(f, value),
            Self::List(values) => {
                f.write_char('[')?;
                for (index, value) in values.iter().enumerate() {
                    write!(f, "{}{value}", if index == 0 { "" } else { "," })?;
                }
                f.write_char(']')
            }
            Self::Object(fields) => {
                f.write_char('{')?;
                for (index, (name, value)) in fields.iter().enumerate() {
                    f.write_str(if index == 0 { "" } else { "," })?;
                    write_string(f, name)?;
                    write!(f, ":{value}")?;
                }
                f.write_char('}')
            }
        }
    }
}

fn write_number(f: &mut fmt::Formatter<'_>, value: f64) -> fmt::Result {
    if !value.is_finite() {
        return Err(fmt::Error);
    }
    // `{:?}` gives the shortest digits that read back as the same number, but ends a whole one with `.0`.
    let digits = format!("{value:?}");
    let is_exact = value.abs() <= MAX_WHOLE;
    f.write_str(
        digits
            .strip_suffix(".0")
            .filter(|_| is_exact)
            .unwrap_or(&digits),
    )
}

fn write_string(f: &mut fmt::Formatter<'_>, string: &str) -> fmt::Result {
    f.write_char('"')?;
    for character in string.chars() {
        match character {
            '"' => f.write_str("\\\"")?,
            '\\' => f.write_str("\\\\")?,
            '\n' => f.write_str("\\n")?,
            '\r' => f.write_str("\\r")?,
            '\t' => f.write_str("\\t")?,
            '\0'..='\u{1F}' => write!(f, "\\u{:04x}", u32::from(character))?,
            _ => f.write_char(character)?,
        }
    }
    f.write_char('"')
}
