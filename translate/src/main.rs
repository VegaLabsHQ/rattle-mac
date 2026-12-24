mod arith;
mod emit;
#[allow(dead_code)]
mod file;
#[allow(dead_code)]
mod mir;
mod types;

use mir::*;
use std::result::Result;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

fn walk(body: &Body, f: &mut impl FnMut(&Statement)) {
    for s in body {
        f(s);
        match s {
            Statement::WithStorage(_, _, b) | Statement::WithWitness(_, _, _, _, b) | Statement::Block(b) | Statement::Loop(b) => walk(b, f),
            Statement::Cond(_, a, b) => { walk(a, f); walk(b, f) }
            Statement::Switch(_, arms, b) => { arms.iter().for_each(|a| walk(&a.body, f)); walk(b, f) }
            _ => {}
        }
    }
}

fn kind(debug: String) -> String { debug.split(['(', ' ']).next().unwrap().to_string() }

/// Translates the program whose `main` is in that crate. If `output` is a folder, it is split among files there.
/// Gives what it couldn't translate, which aborts or fails if it runs, or doesn't link.
fn ir(crate_name: &str, output: &Path, paths: &[PathBuf]) -> Result<Vec<String>, String> {
    let mut crates: Vec<file::Bodies> = Vec::new();
    for path in paths {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        crates.push(file::read(&bytes).map_err(|e| format!("{}: {} at byte {}", path.display(), e.0, e.1))?);
    }
    let program = types::Program::new(&crates);
    let main = ItemId::root(crate_name).child("main");
    if !program.functions.contains_key(&main) { return Err(format!("the crate {crate_name} has no `main`")); }
    let is_split = output.is_dir();
    let unit = emit::Unit::new(&program, is_split);
    let modules = unit.compile(main, if is_split { 8 << 20 } else { usize::MAX });
    for (index, text) in modules.iter().enumerate() {
        let path = if is_split { output.join(format!("{index:03}.ll")) } else { output.into() };
        std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(unit.problems.borrow().iter().map(|(problem, count)| format!("{count} x {problem}")).collect())
}

const USAGE: &str = "\
usage: rattlec FILE.rt [-o OUTPUT] [-O0|-O1|-O2|-O3] [--name CRATE] [--run] [--keep]

Compiles a program, with the modules beside its root, to a native executable for this Mac. No proof is checked.
  --run    run it afterwards, and keep the executable only if -o names it
  --keep   keep the LLVM IR, as OUTPUT.ll
";

fn run(command: &mut std::process::Command) -> Result<(), String> {
    let status = command.status().map_err(|e| format!("{:?}: {e}", command.get_program()))?;
    if status.success() { Ok(()) } else { Err(String::new()) }
}

/// The folder that this program is installed in has `bin/rattle` and `lib`, as `install.sh` lays them out.
fn rattlec(args: &[String]) -> Result<i32, String> {
    let (mut root, mut output, mut level, mut name, mut runs, mut keeps) = (None, None, "-O2", None, false, false);
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "-o" => output = Some(PathBuf::from(rest.next().ok_or(USAGE)?)),
            "--name" => name = Some(rest.next().ok_or(USAGE)?.clone()),
            "-O0" | "-O1" | "-O2" | "-O3" => level = arg,
            "--run" => runs = true,
            "--keep" => keeps = true,
            _ if arg.starts_with('-') || root.is_some() => return Err(USAGE.into()),
            _ => root = Some(PathBuf::from(arg)),
        }
    }
    let root = root.ok_or(USAGE)?;
    let name = name.unwrap_or_else(|| {
        let stem = |p: &Path| p.file_stem().map(|s| s.to_string_lossy().into_owned());
        // A package's root is `NAME/src/main.rt`.
        let own = stem(&root).unwrap_or_default();
        let package = (own == "main").then(|| root.canonicalize().ok()?.parent()?.parent().and_then(stem)).flatten();
        package.unwrap_or(own).replace('-', "_")
    });
    let home = std::env::current_exe().and_then(|p| p.canonicalize()).map_err(|e| e.to_string())?;
    let home = home.parent().and_then(Path::parent).ok_or("no folder above this program's")?.to_path_buf();
    let lib = home.join("lib");

    let temporary = std::env::temp_dir().join(format!("rattlec-{}", std::process::id()));
    std::fs::create_dir_all(&temporary).map_err(|e| e.to_string())?;
    let _guard = Removed(temporary.clone());
    let output = output.unwrap_or_else(|| if runs { temporary.join(&name) } else { PathBuf::from(&name) });

    let bodies = temporary.join("program.bodies");
    run(std::process::Command::new(home.join("bin/rattle")).args(["bodies", "--library-crates", LIBRARY, "--crate-name", &name, "--output"]).arg(&bodies)
        .args(["core", "std"].iter().flat_map(|c| ["--interface".into(), lib.join(format!("{c}.interface")), "--codegen-interface".into(), lib.join(format!("{c}.codegen-interface"))]))
        .arg(&root))?;
    let mut files: Vec<PathBuf> = LIBRARY.split(',').map(|c| lib.join(format!("{c}.bodies"))).collect();
    files.push(bodies);
    let text = if keeps { PathBuf::from(format!("{}.ll", output.display())) } else { temporary.join("program.ll") };
    for problem in ir(&name, &text, &files)? { eprintln!("warning: {problem}"); }
    run(std::process::Command::new("clang").args([level, "-Wno-override-module", "-mmacosx-version-min=14.4", "-Wl,-dead_strip", "-o"]).arg(&output).arg(&text).arg(lib.join("runtime.o")))?;
    if !runs { return Ok(0); }
    use std::os::unix::process::ExitStatusExt;
    let path = if output.components().count() > 1 { output.clone() } else { Path::new(".").join(&output) };
    let status = std::process::Command::new(&path).status().map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(status.code().unwrap_or_else(|| 128 + status.signal().unwrap_or(0)))
}

const LIBRARY: &str = "core,os,access,heap,global,alloc,std";

/// A folder that goes when this does.
struct Removed(PathBuf);
impl Drop for Removed { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let own = Path::new(&args[0]).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if own == "rattlec" {
        match rattlec(&args[1..]) {
            Ok(code) => std::process::exit(code),
            Err(message) => { if !message.is_empty() { eprintln!("{}", message.trim_end()); } std::process::exit(1) }
        }
    }
    if args.get(1).map(String::as_str) == Some("ir") {
        let files: Vec<PathBuf> = args[4..].iter().map(PathBuf::from).collect();
        match ir(&args[2], Path::new(&args[3]), &files) {
            Ok(problems) => return problems.iter().for_each(|p| eprintln!("{p}")),
            Err(message) => { eprintln!("{message}"); std::process::exit(1) }
        }
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (command, paths) = args.split_first().expect("usage: rattle-arm64 stats|dump FILE.bodies... or ir CRATE OUTPUT FILE.bodies...");
    let mut crates = Vec::new();
    let mut failed = 0;
    for path in paths {
        match file::read(&std::fs::read(path).unwrap()) {
            Ok(bodies) => crates.push((path, bodies)),
            Err(e) => { failed += 1; eprintln!("{path}: {} at byte {}", e.0, e.1) }
        }
    }
    if command == "dump" {
        for (_, b) in &crates {
            for f in &b.functions { println!("fn {:?} {} {:#?}\n", f.id, f.name, f.function) }
            for d in &b.declarations { println!("{:?} {} {:#?}\n", d.id, d.name, d.declaration) }
        }
        return;
    }
    let (mut functions, mut generic, mut no_body, mut statements, mut declarations) = (0, 0, 0, 0, 0);
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    let mut defined = HashSet::new();
    let mut called: HashMap<ItemId, usize> = HashMap::new();
    let mut foreign = HashSet::new();
    for (_, b) in &crates {
        declarations += b.declarations.len();
        foreign.extend(b.foreign.iter().cloned());
        for f in b.functions.iter().chain(&b.linked) {
            functions += 1;
            let Some(body) = &f.function else { no_body += 1; continue };
            defined.insert(f.id);
            generic += (body.generics.parameter_count > 0) as usize;
            if !matches!(body.entry, Entry::Start) { *seen.entry("function Coroutine".into()).or_default() += 1 }
            walk(&body.body, &mut |s| {
                statements += 1;
                let mut count = |k: String| *seen.entry(k).or_default() += 1;
                count(format!("statement {}", kind(format!("{s:?}"))));
                match s {
                    Statement::Assign(_, Rvalue::Intrinsic(i, _)) => count(match i {
                        Intrinsic::SystemCall(n) => format!("syscall {}", n.0),
                        i => format!("intrinsic {}", kind(format!("{i:?}"))),
                    }),
                    Statement::Vector(_, v) => count(format!("vector {}", kind(format!("{v:?}")))),
                    Statement::Call(_, f, _) => match f {
                        FunctionRef::Function(id, args) => {
                            *called.entry(*id).or_default() += 1;
                            if args.iter().any(|a| !matches!(a, GenericArg::Known(_))) { count("call with a run-time generic argument".into()) }
                        }
                        FunctionRef::Method(GenericArg::Known(_), ..) => count("call method of a known witness".into()),
                        FunctionRef::Method(_, _, _, own) if own.is_empty() => count("call dyn method".into()),
                        FunctionRef::Method(..) => count("call GENERIC dyn method".into()),
                        FunctionRef::Indirect(_) => count("call function pointer".into()),
                        FunctionRef::IndirectC(_) => count("call C function pointer".into()),
                    },
                    _ => {}
                }
            });
        }
    }
    println!("{} files read, {failed} failed", crates.len());
    println!("{functions} functions ({generic} generic, {no_body} with no body), {declarations} declarations, {statements} statements, {} foreign", foreign.len());
    println!("{} distinct callees, {} defined nowhere here", called.len(), called.keys().filter(|id| !defined.contains(id)).count());
    for (k, n) in seen { println!("{n:>9}  {k}") }
}
