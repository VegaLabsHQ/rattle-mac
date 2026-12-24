//! Where the modules say that their functions and instructions are from. `probes/crash` checks what crash reports and
//! profilers make of it.

mod support;

use std::collections::HashMap;
use std::path::PathBuf;
use support::bodies::{Crate, Impl, Repr};
use support::build::Builder;
use support::encode::{
    Code, WRAPPING, binary, constant, copy, function, id, initial, rvalue, statement, term, ty,
};
use support::{all_modules, apple_clang, folder, llvm_clang, modules, objects, text_of, translate};

/// How many words the static with a file's path has.
const FILE_WORDS: usize = 32;

/// A line and a column as MIR has them, which counts both from 0.
fn number(line: u64, column: u64) -> Code {
    constant(ty::u64(), (line - 1) << 32 | (column - 1))
}

/// The library as far as it has to do with positions.
fn core() -> Crate {
    let mut own = Crate::new("core");
    own.ty("Never", 0, &[], &[], Repr::default());
    let at = vec![ty::non_null(), ty::u64()];
    own.ty(
        "panicking::Location",
        0,
        &[],
        &[vec![], at],
        Repr::default(),
    );
    let mut failed = Builder::new(&[ty::u8(), ty::non_null(), ty::u64()], ty::unit());
    failed.function.result = never(&mut failed);
    failed.add(statement::repeat(&[]));
    own.function("panicking::failed_operator_at", failed.function);
    own
}

fn never(it: &mut Builder) -> Code {
    it.ty(term::named(id("core::Never"), &[]))
}

/// Adds the static with the path of the file that a module is in.
fn add_file(own: &mut Crate, name: &str, path: &str) -> u64 {
    let mut bytes = vec![u8::try_from(path.len()).unwrap()];
    bytes.extend_from_slice(path.as_bytes());
    bytes.resize(FILE_WORDS * 8, 0);
    let word = |part: &[u8]| {
        let bits = u64::from_le_bytes(part.try_into().unwrap());
        initial::scalar(ty::u64(), bits.into())
    };
    let words: Vec<Code> = bytes.chunks(8).map(word).collect();
    let terms = [term::array(ty::u64(), FILE_WORDS as u64)];
    let initial = initial::aggregate(ty::term(0), 0, &words);
    own.statics(name, &terms, ty::term(0), initial, false)
}

/// The statements of a check that fails with this position if an operand is less than 10, after which the function goes on.
fn check(it: &mut Builder, operand: Code, file: &Code, at: Code) -> [Code; 2] {
    let never = never(it);
    let (test, result) = (it.variable(ty::boolean()), it.variable(never));
    let less = rvalue::binary(binary::less(), ty::u64(), operand, constant(ty::u64(), 10));
    let callee = function(id("core::panicking::failed_operator_at"), &[]);
    let operands = [constant(ty::u8(), 1), file.clone(), at];
    let fails = [
        statement::call(result, callee, &operands),
        statement::unreachable(),
    ];
    [
        statement::assign(test, less),
        statement::cond(copy(test), &fails, &[]),
    ]
}

/// Adds a local that has the address of a file's static.
fn file_in(it: &mut Builder, file: u64) -> Code {
    it.set(ty::non_null(), rvalue::static_pointer(file))
}

fn location_type(it: &mut Builder) -> Code {
    it.ty(term::named(id("core::panicking::Location"), &[]))
}

/// Adds a function that takes a `u64` and a location, and does nothing with them.
fn add_user(own: &mut Crate) -> u64 {
    let mut it = taking_one();
    let location = location_type(&mut it);
    it.function.parameters.push(location);
    own.function("user", finish(it))
}

/// The modules of a program whose `main` calls these functions of its crate, which take a `u64` and give nothing.
fn modules_of(name: &str, mut own: Crate, functions: &[u64]) -> Vec<PathBuf> {
    let mut main = Builder::new(&[], ty::u8());
    for callee in functions {
        let given = constant(ty::u64(), 12);
        main.call(ty::unit(), function(*callee, &[]), &[given]);
    }
    own.function("main", main.done());
    modules(
        &format!("debug-{name}"),
        "app",
        &[core().file(), own.file()],
    )
}

/// A function that takes a `u64` and gives nothing.
fn taking_one() -> Builder {
    Builder::new(&[ty::u64()], ty::unit())
}

fn finish(it: Builder) -> support::bodies::Function {
    it.give(constant(ty::unit(), 0))
}

/// What a module says of a function.
#[derive(Debug)]
struct Said {
    file: String,
    line: u32,
    /// Its instructions without their positions, and those as a line and a column
    instructions: Vec<(String, (u32, u32))>,
}

impl Said {
    /// The positions of the instructions that have this in them.
    fn at(&self, what: &str) -> Vec<(u32, u32)> {
        let has_it = |it: &&(String, (u32, u32))| it.0.contains(what);
        let found: Vec<_> = self.instructions.iter().filter(has_it).collect();
        assert!(!found.is_empty(), "nothing has `{what}`: {self:#?}");
        found.into_iter().map(|it| it.1).collect()
    }

    /// All positions that are known, each once, in their order.
    fn places(&self) -> Vec<(u32, u32)> {
        let mut all: Vec<_> = self.instructions.iter().map(|it| it.1).collect();
        all.retain(|place| place.0 != 0);
        all.sort_unstable();
        all.dedup();
        all
    }
}

/// The value of a field in a node of LLVM's metadata.
fn field<'a>(node: &'a str, name: &str) -> &'a str {
    let start = format!("{name}: ");
    let at = node
        .find(&format!("({start}"))
        .or_else(|| node.find(&format!(" {start}")));
    let at = at.unwrap_or_else(|| panic!("no {name} in {node}"));
    let rest = &node[at + 1 + start.len()..];
    match rest.strip_prefix('"') {
        Some(text) => text.split('"').next().unwrap(),
        None => rest.split([',', ')']).next().unwrap(),
    }
}

/// Reads what a module says of its functions, by their names there. Fails if an instruction has no position, or one that is
/// in another function.
fn read(module: &str) -> HashMap<String, Said> {
    let nodes: HashMap<&str, &str> = module
        .lines()
        .filter(|line| line.starts_with('!'))
        .map(|line| line.split_once(" = ").unwrap())
        .collect();
    let mut all = HashMap::new();
    for text in module.split("\ndefine ").skip(1) {
        let (code, _) = text.split_once("\n}\n").unwrap();
        let mut lines = code.lines();
        let head = lines.next().unwrap();
        let Some((_, own)) = head.split_once(" !dbg ") else {
            let is_from_source = head.contains("::") || code.contains("!dbg");
            assert!(!is_from_source, "it doesn't say where it is from: {head}");
            continue;
        };
        let own = own.strip_suffix(" {").unwrap();
        let node = nodes[own];
        assert!(node.starts_with("distinct !DISubprogram("), "{node}");
        let mut instructions = Vec::new();
        for line in lines.filter(|line| line.starts_with("  ") && !line.contains(" = alloca ")) {
            let (instruction, place) = line
                .rsplit_once(", !dbg ")
                .unwrap_or_else(|| panic!("in {head}: no position: {line}"));
            let place = nodes[place];
            assert_eq!(field(place, "scope"), own, "{line}");
            let line = field(place, "line").parse().unwrap();
            let column = if place.contains("column") {
                field(place, "column").parse().unwrap()
            } else {
                0
            };
            instructions.push((instruction.trim().to_string(), (line, column)));
        }
        let said = Said {
            file: field(nodes[field(node, "file")], "filename").to_string(),
            line: field(node, "line").parse().unwrap(),
            instructions,
        };
        assert_eq!(field(node, "scopeLine"), field(node, "line"));
        // Copies for other generic arguments have the same name, and only the last of those counts.
        all.insert(field(node, "name").to_string(), said);
    }
    all
}

/// What the modules of a program say of all functions.
fn read_all(modules: &[PathBuf]) -> HashMap<String, Said> {
    let texts = modules
        .iter()
        .map(|path| std::fs::read_to_string(path).unwrap());
    texts.flat_map(|text| read(&text)).collect()
}

/// A module without what it says of the source.
fn without_debug_info(text: &str) -> String {
    let is_code = |line: &&str| !line.starts_with('!');
    let strip = |line: &str| {
        if let Some(head) = line.strip_suffix(" {") {
            let head = head.split_once(" !dbg ").map_or(head, |(head, _)| head);
            return format!("{head} {{\n");
        }
        let code = line.rsplit_once(", !dbg !").map_or(line, |(code, _)| code);
        format!("{code}\n")
    };
    text.lines().filter(is_code).map(strip).collect()
}

#[test]
fn it_changes_no_instruction() {
    let with = all_modules("debug-with", &[]);
    let without = all_modules("debug-without", &["--no-debug-info"]);
    assert_eq!(with.len(), without.len());
    let mut functions = 0;
    for (with, without) in with.iter().zip(&without) {
        assert_eq!(with.file_name(), without.file_name());
        let [with, without] = [with, without].map(|path| std::fs::read_to_string(path).unwrap());
        assert!(!without.contains("!dbg") && !without.contains("!DI"));
        assert!(without_debug_info(&with) == without);
        functions += read(&with).len();
    }
    assert!(functions > 3000, "only {functions} say where they are from");
}

#[test]
fn a_failure_and_its_check_have_the_position_of_the_operator() {
    let mut own = Crate::new("app");
    let file = add_file(&mut own, "file-path-0", "src/main.rs");
    let mut it = taking_one();
    let file = file_in(&mut it, file);
    for at in [number(43, 9), number(41, 5)] {
        let statements = check(&mut it, copy(0), &file, at);
        it.function.body.extend(statements);
    }
    it.set(
        ty::u64(),
        rvalue::binary(binary::add(WRAPPING), ty::u64(), copy(0), copy(0)),
    );
    let checked = own.function("checked", finish(it));
    let found = read_all(&modules_of("failure", own, &[checked]));

    let own = &found["app::checked"];
    assert_eq!((own.file.as_str(), own.line), ("src/main.rs", 41));
    assert_eq!(own.at("failed_operator_at"), [(43, 9), (41, 5)]);
    assert_eq!(own.at("icmp ult"), [(43, 9), (41, 5)]);
    assert_eq!(own.at("br i1"), [(43, 9), (41, 5)]);
    // Nobody knows where these are from. They must not seem to be of the line before them.
    assert_eq!(own.at("add i64"), [(0, 0)]);
    assert_eq!(own.at("ret void"), [(0, 0)]);
    let main = &found["app::main"];
    assert_eq!((main.file.as_str(), main.line), ("src/main.rs", 0));
    assert_eq!(main.places(), []);
}

#[test]
fn a_call_that_is_told_its_location_has_it() {
    let mut own = Crate::new("app");
    let file = add_file(&mut own, "file-path-0", "src/main.rs");
    let user = add_user(&mut own);
    let mut told = taking_one();
    let location = location_type(&mut told);
    told.function.parameters.push(location);
    // It passes on what it got, which says where it was called and not where this is.
    told.call(ty::unit(), function(user, &[]), &[copy(0), copy(1)]);
    let told = own.function("told", finish(told));

    let mut it = taking_one();
    let (file, location) = (file_in(&mut it, file), location_type(&mut it));
    let place = rvalue::construct(location.clone(), 1, &[file, number(7, 3)]);
    let place = it.set(location, place);
    it.call(ty::unit(), function(told, &[]), &[copy(0), place]);
    let calling = own.function("calling", finish(it));
    let found = read_all(&modules_of("call", own, &[calling]));
    assert_eq!(found["app::calling"].at("app::told\""), [(7, 3)]);
    assert_eq!(found["app::calling"].places(), [(7, 3)]);
    assert_eq!(found["app::told"].places(), []);
}

/// Which of two values a local has is only known when the program runs.
#[test]
fn a_local_with_two_values_has_no_position() {
    let mut own = Crate::new("app");
    let file = add_file(&mut own, "file-path-0", "src/main.rs");
    let user = add_user(&mut own);
    let mut it = taking_one();
    let (file, location) = (file_in(&mut it, file), location_type(&mut it));
    let place = it.variable(location.clone());
    let at = |line: u64| {
        let value = rvalue::construct(location.clone(), 1, &[file.clone(), number(line, 3)]);
        statement::assign(place, value)
    };
    let less = rvalue::binary(binary::less(), ty::u64(), copy(0), constant(ty::u64(), 5));
    let test = it.set(ty::boolean(), less);
    it.add(statement::cond(test, &[at(7)], &[at(8)]));
    it.call(ty::unit(), function(user, &[]), &[copy(0), copy(place)]);
    let unsure = own.function("unsure", finish(it));
    let found = read_all(&modules_of("unsure", own, &[unsure]));
    assert_eq!(found["app::unsure"].places(), []);
}

/// Two places that open a table give the same numbers to their variables, which have nothing to do with each other.
#[test]
fn the_variables_of_each_opened_table_are_its_own() {
    let mut own = Crate::new("app");
    let file = add_file(&mut own, "file-path-0", "src/main.rs");
    let shape = own.id("Shape");
    let circle = own.implement(
        "circle",
        Impl {
            trait_id: shape,
            ..Impl::default()
        },
    );
    let mut it = taking_one();
    let never = never(&mut it);
    let witness = it.term(term::witness(circle, &[]));
    let table = it.set(ty::non_null(), rvalue::table_pointer(witness));
    let first = 2;
    for line in [11, 12] {
        let (file_of, result) = (copy(first), first + 1);
        let callee = function(id("core::panicking::failed_operator_at"), &[]);
        let operands = [constant(ty::u8(), 1), file_of, number(line, 1)];
        let fails = [
            statement::call(result, callee, &operands),
            statement::unreachable(),
        ];
        let test = first + 2;
        let less = rvalue::binary(binary::less(), ty::u64(), copy(0), constant(ty::u64(), 10));
        let body = [
            statement::assign(first, rvalue::static_pointer(file)),
            statement::assign(test, less),
            statement::cond(copy(test), &fails, &[]),
        ];
        let variables = [ty::non_null(), never.clone(), ty::boolean()];
        it.add(statement::with_witness(
            table.clone(),
            shape,
            &[],
            &variables,
            &body,
        ));
    }
    let opening = own.function("opening", finish(it));
    let found = read_all(&modules_of("opened", own, &[opening]));
    let own = &found["app::opening"];
    assert_eq!(own.at("failed_operator_at"), [(11, 1), (12, 1)]);
}

#[test]
fn a_function_is_in_the_file_of_its_module() {
    let mut own = Crate::new("app");
    add_file(&mut own, "file-path-0", "src/main.rs");
    add_file(&mut own, "shapes::file-path-0", "src/\u{AC00} \"b\\.rs");
    let other = add_file(&mut own, "other::file-path-0", "src/other.rs");
    let names = ["plain", "shapes::area", "shapes::round::impl-Shape::area"];
    let mut functions: Vec<u64> = names
        .iter()
        .map(|name| own.function(name, finish(taking_one())))
        .collect();
    // A position says itself which file it is in.
    let mut it = taking_one();
    let file = file_in(&mut it, other);
    let statements = check(&mut it, copy(0), &file, number(3, 1));
    it.function.body.extend(statements);
    functions.push(own.function("shapes::elsewhere", finish(it)));
    let modules = modules_of("files", own, &functions);
    let found = read_all(&modules);
    let file = |name: &str| found[name].file.as_str();
    assert_eq!(file("app::plain"), "src/main.rs");
    let escaped = "src/\\EA\\B0\\80 \\22b\\5C.rs";
    assert_eq!(file("app::shapes::area"), escaped);
    assert_eq!(file("app::shapes::round::impl-Shape::area"), escaped);
    assert_eq!(file("app::shapes::elsewhere"), "src/other.rs");
    assert_eq!(found["app::shapes::elsewhere"].places(), [(3, 1)]);
    // MIR of a crate that isn't in the dialect of Rust has no files.
    assert_eq!(file("core::panicking::failed_operator_at"), "core");
    accepted("files", &modules);
}

/// LLVM holds columns in 16 bits, and refuses text with more.
#[test]
fn a_column_that_is_too_large_is_left_out() {
    let mut own = Crate::new("app");
    let file = add_file(&mut own, "file-path-0", "src/main.rs");
    let mut it = taking_one();
    let file = file_in(&mut it, file);
    for at in [number(5, 65535), number(6, 65536), number(7, 1 << 32)] {
        let statements = check(&mut it, copy(0), &file, at);
        it.function.body.extend(statements);
    }
    let checked = own.function("checked", finish(it));
    let modules = modules_of("columns", own, &[checked]);
    let found = read_all(&modules);
    assert_eq!(found["app::checked"].places(), [(5, 65535), (6, 0), (7, 0)]);
    accepted("columns", &modules);
}

/// Has both compilers read these modules at both levels, with no warning.
fn accepted(name: &str, modules: &[PathBuf]) {
    let output = folder(&format!("debug-{name}-objects"));
    for level in ["-O1", "-O3"] {
        for (compiler, clang) in [
            ("apple", apple_clang as support::Clang),
            ("llvm", llvm_clang),
        ] {
            let folder = output.join(format!("{compiler}{level}"));
            objects(&folder, modules, clang, level);
        }
    }
}

/// LLVM drops where the program's own code is from if it puts that into the function that the runtime calls.
#[test]
fn main_stays_a_function_of_its_own() {
    let text = text_of(&modules_of("main", Crate::new("app"), &[]));
    let start = text.split("define i8 @rattle_main()").nth(1).unwrap();
    let call = start.lines().nth(1).unwrap();
    assert!(call.contains("app::main\"() noinline"), "{call}");
}

#[test]
fn a_damaged_path_is_refused() {
    let word = |bits: u128| initial::scalar(ty::u64(), bits);
    let cases = [
        // This says that it has 9 bytes, and has 7.
        ("short", ty::u64(), word(9)),
        ("text", ty::u64(), word(0xff01)),
        ("type", ty::u32(), initial::scalar(ty::u32(), 0)),
    ];
    for (name, ty_of_word, word) in cases {
        let mut own = Crate::new("app");
        let terms = [term::array(ty_of_word, 1)];
        let initial = initial::aggregate(ty::term(0), 0, &[word]);
        own.statics("file-path-0", &terms, ty::term(0), initial, false);
        own.function("main", Builder::new(&[], ty::u8()).done());
        let (output, _) = translate(&format!("debug-damaged-{name}"), "app", &[own.file()]);
        assert_eq!(output.status.code(), Some(1), "{name}");
        let said = String::from_utf8_lossy(&output.stderr);
        let expected = "in `app::file-path-0`: this isn't the path of a file";
        assert!(said.contains(expected), "{name}: {said}");
    }
}
