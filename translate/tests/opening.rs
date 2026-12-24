//! What it costs to find out which type a table is of, where a trait has a few types and where it has many.
//!
//! The clock only runs with `cargo test --release -p translate --test opening -- --nocapture`, since that takes long.

mod support;

use std::path::{Path, PathBuf};
use std::process::Command;
use support::bodies::{Crate, Impl};
use support::build::{Builder, choosing, crate_with_harness};
use support::encode::{
    Code, WRAPPING, binary, constant, copy, element, from_table, function, import, initial, known,
    method, place, rvalue, statement, term, ty,
};

/// How many types each trait has.
const COUNTS: [u64; 4] = [5, 16, 200, 1000];

/// How many values are used in turn. All traits have as many of these, so that the processor has as much to
/// guess for each.
const IN_TURN: u64 = 5;

/// How often the program starts for a measurement, how many runs are timed then, and how often each run uses a
/// value of each trait. That makes 200 million uses for each trait.
const STARTS: usize = 20;
const TURNS: usize = 10;
const USES: u64 = 1_000_000;

fn u64_of(number: u64) -> Code {
    constant(ty::u64(), number)
}

fn wrapping(it: &mut Builder, op: fn(u8) -> Code, a: Code, b: Code) -> Code {
    it.set(ty::u64(), rvalue::binary(op(WRAPPING), ty::u64(), a, b))
}

/// The method of each type multiplies by a number of its own. These are large enough that no compiler can add a
/// few multiples in place of that, which would make some methods faster than others.
fn factor(own: u64) -> u64 {
    0x6789_abcd + 2 * own
}

/// What the method of a type makes of a number.
fn result(own: u64, number: u64) -> u64 {
    number.wrapping_mul(factor(own)).wrapping_add(own)
}

/// How code gets from a table to what is its type's own.
#[derive(Clone, Copy, Debug)]
enum Way {
    /// It opens the table, and calls a function with the type that it then knows.
    Opened,
    /// It calls a method that has a generic parameter of its own.
    Generic,
}

const WAYS: [Way; 2] = [Way::Opened, Way::Generic];

/// A trait with this many types, and a function that takes a `dyn` of it, as its two words, and a number. Gives
/// the id of that function.
fn add_trait(own: &mut Crate, name: &str, count: u64, way: Way) -> u64 {
    let trait_id = own.id(name);
    // No compiler makes one of these a part of another.
    let hints = [false, true, false];
    for number in 0..count {
        // A value of the type is the number that is added.
        let mut it = Builder::new(&[ty::raw(), ty::u64()], ty::u64());
        it.function.hints = hints;
        it.function.generics = u32::from(matches!(way, Way::Generic));
        let product = wrapping(&mut it, binary::mul, copy(1), u64_of(factor(number)));
        let value = it.set(ty::u64(), rvalue::load(place(copy(0), ty::u64(), &[])));
        let sum = wrapping(&mut it, binary::add, product, value);
        let own_method = own.function(&format!("{name}_method{number}"), it.give(sum));
        let value = initial::scalar(ty::u64(), number.into());
        own.statics(
            &format!("{name}_VALUE{number}"),
            &[],
            ty::u64(),
            value,
            false,
        );
        let it = Impl {
            trait_id,
            terms: vec![term::of(ty::u64())],
            parts: vec![0],
            methods: vec![(own_method, vec![])],
            ..Impl::default()
        };
        own.implement(&format!("{name}{number}"), it);
    }
    let mut user = Builder::new(&[ty::raw(), ty::non_null(), ty::u64()], ty::u64());
    user.function.hints = hints;
    let operands = [copy(0), copy(2)];
    let found = user.variable(ty::u64());
    let using = match way {
        Way::Opened => {
            let called = method(known(0), trait_id, 0, &[]);
            let inner = [statement::call(found, called, &operands)];
            statement::with_witness(copy(1), trait_id, &[], &[], &inner)
        }
        Way::Generic => {
            let own = user.term(term::of(ty::u8()));
            let called = method(from_table(copy(1)), trait_id, 0, &[known(own)]);
            statement::call(found, called, &operands)
        }
    };
    user.add(using);
    own.function(&format!("{name}_user"), user.give(copy(found)))
}

/// A `dyn` with a value of one of a trait's types.
fn value_of(it: &mut Builder, name: &str, number: u64) -> [Code; 2] {
    let path = |what: &str| support::encode::id(&format!("opening::{name}{what}{number}"));
    let witness = it.term(term::witness(path(""), &[]));
    let data = it.set(ty::raw(), rvalue::static_pointer(path("_VALUE")));
    [data, it.set(ty::non_null(), rvalue::table_pointer(witness))]
}

/// Uses a value of each type once, and tells the harness what the methods gave.
fn each_once(name: &str, user: u64, count: u64) -> Builder {
    let mut it = Builder::new(&[], ty::u8());
    for number in 0..count {
        let [data, table] = value_of(&mut it, name, number);
        let operands = [data, table, u64_of(1000)];
        let found = it.call(ty::u64(), function(user, &[]), &operands);
        it.report(found);
    }
    it
}

/// Uses some values again and again, and tells the harness how many nanoseconds that took.
fn many_times(it: &mut Builder, name: &str, user: u64, count: u64) {
    let words = it.ty(term::array(ty::raw(), 2 * IN_TURN));
    let all: Vec<Code> = (0..IN_TURN)
        .flat_map(|number| value_of(it, name, number * count / IN_TURN))
        .collect();
    let all = it.set(words.clone(), rvalue::construct(words.clone(), 0, &all));
    let [at, data, table] = [(); 3].map(|()| it.variable(ty::raw()));
    let [left, turn, number] = [(); 3].map(|()| it.variable(ty::u64()));
    let is_last = it.variable(ty::boolean());
    let calculate = |op: Code, a: u32, b: u64| rvalue::binary(op, ty::u64(), copy(a), u64_of(b));
    let word = || rvalue::load(place(copy(at), words.clone(), &[element(copy(turn))]));
    let next = || statement::assign(turn, calculate(binary::add(WRAPPING), turn, 1));
    let round = [
        statement::assign(data, word()),
        next(),
        statement::assign(table, word()),
        next(),
        // What one gives, the next gets. So none of them starts before the last is done.
        statement::call(
            number,
            function(user, &[]),
            &[copy(data), copy(table), copy(number)],
        ),
        statement::assign(is_last, calculate(binary::equal(), turn, 2 * IN_TURN)),
        statement::cond(
            copy(is_last),
            &[statement::assign(turn, rvalue::operand(u64_of(0)))],
            &[],
        ),
        statement::assign(left, calculate(binary::sub(WRAPPING), left, 1)),
        statement::assign(is_last, calculate(binary::equal(), left, 0)),
        statement::cond(copy(is_last), &[statement::exit(1)], &[]),
    ];
    for (local, start) in [(left, USES), (turn, 0), (number, 1)] {
        it.add(statement::assign(local, rvalue::operand(u64_of(start))));
    }
    let now = |it: &mut Builder| it.call(ty::u64(), function(import("now"), &[]), &[]);
    let start = now(it);
    let inner = [
        statement::store(place(copy(at), words.clone(), &[]), all),
        statement::repeat(&round),
    ];
    let block = statement::block(&[statement::with_storage(at, words, &inner)]);
    it.add(block);
    let end = now(it);
    let taken = wrapping(it, binary::sub, end, start);
    it.report(taken);
    it.report(copy(number));
}

/// The program, and how the harness chooses what it does. For each way there is a case for each number of types,
/// which uses a value of each once. The next uses values of all these traits many times, one trait after the
/// other.
fn program(name: &str, level: &str) -> PathBuf {
    let mut own = crate_with_harness("opening");
    let mut cases = Vec::new();
    for way in WAYS {
        let mut times = Builder::new(&[], ty::u8());
        for count in COUNTS {
            let name = format!("{way:?}{count}of");
            let user = add_trait(&mut own, &name, count, way);
            let once = each_once(&name, user, count).done();
            cases.push(own.function(&format!("case{}", cases.len()), once));
            many_times(&mut times, &name, user, count);
        }
        cases.push(own.function(&format!("case{}", cases.len()), times.done()));
    }
    own.function("main", choosing(&cases));
    let mut modules = support::modules(name, "opening", &[own.file()]);
    let folder = support::folder(&format!("{name}-executable"));
    // The harness wants the program of another test too.
    let unprobed = folder.join("unprobed.c");
    std::fs::write(
        &unprobed,
        "unsigned char unprobed_main(void) { return 0; }\n",
    )
    .unwrap();
    modules.push(unprobed);
    let executable = folder.join("opening");
    support::link("harness.c", &modules, level, &executable);
    executable
}

/// The numbers that a program reports, in each of these cases.
fn run(executable: &Path, cases: &[&str]) -> Vec<Vec<u64>> {
    let output = Command::new(executable).args(cases).output().unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    let numbers = |line: &str| -> Vec<u64> {
        let numbers = line
            .strip_suffix(" exit 0")
            .unwrap_or_else(|| panic!("{text}"));
        numbers
            .split_whitespace()
            .map(|word| word.parse().unwrap())
            .collect()
    };
    text.lines().map(numbers).collect()
}

#[test]
fn each_value_is_of_its_own_type() {
    for level in ["-O1", "-O3"] {
        let executable = program(&format!("opening-each{level}"), level);
        let right = [COUNTS, COUNTS].concat().into_iter().map(|count| {
            let all = (0..count).map(|own| result(own, 1000));
            all.collect::<Vec<_>>()
        });
        let found = run(&executable, &["0", "1", "2", "3", "5", "6", "7", "8"]);
        assert!(right.eq(found), "{level}");
    }
}

/// How long one use takes for each number of types, in nanoseconds, and how many times as long as for the first.
///
/// The cores of the computer differ in speed, and other programs run on them too. So the times that are compared are
/// always those of a run on one core, right after each other. The middle one of many such ratios is taken. The
/// program is also started again and again, since the processor's guesses depend on where the system puts the
/// code.
fn times(executable: &Path, case: &str) -> ([f64; COUNTS.len()], [f64; COUNTS.len()]) {
    let mut runs = Vec::new();
    for _ in 0..STARTS {
        for numbers in run(executable, &[case].repeat(TURNS)) {
            // After each time is what the last method gave.
            runs.push([0, 1, 2, 3].map(|own| numbers[2 * own] as f64 / USES as f64));
        }
    }
    let middle = |of: &dyn Fn(&[f64; COUNTS.len()]) -> f64| {
        let mut all: Vec<f64> = runs.iter().map(of).collect();
        all.sort_by(f64::total_cmp);
        all[all.len() / 2]
    };
    let own = [0, 1, 2, 3];
    (
        own.map(|own| middle(&|run| run[own])),
        own.map(|own| middle(&|run| run[own] / run[0])),
    )
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "it takes long, so it is only measured with `--release`"
)]
fn many_types_cost_no_more_than_few() {
    let executable = program("opening-times", "-O3");
    let [opened, generic] = WAYS.map(|way| {
        let (times, ratios) = times(&executable, if let Way::Opened = way { "4" } else { "9" });
        for ((count, time), ratio) in COUNTS.into_iter().zip(times).zip(ratios) {
            println!("{way:?}: {time:.3} ns with {count} types, {ratio:.3} times the first");
        }
        (times, ratios)
    });
    let is_close = |ratio: f64| (ratio - 1.0).abs() < 0.1;
    // This way takes the address of the method from a list, by the table's number. The code is the same for any
    // count.
    assert!(generic.1.into_iter().all(is_close));
    // The jump of a `switch` goes by a list too. But LLVM makes two or three comparisons in place of that if there
    // are only a few arms. These take less than any jump by a list, so the ratio to the fewest types is larger
    // than 1.1: it is only printed. What must not grow is the cost from many types to five times as many.
    let [_, _, many, most] = opened.0;
    assert!(is_close(most / many));
}
