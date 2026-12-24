//! What the official build says of the proofs: the libraries of the logic, and how each crate of the standard library is proved.

use crate::prove::build_file::{Call, Value, calls};
use std::fs;
use std::path::{Path, PathBuf};
use vrc::files::cannot;
use vrc::manifest::STANDARD_LIBRARY;
use vrc::pins::{official_sources, reference_pack};

/// The logic that each crate is proved in.
pub const LOGIC: &str = "logic";

/// The same with what only the verdict of a program needs.
pub const PROGRAM_LOGIC: &str = "linux_logic";

/// The library that the official build makes of the model of x86. The reference pack has it.
const CALL_TABLE: &str = "logic/linux/table";

/// The folder of a crate or of a library with its modules.
const SOURCES: &str = "src";

/// The official sources and the reference pack of this computer.
pub struct Official {
    /// The folder that all paths in the build files are from
    pub sources: PathBuf,
    pack: PathBuf,
}

/// A library of the logic.
pub struct LogicLibrary {
    /// The name that proofs import it by
    pub name: String,
    /// The folder with its modules
    pub folder: PathBuf,
}

/// How a crate of the standard library is proved.
pub struct Setting {
    /// The name of the crate
    pub name: &'static str,
    /// The crates that it uses directly, in the order of the library
    pub dependencies: Vec<&'static str>,
    /// The modules of which only what other modules use is proved
    pub unproved: Vec<String>,
    /// The deepest nesting of types that its theorem is for. It also holds for all that is deeper.
    pub type_depth: Option<u32>,
    /// Whether a verdict may take only the part of the crate that it reaches
    pub is_sliced: bool,
    /// Whether its proofs need more memory than most
    pub is_large: bool,
    /// Whether its constants need the layouts of the crates that it uses
    pub needs_layouts: bool,
}

impl Official {
    /// Finds them in the home folder of a user.
    pub fn find(home: &str) -> Result<Self, String> {
        let there = |folder: PathBuf, script: &str| {
            if folder.is_dir() {
                Ok(folder)
            } else {
                Err(format!(
                    "there is no {}. To get it, run: node chain/{script}",
                    folder.display()
                ))
            }
        };
        Ok(Official {
            sources: there(official_sources(home), "fetch.ts")?.join("rattle"),
            pack: there(reference_pack(home), "pack.ts")?,
        })
    }

    /// The libraries of one of the logics, each after those that it imports.
    pub fn logic(&self, name: &str) -> Result<Vec<LogicLibrary>, String> {
        let path = self.sources.join("bazel/BUILD.bazel");
        let rules = read(&path)?;
        let checker = read(&self.sources.join("antt/BUILD.bazel"))?;
        let wrong = |problem: &str| cannot("use", &path, format!("`{name}` {problem}"));
        let (mut levels, mut next) = (Vec::new(), Some(name.to_string()));
        while let Some(name) = next {
            let rule = rules.iter().find(|call| call.declares("logic", &name));
            let rule = rule.ok_or_else(|| wrong("needs a logic that isn't there"))?;
            next = match rule.get("base") {
                None => None,
                // Each base has fewer libraries, unless there is a circle.
                Some(_) if levels.len() == rules.len() => return Err(wrong("is its own base")),
                Some(Value::Text(label)) if label.starts_with(':') => Some(label[1..].to_string()),
                Some(_) => return Err(wrong("has a base in another file")),
            };
            let Some(Value::Pairs(own)) = rule.get("libraries") else {
                return Err(wrong("has no list of libraries"));
            };
            levels.push(own.clone());
        }
        let library = |(label, name)| {
            let (Value::Text(label), Value::Text(name)) = (label, name) else {
                return Err(wrong("has a library that isn't named"));
            };
            let folder = self.library_folder(&label, &checker);
            let folder =
                folder.ok_or_else(|| wrong(&format!("has the unknown library {label}")))?;
            Ok(LogicLibrary { name, folder })
        };
        levels.into_iter().rev().flatten().map(library).collect()
    }

    /// The folder with the modules of a library that is named as in `//logic/types` or `//antt:std`.
    fn library_folder(&self, label: &str, checker: &[Call]) -> Option<PathBuf> {
        let label = label.strip_prefix("//")?;
        let folder = if label == CALL_TABLE {
            self.pack.join("call-table")
        } else if let Some(name) = label.strip_prefix("antt:") {
            let mut own = checker.iter();
            let own = own.find(|call| call.declares("antt_own_library", name))?;
            match own.get("folder")? {
                Value::Text(folder) => self.sources.join("antt").join(folder),
                _ => return None,
            }
        } else {
            self.sources.join(label)
        };
        Some(folder.join(SOURCES))
    }

    /// How each crate of the standard library is proved, each after those that it depends on.
    pub fn settings(&self) -> Result<Vec<Setting>, String> {
        let setting = |name: &'static str| {
            let path = self.sources.join(format!("library/{name}/BUILD.bazel"));
            let rules = read(&path)?;
            let mut own = rules.iter();
            let own = own.find(|call| call.declares("rattle_library", name));
            let setting = own.ok_or_else(|| "it has no such crate".to_string());
            let setting = setting.and_then(|own| read_setting(name, own));
            setting.map_err(|problem| cannot("use", &path, problem))
        };
        STANDARD_LIBRARY.into_iter().map(setting).collect()
    }
}

/// The path of the root module of a crate of the standard library, from the official sources.
pub fn root_of(name: &str) -> String {
    format!("library/{name}/{SOURCES}/lib.rt")
}

fn read(path: &Path) -> Result<Vec<Call>, String> {
    let text = fs::read_to_string(path).map_err(|error| cannot("read", path, error))?;
    calls(&text).map_err(|problem| cannot("read", path, problem))
}

fn read_setting(name: &'static str, own: &Call) -> Result<Setting, String> {
    let mut setting = Setting {
        name,
        dependencies: Vec::new(),
        unproved: Vec::new(),
        type_depth: None,
        is_sliced: false,
        is_large: false,
        needs_layouts: false,
    };
    let (mut uses_core, mut labels) = (true, Vec::new());
    for (field, value) in &own.arguments {
        // A field that this leaves out would change what is proved, so there is none.
        match (field.as_str(), value) {
            ("name", _) => {}
            ("large", Value::Flag(flag)) => setting.is_large = *flag,
            ("sliced", Value::Flag(flag)) => setting.is_sliced = *flag,
            ("const_eval", Value::Flag(flag)) => setting.needs_layouts = *flag,
            ("uses_core", Value::Flag(flag)) => uses_core = *flag,
            ("needs_type_depth", Value::Number(depth)) => setting.type_depth = Some(*depth),
            ("unproved", value) => setting.unproved = texts(value)?,
            ("deps", value) => labels = texts(value)?,
            _ => return Err(format!("this vrc doesn't know its field `{field}`")),
        }
    }
    let is_used = |other: &&str| {
        let label = format!("//library/{other}");
        labels.contains(&label) || uses_core && *other == "core"
    };
    setting.dependencies = STANDARD_LIBRARY.into_iter().filter(is_used).collect();
    if setting.dependencies.len() != labels.len() + usize::from(uses_core) {
        return Err(format!(
            "it depends on crates that aren't in the standard library: {}",
            labels.join(", ")
        ));
    }
    Ok(setting)
}

fn texts(value: &Value) -> Result<Vec<String>, String> {
    let text = |value: &Value| match value {
        Value::Text(text) => Some(text.clone()),
        _ => None,
    };
    let all = match value {
        Value::List(values) => values.iter().map(text).collect(),
        _ => None,
    };
    all.ok_or_else(|| format!("{value:?} is no list of names"))
}
