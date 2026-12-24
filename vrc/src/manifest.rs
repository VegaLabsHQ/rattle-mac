//! `vrc.json`: a program, the crates that it is built from, and what is linked to it.
//!
//! Every field has to be there, except `sliced` and `unproved` of a crate. A field that isn't known is an error, so
//! a misspelled one is never ignored. Paths are relative to the manifest's folder.

use crate::graph::{Cycle, dependencies_first};
use crate::json::{self, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fmt;
use std::path::Path;
use translate::target;

/// The version of the format that is read here.
const FORMAT: f64 = 1.0;

/// The crates of the standard library, each after those that it depends on. A crate may depend on them,
/// but a manifest doesn't describe them.
pub const STANDARD_LIBRARY: [&str; 7] = ["core", "os", "access", "heap", "global", "alloc", "std"];

const EDITIONS: [u16; 4] = [2015, 2018, 2021, 2024];

/// A program and all that it is built from.
#[derive(Clone, Debug, PartialEq)]
pub struct Manifest {
    /// The name of the crate that is the program
    pub program: String,
    /// The kind of computer that it runs on
    pub target: Target,
    /// The oldest system that it runs on
    pub minimum_system: SystemVersion,
    /// The crates, each after those that it depends on
    pub crates: Vec<Crate>,
    /// What is linked to the crates
    pub link: Link,
    /// The foreign functions that a verdict takes as axioms: a crate, a function or `MODULE::*`
    pub axioms: Vec<String>,
}

/// A kind of computer that programs are built for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// `aarch64-macos`
    Aarch64Macos,
    /// `aarch64-ios`, for devices with iOS and iPadOS
    Aarch64Ios,
    /// `aarch64-ios-simulator`
    Aarch64IosSimulator,
}

impl Target {
    const ALL: [Target; 3] = [
        Target::Aarch64Macos,
        Target::Aarch64Ios,
        Target::Aarch64IosSimulator,
    ];

    /// The name in the manifest.
    pub fn name(self) -> &'static str {
        self.code().name
    }

    /// What `translate` has to know of it.
    pub fn code(self) -> &'static target::Target {
        match self {
            Target::Aarch64Macos => &target::AARCH64_MACOS,
            Target::Aarch64Ios => &target::AARCH64_IOS,
            Target::Aarch64IosSimulator => &target::AARCH64_IOS_SIMULATOR,
        }
    }

    /// The name by which the compiler answers what a `cfg` asks. It knows no iOS yet, which is given the answers of macOS.
    pub fn cfg_name(self) -> &'static str {
        Target::Aarch64Macos.name()
    }

    /// The oldest system that has the function with which the runtime waits.
    fn oldest_system(self) -> SystemVersion {
        let (major, minor) = match self {
            Target::Aarch64Macos => (14, 4),
            Target::Aarch64Ios | Target::Aarch64IosSimulator => (17, 4),
        };
        SystemVersion { major, minor }
    }
}

/// The version of a system, like 14.4.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SystemVersion {
    /// The number before the dot
    pub major: u16,
    /// The number after the dot
    pub minor: u16,
}

/// One crate and how it is compiled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Crate {
    /// The name that other crates use
    pub name: String,
    /// The path of the root module
    pub root: String,
    /// The crates that it uses directly, of this manifest or of the standard library
    pub dependencies: Vec<String>,
    /// The year of the Rust edition
    pub edition: u16,
    /// The features that are on
    pub features: Vec<String>,
    /// What `env!` gives, by name
    pub env: BTreeMap<String, String>,
    /// Whether `debug_assert!` checks
    pub debug_assertions: bool,
    /// Whether the crate has no `main`
    pub library: bool,
    /// Whether a verdict may take only the part of the crate that it reaches
    pub sliced: bool,
    /// The modules of which only what other modules use is proved
    pub unproved: Vec<String>,
}

/// What is linked to the crates of a program.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    /// The C, C++ and Objective-C files
    pub c: Vec<ForeignSource>,
    /// The names of the system's frameworks
    pub frameworks: Vec<String>,
    /// The paths of the static libraries
    pub archives: Vec<String>,
    /// The app that the program is put in, if any
    pub bundle: Option<Bundle>,
}

/// A file that clang compiles from its source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForeignSource {
    /// The path of the file
    pub path: String,
    /// What it is written in
    pub language: Language,
}

/// A language of clang, which the extension of a file tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    /// `.c`
    C,
    /// `.cpp`
    Cpp,
    /// `.m`
    ObjectiveC,
    /// `.mm`
    ObjectiveCpp,
}

/// An app: a folder that macOS opens as one program.
#[derive(Clone, Debug, PartialEq)]
pub struct Bundle {
    /// The name of the app
    pub name: String,
    /// The identifier of the app, like `com.example.app`
    pub identifier: String,
    /// More values for `Info.plist`, by key
    pub info: Vec<(String, Value)>,
}

/// Why a manifest can't be used. The text names the field or the crate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManifestError(String);

impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ManifestError {}

impl fmt::Display for SystemVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

impl Manifest {
    /// Reads and checks the manifest in a file.
    ///
    /// # Errors
    ///
    /// If the file can't be read, or for each reason that [`Manifest::parse`] has.
    pub fn read(file: &Path) -> Result<Self, ManifestError> {
        let in_file =
            |problem: &dyn fmt::Display| ManifestError(format!("{}: {problem}", file.display()));
        let text = std::fs::read_to_string(file).map_err(|error| in_file(&error))?;
        Self::parse(&text).map_err(|error| in_file(&error))
    }

    /// Reads and checks the text of a manifest.
    ///
    /// # Errors
    ///
    /// If the text isn't JSON, a field is missing, not known or has a wrong value, two crates have one name, a crate
    /// depends on one that isn't there, or crates depend on each other.
    pub fn parse(text: &str) -> Result<Self, ManifestError> {
        let value = json::parse(text).map_err(|error| ManifestError(error.to_string()))?;
        let mut fields = Field {
            place: String::new(),
            value,
        }
        .fields()?;

        // Another format has other fields, so this comes first.
        let format = fields.take("format")?;
        if format.value != Value::Number(FORMAT) {
            return Err(format.wrong(format!("this vrc reads only format {FORMAT}")));
        }
        fields.allow_only(&[
            "program",
            "target",
            "minimumSystem",
            "crates",
            "link",
            "axioms",
        ])?;

        let program = fields.take("program")?;
        let program_place = program.place.clone();
        let target = read_target(&fields.take("target")?)?;
        let manifest = Self {
            program: program.crate_name()?,
            target,
            minimum_system: read_system(&fields.take("minimumSystem")?, target)?,
            crates: in_build_order(fields.take("crates")?.each(read_crate)?)?,
            link: read_link(fields.take("link")?)?,
            axioms: fields.take("axioms")?.names()?,
        };
        if !manifest.crates.iter().any(|it| it.name == manifest.program) {
            return Err(ManifestError(format!(
                "{program_place}: no crate is named `{}`",
                manifest.program
            )));
        }
        Ok(manifest)
    }

    /// Fails if a program that is built of this manifest doesn't run on a Mac.
    ///
    /// # Errors
    ///
    /// If its target is another one.
    pub fn check_runs_here(&self) -> Result<(), String> {
        let (own, here) = (self.target.name(), Target::Aarch64Macos.name());
        if own == here {
            return Ok(());
        }
        Err(format!(
            "this runs only on `{here}`, and the target of the manifest is `{own}`"
        ))
    }

    /// The crate that is the program and all that it depends on, even indirectly, each after those that it depends on.
    pub fn needed_crates(&self) -> Vec<Crate> {
        self.crates_for(&self.program)
    }

    /// The crate with this name and all that it depends on, even indirectly, each after those that it depends on. None if there is
    /// no such crate.
    pub fn crates_for(&self, name: &str) -> Vec<Crate> {
        let mut names = BTreeSet::from([name]);
        for it in self.crates.iter().rev() {
            if names.contains(it.name.as_str()) {
                names.extend(it.dependencies.iter().map(String::as_str));
            }
        }
        let is_needed = |it: &&Crate| names.contains(it.name.as_str());
        self.crates.iter().filter(is_needed).cloned().collect()
    }
}

fn read_target(field: &Field) -> Result<Target, ManifestError> {
    let found = Target::ALL
        .into_iter()
        .find(|target| field.value == Value::Text(target.name().to_string()));
    found.ok_or_else(|| {
        let names = Target::ALL.map(|target| format!("\"{}\"", target.name()));
        field.wrong(format!("expected {}", names.join(" or ")))
    })
}

fn read_system(field: &Field, target: Target) -> Result<SystemVersion, ManifestError> {
    let oldest = target.oldest_system();
    let version = match &field.value {
        Value::Text(text) => text.split_once('.').and_then(|(major, minor)| {
            let version = SystemVersion {
                major: major.parse().ok()?,
                minor: minor.parse().ok()?,
            };
            // Rust also reads numbers like `+14` and `014`, which the linker would not.
            (version.to_string() == *text).then_some(version)
        }),
        _ => None,
    };
    match version {
        None => Err(field.wrong(format!("expected a version like \"{oldest}\""))),
        Some(version) if version < oldest => {
            Err(field.wrong(format!("the runtime needs at least \"{oldest}\"")))
        }
        Some(version) => Ok(version),
    }
}

fn read_crate(field: Field) -> Result<Crate, ManifestError> {
    let mut fields = field.fields()?;
    let name = fields.take("name")?.crate_name()?;
    fields.place = format!("crate `{name}`");
    fields.allow_only(&[
        "root",
        "dependencies",
        "edition",
        "features",
        "env",
        "debugAssertions",
        "library",
        "sliced",
        "unproved",
    ])?;
    if STANDARD_LIBRARY.contains(&name.as_str()) {
        return Err(ManifestError(format!(
            "{}: the standard library has this name, and is not listed",
            fields.place
        )));
    }
    Ok(Crate {
        name,
        root: fields.take("root")?.path()?,
        dependencies: fields.take("dependencies")?.names()?,
        edition: read_edition(&fields.take("edition")?)?,
        features: fields.take("features")?.names()?,
        env: read_env(fields.take("env")?)?,
        debug_assertions: fields.take("debugAssertions")?.flag()?,
        library: fields.take("library")?.flag()?,
        sliced: fields
            .take_optional("sliced")
            .map_or(Ok(false), Field::flag)?,
        unproved: fields
            .take_optional("unproved")
            .map_or(Ok(Vec::new()), Field::names)?,
    })
}

fn read_edition(field: &Field) -> Result<u16, ManifestError> {
    let edition = EDITIONS
        .into_iter()
        .find(|&year| field.value == Value::Number(f64::from(year)));
    edition.ok_or_else(|| field.wrong("expected 2015, 2018, 2021 or 2024"))
}

fn read_env(field: Field) -> Result<BTreeMap<String, String>, ManifestError> {
    let mut env = BTreeMap::new();
    for (name, value) in field.fields()?.rest {
        // The compiler takes NAME=VALUE, so such a name would set another variable.
        if name.is_empty() || name.contains('=') {
            return Err(value.wrong("this can't be the name of a variable"));
        }
        env.insert(name, value.text()?);
    }
    Ok(env)
}

fn read_link(field: Field) -> Result<Link, ManifestError> {
    let mut fields = field.fields()?;
    fields.allow_only(&["c", "frameworks", "archives", "bundle"])?;
    let bundle = fields.take("bundle")?;
    Ok(Link {
        c: fields.take("c")?.each(read_source)?,
        frameworks: fields.take("frameworks")?.names()?,
        archives: fields.take("archives")?.each(Field::path)?,
        bundle: if bundle.value == Value::Null {
            None
        } else {
            Some(read_bundle(bundle)?)
        },
    })
}

fn read_source(field: Field) -> Result<ForeignSource, ManifestError> {
    let place = field.place.clone();
    let path = field.path()?;
    let language = match Path::new(&path).extension().and_then(OsStr::to_str) {
        Some("c") => Language::C,
        Some("cpp") => Language::Cpp,
        Some("m") => Language::ObjectiveC,
        Some("mm") => Language::ObjectiveCpp,
        _ => {
            return Err(ManifestError(format!(
                "{place}: `{path}` is no .c, .cpp, .m or .mm file"
            )));
        }
    };
    Ok(ForeignSource { path, language })
}

fn read_bundle(field: Field) -> Result<Bundle, ManifestError> {
    let mut fields = field.fields()?;
    fields.allow_only(&["name", "identifier", "info"])?;
    let info = fields.take("info")?.fields()?;
    Ok(Bundle {
        name: fields.take("name")?.file_name()?,
        identifier: fields.take("identifier")?.identifier()?,
        info: info
            .rest
            .into_iter()
            .map(|(key, field)| (key, field.value))
            .collect(),
    })
}

/// Puts each crate after those that it depends on.
fn in_build_order(crates: Vec<Crate>) -> Result<Vec<Crate>, ManifestError> {
    let mut indices = BTreeMap::new();
    for (index, it) in crates.iter().enumerate() {
        if indices.insert(it.name.as_str(), index).is_some() {
            return Err(ManifestError(format!(
                "crates: two crates are named `{}`",
                it.name
            )));
        }
    }
    let mut dependencies = Vec::with_capacity(crates.len());
    for it in &crates {
        let mut own = Vec::new();
        for name in &it.dependencies {
            match indices.get(name.as_str()) {
                Some(&index) => own.push(index),
                None if STANDARD_LIBRARY.contains(&name.as_str()) => {}
                None => {
                    let problem = format!(
                        "crate `{}`: it depends on `{name}`, but no crate has that name",
                        it.name
                    );
                    return Err(ManifestError(problem));
                }
            }
        }
        dependencies.push(own);
    }
    let order = dependencies_first(&dependencies).map_err(|Cycle(nodes)| {
        let names: Vec<&str> = nodes
            .iter()
            .chain(&nodes[..1])
            .map(|&node| crates[node].name.as_str())
            .collect();
        ManifestError(format!(
            "crates: these depend on each other: {}",
            names.join(" -> ")
        ))
    })?;
    let mut crates: Vec<Option<Crate>> = crates.into_iter().map(Some).collect();
    Ok(order
        .into_iter()
        .map(|index| crates[index].take().expect("an order has each crate once"))
        .collect())
}

/// A value and where it is, for errors.
struct Field {
    place: String,
    value: Value,
}

impl Field {
    /// The error that this value is wrong.
    fn wrong(&self, problem: impl fmt::Display) -> ManifestError {
        let place = if self.place.is_empty() {
            "the manifest"
        } else {
            &self.place
        };
        ManifestError(format!("{place}: {problem}, and found {}", self.value))
    }

    fn text(self) -> Result<String, ManifestError> {
        match self.value {
            Value::Text(text) => Ok(text),
            _ => Err(self.wrong("expected a string")),
        }
    }

    fn flag(self) -> Result<bool, ManifestError> {
        match self.value {
            Value::Bool(flag) => Ok(flag),
            _ => Err(self.wrong("expected true or false")),
        }
    }

    /// A string that isn't empty.
    fn name(self) -> Result<String, ManifestError> {
        match self.value {
            Value::Text(name) if !name.is_empty() => Ok(name),
            _ => Err(self.wrong("expected a string that isn't empty")),
        }
    }

    /// The name of a file that others can see in its folder.
    fn file_name(self) -> Result<String, ManifestError> {
        let is_hidden_or_path =
            |name: &str| name.starts_with('.') || name.contains(['/', ':', '\0']);
        match self.value {
            Value::Text(name) if !name.is_empty() && !is_hidden_or_path(&name) => Ok(name),
            _ => Err(self.wrong("expected a name that a file can have")),
        }
    }

    /// The identifier of an app, by Apple's rules.
    fn identifier(self) -> Result<String, ManifestError> {
        let is_allowed = |it: char| it.is_ascii_alphanumeric() || it == '-' || it == '.';
        match self.value {
            Value::Text(name) if !name.is_empty() && name.chars().all(is_allowed) => Ok(name),
            _ => Err(self.wrong("expected an identifier like \"com.example.app\"")),
        }
    }

    /// The name of a crate. The compiler takes only an identifier, and files are named after it.
    fn crate_name(self) -> Result<String, ManifestError> {
        let is_identifier = |name: &str| {
            name.starts_with(|first: char| first.is_ascii_alphabetic() || first == '_')
                && name
                    .chars()
                    .all(|it| it.is_ascii_alphanumeric() || it == '_')
                && !matches!(name, "_" | "crate" | "self" | "Self" | "super" | "extern")
        };
        match self.value {
            Value::Text(name) if is_identifier(&name) => Ok(name),
            _ => Err(self.wrong("expected the name of a crate, which is an identifier")),
        }
    }

    /// A path from the manifest's folder. With an absolute one, the same sources in another folder would give another
    /// program, since the compiler writes the paths of sources into it.
    fn path(self) -> Result<String, ManifestError> {
        match self.value {
            Value::Text(path) if !path.is_empty() && Path::new(&path).is_relative() => Ok(path),
            _ => Err(self.wrong("expected a path that is relative to the manifest's folder")),
        }
    }

    fn each<T>(
        self,
        read: impl Fn(Field) -> Result<T, ManifestError>,
    ) -> Result<Vec<T>, ManifestError> {
        let Value::List(values) = self.value else {
            return Err(self.wrong("expected a list"));
        };
        let fields = values.into_iter().enumerate();
        fields
            .map(|(index, value)| {
                read(Field {
                    place: format!("{}[{index}]", self.place),
                    value,
                })
            })
            .collect()
    }

    /// A list of names, each only once.
    fn names(self) -> Result<Vec<String>, ManifestError> {
        let place = self.place.clone();
        let names = self.each(Field::name)?;
        for (index, name) in names.iter().enumerate() {
            if names[..index].contains(name) {
                return Err(ManifestError(format!("{place}: `{name}` is listed twice")));
            }
        }
        Ok(names)
    }

    fn fields(self) -> Result<Fields, ManifestError> {
        let Value::Object(fields) = self.value else {
            return Err(self.wrong("expected an object"));
        };
        let prefix = if self.place.is_empty() {
            String::new()
        } else {
            format!("{}.", self.place)
        };
        let rest = fields
            .into_iter()
            .map(|(name, value)| {
                (
                    name.clone(),
                    Field {
                        place: format!("{prefix}{name}"),
                        value,
                    },
                )
            })
            .collect();
        Ok(Fields {
            place: self.place,
            rest,
        })
    }
}

/// The fields of an object that haven't been taken yet.
struct Fields {
    place: String,
    rest: Vec<(String, Field)>,
}

impl Fields {
    fn take_optional(&mut self, name: &str) -> Option<Field> {
        let index = self.rest.iter().position(|(other, _)| other == name)?;
        Some(self.rest.remove(index).1)
    }

    fn take(&mut self, name: &str) -> Result<Field, ManifestError> {
        self.take_optional(name)
            .ok_or_else(|| self.problem(&format!("the field `{name}` is missing")))
    }

    /// Fails if a field that is left has none of these names.
    fn allow_only(&self, names: &[&str]) -> Result<(), ManifestError> {
        match self
            .rest
            .iter()
            .find(|(name, _)| !names.contains(&name.as_str()))
        {
            Some((name, _)) => {
                Err(self.problem(&format!("there is no field `{name}` in this format")))
            }
            None => Ok(()),
        }
    }

    fn problem(&self, problem: &str) -> ManifestError {
        let place = if self.place.is_empty() {
            "the manifest"
        } else {
            &self.place
        };
        ManifestError(format!("{place}: {problem}"))
    }
}
