//! What a proof here says, and what stands behind the rest.
//!
//! A theorem and a verdict are about MIR. That the translator, clang, the linker and the runtime keep its meaning isn't proved
//! but tested, by the judge. When all items of a tier pass, `judge/run.ts` writes into the toolchain which commit that was and
//! what the programs of the toolchain were, so a result is never told of others.

use std::fs;
use std::path::Path;
use vrc::files::hash;
use vrc::json::{Value, parse};
use vrc::toolchain::Toolchain;

/// The words that go with everything that is proved here.
pub const STATEMENT: &str = "proved to MIR; tested below it";

/// The file in a toolchain with the last result of the judge for it.
const RESULT: &str = "judged.json";

/// The number of a result is the start of its commit.
const DIGITS: usize = 12;

/// The words with the number of the judge's result for this program and its compiler.
pub fn statement(toolchain: &Toolchain) -> String {
    match result_of(toolchain) {
        Some(result) => format!("{STATEMENT} (judge result {result})"),
        None => format!("{STATEMENT} (the judge has no result for this vrc and its compiler)"),
    }
}

fn result_of(toolchain: &Toolchain) -> Option<String> {
    let bin = toolchain.compiler.path.parent()?;
    let text = fs::read_to_string(bin.parent().map(|it| it.join(RESULT))?).ok()?;
    let Value::Object(fields) = parse(&text).ok()? else {
        return None;
    };
    let field = |name: &str| match fields.iter().find(|(own, _)| own == name) {
        Some((_, Value::Text(text))) => Some(text.as_str()),
        _ => None,
    };
    let is_same = field("compiler")? == toolchain.compiler.hash
        && field("vrc")? == hash(Path::new(&bin.join("vrc"))).ok()?;
    let commit = field("commit")?.get(..DIGITS)?;
    is_same.then_some(format!("{commit}, {}", field("tier")?))
}
