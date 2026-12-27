//! Writes `.bodies` files by hand, from the official format.

use super::encode::{Code, Put, copy, function, id, initial, node, statement, term, ty};

/// A crate that is being written.
#[derive(Clone)]
pub struct Crate {
    pub name: String,
    /// The hash of the compiler that is said to have written it.
    pub compiler: String,
    /// What kind of file it is said to be.
    pub kind: String,
    pub max_type_depth: u32,
    /// The hash of what the crate is, which changes when the crate does.
    pub hash: u64,
    /// The names and hashes of the crates that it was compiled with.
    pub used: Vec<(String, u64)>,
    functions: Vec<Vec<u8>>,
    /// The same functions as a program that was checked has them, with nothing but their MIR
    checked: Vec<Vec<u8>>,
    declarations: Vec<Vec<u8>>,
    foreign: Vec<String>,
    /// The ids of the functions that call C, and of all records
    crossed: Vec<u64>,
    linked: Vec<Vec<u8>>,
}

/// A function that is being written.
#[derive(Clone, Default)]
pub struct Function {
    /// How many generic parameters it has.
    pub generics: u32,
    pub terms: Vec<Code>,
    pub parameters: Vec<Code>,
    pub result: Code,
    pub variables: Vec<Code>,
    /// Where a coroutine finds the label that it goes on from. Without it, this is a plain function.
    pub resume: Option<(Code, u32, u32)>,
    pub body: Vec<Code>,
    /// Its attributes: `inline`, then whether that insists, and `cold`.
    pub hints: [bool; 3],
}

impl Put for Function {
    fn put(&self, out: &mut Vec<u8>) {
        self.generics.put(out);
        self.terms.put(out);
        self.parameters.put(out);
        self.result.put(out);
        self.variables.put(out);
        match &self.resume {
            None => out.push(0),
            Some((place, local, count)) => node(1, &[place, local, count]).put(out),
        }
        self.body.put(out);
    }
}

/// How a type's values are laid out. The default is what a type has with no `repr`.
#[derive(Clone)]
pub struct Repr {
    pub orders: Vec<Vec<u32>>,
    pub discriminants: Vec<i64>,
    pub tag: Option<u8>,
    pub align: u64,
    pub valid: Option<(u64, u64)>,
    pub hides_niche: bool,
}

impl Default for Repr {
    fn default() -> Self {
        Repr {
            orders: Vec::new(),
            discriminants: Vec::new(),
            tag: None,
            align: 1,
            valid: None,
            hides_niche: false,
        }
    }
}

/// An impl that is being written.
#[derive(Clone, Default)]
pub struct Impl {
    pub trait_id: u64,
    pub generics: u32,
    pub terms: Vec<Code>,
    /// Its associated types, by the terms that they are.
    pub parts: Vec<u32>,
    pub constants: Vec<Code>,
    /// Its methods, each a function and its generic arguments.
    pub methods: Vec<(u64, Vec<u32>)>,
}

/// How a function is at the border with C, by the number in its record.
pub mod role {
    pub const IMPORT: u8 = 0;
    pub const SHIM_IMPORT: u8 = 1;
    pub const CALL_OF_POINTER: u8 = 2;
    pub const ENTRY: u8 = 3;
    pub const THREAD_END: u8 = 4;
}

/// What a file says of a function at the border with C.
#[derive(Clone, Default)]
pub struct Crossing {
    /// The path of the function.
    pub path: String,
    pub role: u8,
    /// The name that C knows it by.
    pub symbol: Option<String>,
    /// The function. Its body is no part of the record.
    pub header: Function,
    /// Whether each parameter is a slice.
    pub slices: Vec<bool>,
}

impl Crossing {
    /// An import of a function that has the same name in C, and takes and gives these.
    pub fn import(name: &str, parameters: &[Code], result: Code) -> Self {
        Crossing {
            path: name.into(),
            role: role::IMPORT,
            symbol: Some(name.into()),
            header: Function {
                parameters: parameters.to_vec(),
                result,
                ..Function::default()
            },
            slices: vec![false; parameters.len()],
        }
    }

    /// The function with this path, which C can call. It may have a name of its own in C.
    pub fn entry(path: &str, function: &Function, symbol: Option<&str>) -> Self {
        Crossing {
            path: path.into(),
            role: role::ENTRY,
            symbol: symbol.map(str::to_string),
            slices: vec![false; function.parameters.len()],
            header: Function {
                variables: vec![],
                body: vec![],
                ..function.clone()
            },
        }
    }

    /// The record, as a constant has it.
    pub fn record(&self) -> Vec<u8> {
        let mut out = text(&self.path);
        self.role.put(&mut out);
        self.symbol.is_some().put(&mut out);
        out.extend(self.symbol.iter().flat_map(|name| text(name)));
        out.extend(counted(&bytes_of(&self.header)));
        (self.slices.len() as u32).put(&mut out);
        self.slices.iter().for_each(|it| it.put(&mut out));
        [&id(&self.path).to_le_bytes()[..], &with_checksum(out)].concat()
    }
}

/// A number of 4 bytes and then these bytes.
fn counted(bytes: &[u8]) -> Vec<u8> {
    let mut out = (bytes.len() as u32).to_le_bytes().to_vec();
    out.extend_from_slice(bytes);
    out
}

fn text(name: &str) -> Vec<u8> {
    let mut out = Vec::new();
    (name.len() as u32).put(&mut out);
    out.extend_from_slice(name.as_bytes());
    out
}

fn bytes_of(value: &dyn Put) -> Vec<u8> {
    let mut out = Vec::new();
    value.put(&mut out);
    out
}

/// The id and the path of an item, and its MIR.
fn named(path: &str, packed: &[u8]) -> Vec<u8> {
    let mut out = id(path).to_le_bytes().to_vec();
    out.extend(text(path));
    out.extend(counted(packed));
    out
}

/// A function as a file has it. The first two parts that not every function has are its header, which is the
/// function with no body, and how large it is.
fn defined(path: &str, function: &Function, has_all: bool) -> Vec<u8> {
    let mut out = id(path).to_le_bytes().to_vec();
    out.extend(text(path));
    has_all.put(&mut out);
    if has_all {
        let header = Function {
            body: Vec::new(),
            ..function.clone()
        };
        out.extend(counted(&bytes_of(&header)));
    }
    true.put(&mut out);
    out.extend(counted(&bytes_of(function)));
    function.hints.iter().for_each(|hint| hint.put(&mut out));
    has_all.put(&mut out);
    if has_all {
        out.extend_from_slice(&77u32.to_le_bytes());
    }
    out.extend_from_slice(&3u32.to_le_bytes()); // How deeply its loops nest.
    out.extend(counted(b"what it refers to"));
    out
}

/// The hash at the end of each part of a file, written from its description and not from the translator's.
pub fn checksum(bytes: &[u8]) -> [u8; 8] {
    const STATE: u64 = 0x8f3a_d52c_69e4_1b7d;
    const WORD: u64 = 0xd6b1_4c93_7e25_a8f7;
    let mix = |state: u64, word: u64| {
        (state ^ word.wrapping_mul(WORD))
            .rotate_left(29)
            .wrapping_mul(STATE)
    };
    let mut padded = bytes.to_vec();
    padded.resize(bytes.len() / 32 * 32 + 32, 0);
    let mut lanes = [STATE; 4];
    for (at, word) in padded.chunks(8).enumerate() {
        let word = u64::from_le_bytes(word.try_into().unwrap());
        lanes[at % 4] = mix(lanes[at % 4], word);
    }
    lanes
        .into_iter()
        .fold(bytes.len() as u64, mix)
        .to_le_bytes()
}

/// These bytes and their checksum.
pub fn with_checksum(mut bytes: Vec<u8>) -> Vec<u8> {
    let sum = checksum(&bytes);
    bytes.extend_from_slice(&sum);
    bytes
}

/// The file of a whole program that has these functions and declarations, by their ids, as the judge's generator of
/// random programs writes one.
pub fn whole_program(functions: &[(u64, Function)], declarations: &[(u64, Code)]) -> Vec<u8> {
    fn list(items: &[(u64, &dyn Put)]) -> Vec<u8> {
        let mut out = (items.len() as u32).to_le_bytes().to_vec();
        for (id, item) in items {
            out.extend_from_slice(&id.to_le_bytes());
            out.extend(counted(&bytes_of(*item)));
        }
        out
    }
    let functions: Vec<(u64, &dyn Put)> = functions.iter().map(|(id, it)| (*id, it as _)).collect();
    let declarations: Vec<(u64, &dyn Put)> =
        declarations.iter().map(|(id, it)| (*id, it as _)).collect();
    [b"VRTMIR01".to_vec(), list(&functions), list(&declarations)].concat()
}

/// The same for a program that says which function is `main` and has the path of each item, as the judge's official tests
/// write one.
pub fn whole_program_with_paths(
    main: u64,
    functions: &[(u64, &str, Function)],
    declarations: &[(u64, &str, Code)],
) -> Vec<u8> {
    fn list(items: &[(u64, &str, &dyn Put)]) -> Vec<u8> {
        let mut out = (items.len() as u32).to_le_bytes().to_vec();
        for (id, path, item) in items {
            out.extend_from_slice(&id.to_le_bytes());
            out.extend(counted(path.as_bytes()));
            out.extend(counted(&bytes_of(*item)));
        }
        out
    }
    let functions: Vec<(u64, &str, &dyn Put)> = functions
        .iter()
        .map(|(id, path, it)| (*id, *path, it as _))
        .collect();
    let declarations: Vec<(u64, &str, &dyn Put)> = declarations
        .iter()
        .map(|(id, path, it)| (*id, *path, it as _))
        .collect();
    let start = [&b"VRTMIR02"[..], &main.to_le_bytes()].concat();
    [start, list(&functions), list(&declarations)].concat()
}

/// The declaration of a type with these variants.
pub fn declared_type(generics: u32, terms: &[Code], variants: &[Vec<Code>], repr: Repr) -> Code {
    let Repr {
        orders,
        discriminants,
        tag,
        align,
        valid,
        hides_niche,
    } = repr;
    let parts: &[&dyn Put] = &[
        &generics,
        &terms,
        &variants,
        &orders,
        &discriminants,
        &tag,
        &align,
        &valid,
        &hides_niche,
    ];
    node(0, parts)
}

impl Crate {
    pub fn new(name: &str) -> Self {
        Crate {
            name: name.into(),
            compiler: "0123456789abcdef".into(),
            kind: "bodies".into(),
            max_type_depth: 128,
            hash: id(name),
            used: Vec::new(),
            functions: Vec::new(),
            checked: Vec::new(),
            declarations: Vec::new(),
            foreign: Vec::new(),
            crossed: Vec::new(),
            linked: Vec::new(),
        }
    }

    /// The path of an item of this crate.
    pub fn path(&self, name: &str) -> String {
        format!("{}::{name}", self.name)
    }

    /// The id of an item of this crate.
    pub fn id(&self, name: &str) -> u64 {
        id(&self.path(name))
    }

    /// Adds a function, and gives its id.
    pub fn function(&mut self, name: &str, function: Function) -> u64 {
        self.add_function(&self.path(name), &function);
        self.id(name)
    }

    fn add_function(&mut self, path: &str, function: &Function) {
        self.functions.push(defined(path, function, false));
        self.checked.push(named(path, &bytes_of(function)));
    }

    /// Adds a function of another crate, by its path, as a file has one that this crate uses. It has all
    /// that a function can come with.
    pub fn linked(&mut self, path: &str, function: Function) -> u64 {
        self.linked.push(defined(path, &function, true));
        id(path)
    }

    /// Adds a function that has only a name.
    pub fn function_without_body(&mut self, name: &str) -> u64 {
        let id = self.id(name);
        let mut out = id.to_le_bytes().to_vec();
        out.extend(text(&self.path(name)));
        out.extend([0, 0]);
        self.functions.push(out);
        id
    }

    fn declare(&mut self, name: &str, declaration: &Code) -> u64 {
        self.declare_at(&self.path(name), declaration)
    }

    fn declare_at(&mut self, path: &str, declaration: &Code) -> u64 {
        self.declarations.push(named(path, &declaration.0));
        id(path)
    }

    /// Adds a slice of the standard library, by its path, and gives its id. It has an address and a length.
    pub fn slice(&mut self, path: &str) -> u64 {
        let variants = [vec![ty::non_null(), ty::usize()]];
        self.declare_at(path, &declared_type(0, &[], &variants, Repr::default()))
    }

    /// The same for one whose elements have a type of their own.
    pub fn slice_of_any(&mut self, path: &str) -> u64 {
        let variants = [vec![ty::non_null(), ty::usize()]];
        self.declare_at(path, &declared_type(1, &[], &variants, Repr::default()))
    }

    /// Adds the library's type of pointers to functions of C, and gives its id. It has the type of the function too.
    pub fn function_pointer(&mut self) -> u64 {
        let variants = [vec![ty::non_null()]];
        self.declare_at(
            "core::ffi::function::ExternFn",
            &declared_type(0, &[], &variants, Repr::default()),
        )
    }

    /// Adds a type with these variants, and gives its id.
    pub fn ty(
        &mut self,
        name: &str,
        generics: u32,
        terms: &[Code],
        variants: &[Vec<Code>],
        repr: Repr,
    ) -> u64 {
        self.declare(name, &declared_type(generics, terms, variants, repr))
    }

    /// Adds a struct, and gives its id.
    pub fn structure(&mut self, name: &str, generics: u32, terms: &[Code], fields: &[Code]) -> u64 {
        self.ty(name, generics, terms, &[fields.to_vec()], Repr::default())
    }

    /// Adds an impl, and gives its id.
    pub fn implement(&mut self, name: &str, it: Impl) -> u64 {
        let parts: &[&dyn Put] = &[
            &it.trait_id,
            &it.generics,
            &it.terms,
            &it.parts,
            &it.constants,
            &it.methods,
        ];
        self.declare(name, &node(1, parts))
    }

    /// Adds a thread local, and gives its id.
    pub fn thread_local(&mut self, name: &str, terms: &[Code], ty: Code) -> u64 {
        self.declare(name, &node(2, &[&terms, &ty]))
    }

    /// Adds a static, and gives its id.
    pub fn statics(
        &mut self,
        name: &str,
        terms: &[Code],
        ty: Code,
        initial: Code,
        writable: bool,
    ) -> u64 {
        self.static_at(&self.path(name), terms, ty, initial, writable)
    }

    fn static_at(
        &mut self,
        path: &str,
        terms: &[Code],
        ty: Code,
        initial: Code,
        writable: bool,
    ) -> u64 {
        let parts: &[&dyn Put] = &[&id(path), &terms, &ty, &initial, &writable];
        self.declare_at(path, &node(3, parts))
    }

    /// Lets the program call a function of C that takes and gives these, and gives the id that it does that by.
    pub fn import(&mut self, name: &str, parameters: &[Code], result: Code) -> u64 {
        self.cross(&Crossing::import(name, parameters, result))
    }

    /// Adds a function that calls C and its record, as the compiler makes them for an import, and gives the id that it
    /// calls C by.
    pub fn cross(&mut self, crossing: &Crossing) -> u64 {
        self.record(&crossing.path, &crossing.record());
        self.forward(crossing)
    }

    /// The same without a record.
    pub fn forward(&mut self, crossing: &Crossing) -> u64 {
        let adapter = super::encode::import(&crossing.path);
        let result = crossing.header.parameters.len() as u32;
        let operands: Vec<Code> = (0..result).map(copy).collect();
        let forwarder = Function {
            variables: vec![crossing.header.result.clone()],
            body: vec![
                statement::call(result, function(adapter, &[]), &operands),
                statement::give(copy(result)),
            ],
            ..crossing.header.clone()
        };
        self.add_function(&crossing.path, &forwarder);
        self.foreign.push(format!("{}::adapter", crossing.path));
        self.crossed.push(id(&crossing.path));
        adapter
    }

    /// Adds the record of the function with this path.
    pub fn record(&mut self, path: &str, record: &[u8]) -> u64 {
        let terms = [term::array(ty::u8(), record.len() as u64)];
        let initial = initial::string(ty::term(0), record);
        let path = format!("{path}::extern-crossing");
        self.crossed.push(id(&path));
        self.static_at(&path, &terms, ty::term(0), initial, false)
    }

    /// The same crate, whose file lists all that it has in the other order.
    pub fn reversed(&self) -> Self {
        let mut other = self.clone();
        for list in [
            &mut other.functions,
            &mut other.declarations,
            &mut other.linked,
        ] {
            list.reverse();
        }
        other.foreign.reverse();
        other
    }

    /// Everything after the limit on types, with no checksum.
    pub fn items(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for items in [&self.functions, &self.declarations] {
            (items.len() as u32).put(&mut out);
            out.extend(items.concat());
        }
        // Roots, which are there for other tools. Each linked function is given as one.
        (self.linked.len() as u32).put(&mut out);
        self.linked
            .iter()
            .for_each(|it| out.extend_from_slice(&it[..8]));
        (self.foreign.len() as u32).put(&mut out);
        self.foreign.iter().for_each(|name| out.extend(text(name)));
        (self.linked.len() as u32).put(&mut out);
        out.extend(self.linked.concat());
        out
    }

    /// The file that is written beside the other: whether the crate has `unsafe`, and functions by their ids. Each has a byte for
    /// how the source has each parameter, and a function that has what those point to as its own parameters.
    pub fn references(&self, has_unsafe: bool, functions: &[(u64, Vec<u8>, Function)]) -> Vec<u8> {
        let mut out = format!("rattle {} references\n", self.compiler).into_bytes();
        let mut start = checksum(&self.items()).to_vec();
        has_unsafe.put(&mut start);
        out.extend(with_checksum(start));
        let mut all = Vec::new();
        (functions.len() as u32).put(&mut all);
        for (id, passing, pointees) in functions {
            all.extend(id.to_le_bytes());
            all.extend(counted(passing));
            all.extend(counted(&bytes_of(pointees)));
        }
        out.extend(with_checksum(all));
        out
    }

    /// The file, with no directory.
    pub fn file(&self) -> Vec<u8> {
        self.file_with_directory(&[], &[])
    }

    /// The file with these items in place of its own, and their checksum.
    pub fn file_with_items(&self, items: Vec<u8>) -> Vec<u8> {
        self.file_with(items, &[], &[])
    }

    /// The file, with a directory after these pages. This gives the directory its checksum.
    pub fn file_with_directory(&self, pages: &[u8], directory: &[u8]) -> Vec<u8> {
        self.file_with(self.items(), pages, directory)
    }

    fn file_with(&self, items: Vec<u8>, pages: &[u8], directory: &[u8]) -> Vec<u8> {
        let mut versions = Vec::new();
        for list in [&vec![(self.name.clone(), self.hash)], &self.used] {
            (list.len() as u32).put(&mut versions);
            for (name, hash) in list {
                versions.extend(text(name));
                versions.extend_from_slice(&hash.to_le_bytes());
            }
        }
        let versions = with_checksum(versions);
        let mut out = format!("rattle {} {}\n", self.compiler, self.kind).into_bytes();
        out.extend_from_slice(&(versions.len() as u64).to_le_bytes());
        out.extend(versions);
        out.extend(with_checksum(self.max_type_depth.to_le_bytes().to_vec()));
        out.extend(with_checksum(items));
        let mut own = 0u32;
        if !directory.is_empty() {
            let directory = with_checksum(directory.to_vec());
            own = directory.len() as u32;
            out.extend_from_slice(pages);
            out.extend(directory);
        }
        for length in [own, own + pages.len() as u32] {
            out.extend(with_checksum(length.to_le_bytes().to_vec()));
        }
        out
    }
}

/// The hints of a program that was checked: what the files of these crates have.
pub fn hints(crates: &[Crate]) -> Vec<u8> {
    let mut out = Vec::new();
    (crates.len() as u32).put(&mut out);
    crates.iter().for_each(|it| out.extend(it.items()));
    with_checksum(out)
}

/// The runs of these bytes, with as many zeros as there are at the end of each. The official compiler makes them so only
/// where many zeros are together, but it reads any.
pub fn runs(bytes: &[u8]) -> Vec<u8> {
    let (mut runs, mut rest) = (Vec::new(), bytes);
    while !rest.is_empty() {
        let own = rest.iter().take_while(|byte| **byte != 0).count();
        let zeros = rest[own..].iter().take_while(|byte| **byte == 0).count();
        let mut run = (own as u64).to_le_bytes().to_vec();
        run.extend_from_slice(&rest[..own]);
        run.extend_from_slice(&(zeros as u64).to_le_bytes());
        runs.push(run);
        rest = &rest[own + zeros..];
    }
    let mut out = Vec::new();
    (runs.len() as u32).put(&mut out);
    out.extend(runs.concat());
    out
}

/// The file of a program that `verdict` has checked, whose `main` is in the first of these crates. It has these runs of hints. After
/// all crates it has the functions that call C, and their records.
pub fn checked_program(crates: &[Crate], runs: &[u8]) -> Vec<u8> {
    let first = &crates[0];
    let mut out = first.max_type_depth.to_le_bytes().to_vec();
    out.extend_from_slice(&first.id("main").to_le_bytes());
    let mut units = Vec::new();
    let mut imports = [Vec::new(), Vec::new()];
    for it in crates {
        let is_own = |item: &Vec<u8>| {
            let id = item.first_chunk().map(|id| u64::from_le_bytes(*id));
            !id.is_some_and(|id| it.crossed.contains(&id))
        };
        units.push([&it.checked, &it.declarations].map(|items| {
            let own = items.iter().filter(|item| is_own(item));
            own.cloned().collect::<Vec<_>>()
        }));
        for (all, items) in imports.iter_mut().zip([&it.checked, &it.declarations]) {
            all.extend(items.iter().filter(|item| !is_own(item)).cloned());
        }
    }
    if imports.iter().any(|items| !items.is_empty()) {
        units.push(imports);
    }
    (units.len() as u32).put(&mut out);
    for items in units.iter().flatten() {
        (items.len() as u32).put(&mut out);
        out.extend(items.concat());
    }
    out.extend_from_slice(runs);
    with_checksum(out)
}
