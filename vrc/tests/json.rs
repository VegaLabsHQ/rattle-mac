//! What is read as JSON, what is refused and where, and what is written.

use vrc::json::{Value, parse};

fn text(value: &str) -> Value {
    Value::Text(value.to_string())
}

#[test]
fn values_are_read() {
    let value =
        parse(" {\"a\" : [ 1 , -2.5e1, true,false , null, { } , [ ] ] ,\r\n\t\"b\":\"c\"} ")
            .expect("valid");
    let list = vec![
        Value::Number(1.0),
        Value::Number(-25.0),
        Value::Bool(true),
        Value::Bool(false),
        Value::Null,
        Value::Object(Vec::new()),
        Value::List(Vec::new()),
    ];
    assert_eq!(
        value,
        Value::Object(vec![
            ("a".to_string(), Value::List(list)),
            ("b".to_string(), text("c"))
        ])
    );
}

#[test]
fn escapes_are_read() {
    let value = parse(r#""\"\\\/\b\f\n\r\t\u0041\uAC00\uD83D\uDE00""#).expect("valid");
    assert_eq!(value, text("\"\\/\u{8}\u{C}\n\r\tA\u{AC00}\u{1F600}"));
}

#[test]
fn what_is_not_json_is_refused_with_its_place() {
    let cases = [
        ("", "1:1: expected a value"),
        ("nul", "1:1: expected a value"),
        ("1 2", "1:3: expected the end of the text after the value"),
        ("[1,]", "1:4: expected a value"),
        ("[1 2]", "1:4: expected `,` or `]`"),
        ("[1", "1:3: expected `,` or `]`"),
        ("{\"a\":1,}", "1:8: expected the name of a field"),
        ("{a:1}", "1:2: expected the name of a field"),
        ("{\"a\" 1}", "1:6: expected `:` after the name `a`"),
        ("{\"a\":1,\n \"a\":2}", "2:2: the object has two fields `a`"),
        ("01", "1:2: expected the end of the text after the value"),
        ("-", "1:2: expected a digit"),
        ("1.", "1:3: expected a digit"),
        ("1e+", "1:4: expected a digit"),
        ("+1", "1:1: expected a value"),
        ("NaN", "1:1: expected a value"),
        ("1e999", "1:1: the number 1e999 is too large to be held"),
        (
            "9007199254740992",
            "1:1: the number 9007199254740992 is too large to be held",
        ),
        (
            "-9007199254740993",
            "1:1: the number -9007199254740993 is too large to be held",
        ),
        ("[\"\u{AC00}\", \"b", "1:7: the string has no closing quote"),
        (
            "\"a\nb\"",
            "1:3: a control character in a string has to be escaped",
        ),
        (r#""\x""#, "1:2: JSON has no such escape"),
        (
            r#""\u12G4""#,
            "1:2: expected four hexadecimal digits after `\\u`",
        ),
        (
            r#""\u+123""#,
            "1:2: expected four hexadecimal digits after `\\u`",
        ),
        (r#""\uD83D""#, "1:2: the escape is only half of a character"),
        (
            r#""\uD83Dx""#,
            "1:2: the escape is only half of a character",
        ),
        (
            r#""\uD83D\u0041""#,
            "1:2: the escape is only half of a character",
        ),
        (r#""\uDE00""#, "1:2: the escape is only half of a character"),
        ("\u{FEFF}1", "1:1: expected a value"),
    ];
    for (input, wanted) in cases {
        assert_eq!(
            parse(input).expect_err(input).to_string(),
            wanted,
            "{input}"
        );
    }
}

#[test]
fn nesting_has_a_limit() {
    for (open, close, levels) in [("[", "]", 1), ("{\"a\":", "}", 1), ("[{\"a\":", "}]", 2)] {
        let nested =
            |depth: usize| open.repeat(depth / levels) + "1" + &close.repeat(depth / levels);
        parse(&nested(128)).expect("128 levels");
        let error = parse(&nested(128 + levels)).expect_err("more than 128 levels");
        assert_eq!(error.problem, "more than 128 levels of nesting");
        parse(&nested(1_000_000)).expect_err("a million levels end without a stack overflow");
    }
}

#[test]
fn an_exponent_has_either_case_and_either_sign() {
    for (text, wanted) in [("1E5", 100_000.0), ("1e+2", 100.0), ("25E-1", 2.5)] {
        assert_eq!(parse(text), Ok(Value::Number(wanted)), "{text}");
    }
}

#[test]
fn values_are_written_on_one_line_and_read_back() {
    let value = Value::Object(vec![
        (
            "name \"x\"".to_string(),
            text("a\\b\n\r\t\u{1}\u{AC00}\u{1F600}/"),
        ),
        (
            "list".to_string(),
            Value::List(vec![
                Value::Null,
                Value::Bool(true),
                Value::Bool(false),
                Value::Object(Vec::new()),
            ]),
        ),
    ]);
    let written = "{\"name \\\"x\\\"\":\"a\\\\b\\n\\r\\t\\u0001\u{AC00}\u{1F600}/\",\"list\":[null,true,false,{}]}";
    assert_eq!(value.to_string(), written);
    assert_eq!(parse(written), Ok(value));
}

#[test]
fn numbers_are_written_with_the_digits_that_read_back() {
    let cases = [
        (0.0, "0"),
        (-0.0, "-0"),
        (2024.0, "2024"),
        (-7.0, "-7"),
        (0.1, "0.1"),
        (1.0e-9, "1e-9"),
        (9_007_199_254_740_991.0, "9007199254740991"),
        (9_007_199_254_740_992.0, "9007199254740992.0"),
        (1.0e300, "1e300"),
        (f64::MAX, "1.7976931348623157e308"),
        (f64::MIN_POSITIVE, "2.2250738585072014e-308"),
    ];
    for (number, wanted) in cases {
        assert_eq!(Value::Number(number).to_string(), wanted);
        let Ok(Value::Number(read)) = parse(wanted) else {
            panic!("{wanted} is not read as a number")
        };
        assert_eq!(read.to_bits(), number.to_bits(), "{wanted}");
    }
}

#[test]
fn a_number_that_json_does_not_have_is_not_written() {
    use std::fmt::Write as _;
    for number in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(
            write!(String::new(), "{}", Value::Number(number)).is_err(),
            "{number}"
        );
    }
}
