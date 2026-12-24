//! Reading what the compiler wrote about a crate.

use vrc::report::{Place, Problem, Report};

fn place(file: &str, line: u32, column: u32) -> Option<Place> {
    let file = file.to_string();
    Some(Place { file, line, column })
}

fn problem(place: Option<Place>, message: &str) -> Problem {
    let message = message.to_string();
    Problem { place, message }
}

/// These are the compiler's own words, with every kind of line that it writes.
const TEXT: &str = "\
error: `i32` doesn't implement `Add<&str>`
 --> app/src/main.rs:2:44
  |
2 | macro_rules! add { ($a:expr, $b:expr) => { $a + $b } }
  |                                            ^^^^^^^
note: in the macro call at app/src/main.rs:6:24
  |
6 | fn in_macro() -> i32 { add!(1, \"a\") }
  |                        ^^^^^^^^^^^^

error: a proved function uses `f`, which is foreign and unsafe
declare it in a `.rt` file, with a `requires` that says when it may be called
   --> app/src/a file:with colons.rs:100:20
    |
100 | error: a line of the source that starts like an error
    |                    ^^^
note: you may mean `g` or `h`

found 2 errors
";

#[test]
fn each_error_comes_with_its_place_and_its_notes() {
    let report = Report::read("app", TEXT);
    let expected = [
        problem(
            place("app/src/main.rs", 2, 44),
            "`i32` doesn't implement `Add<&str>`\nnote: in the macro call at app/src/main.rs:6:24",
        ),
        problem(
            place("app/src/a file:with colons.rs", 100, 20),
            "a proved function uses `f`, which is foreign and unsafe\n\
             declare it in a `.rt` file, with a `requires` that says when it may be called\n\
             note: you may mean `g` or `h`",
        ),
    ];
    assert_eq!(report.problems, expected);
    assert_eq!(report.text, TEXT.trim_end());
    // This is how it says that it couldn't even start.
    let report = Report::read("app", "error: can't read app/src/gone.rt: No such file\n");
    let message = "can't read app/src/gone.rt: No such file";
    assert_eq!(report.problems, [problem(None, message)]);
}

#[test]
fn the_count_in_the_end_tells_how_many_are_missing() {
    let one = "error: wrong\n --> a.rs:1:1\n\n";
    for (text, not_shown) in [
        ("found 1 error", 0),
        ("found 131 errors", 130),
        ("found many errors", 0),
    ] {
        assert_eq!(
            Report::read("app", &format!("{one}{text}")).not_shown,
            not_shown,
            "{text}"
        );
    }
}

#[test]
fn nothing_of_the_text_is_lost() {
    let report = Report::read(
        "app",
        "the compiler wrote something else\nand more of it\n\nerror: wrong\n",
    );
    let expected = [
        problem(None, "the compiler wrote something else\nand more of it"),
        problem(None, "wrong"),
    ];
    assert_eq!(report.problems, expected);
}

#[test]
fn a_problem_of_the_whole_program_has_no_crate_and_no_place() {
    let report = Report::plain(None, "no room \"here\"".to_string());
    assert_eq!(report.to_string(), "error: no room \"here\"");
    let line =
        r#"{"file":null,"line":null,"column":null,"message":"no room \"here\"","crate":null}"#;
    assert_eq!(report.json_lines(), [line]);
}
