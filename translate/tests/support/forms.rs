//! The types that cross to C and back, as both have them.

use super::bodies::{Crate, Repr};
use super::encode::{Code, term, ty};

/// A struct of fields with these types, each of which is a term.
pub fn structure(own: &mut Crate, name: &str, fields: &[Code]) -> Code {
    aligned(own, name, 1, fields)
}

/// The same for one that is aligned to at least this many bytes.
fn aligned(own: &mut Crate, name: &str, align: u64, fields: &[Code]) -> Code {
    let all = (0..fields.len() as u32).map(ty::term).collect();
    let repr = Repr {
        align,
        ..Repr::default()
    };
    term::named(own.ty(name, 0, fields, &[all], repr), &[])
}

/// An enum that is held as an integer with this tag among the integers.
fn enumeration(own: &mut Crate, name: &str, tag: u8, variants: &[Vec<Code>]) -> Code {
    let repr = Repr {
        discriminants: (0..variants.len() as i64).collect(),
        tag: Some(tag),
        ..Repr::default()
    };
    term::named(own.ty(name, 0, &[], variants, repr), &[])
}

/// The types that cross, as C and as MIR has them.
pub fn forms(own: &mut Crate) -> Vec<(&'static str, Code)> {
    let (float, double) = (|| term::of(ty::f32()), || term::of(ty::f64()));
    let (word, half, byte) = (
        || term::of(ty::u64()),
        || term::of(ty::u32()),
        || term::of(ty::u8()),
    );
    let pointer = || term::of(ty::non_null());
    let bytes = |count: u64| term::array(ty::u8(), count);
    let mut all = vec![
        ("bool", term::of(ty::boolean())),
        ("uint8_t", byte()),
        ("int8_t", term::of(ty::i8())),
        ("uint16_t", term::of(ty::u16())),
        ("int16_t", term::of(ty::i16())),
        ("uint32_t", half()),
        ("int32_t", term::of(ty::i32())),
        ("uint64_t", word()),
        ("int64_t", term::of(ty::i64())),
        ("size_t", term::of(ty::usize())),
        ("unsigned __int128", term::of(ty::u128())),
        ("__int128", term::of(ty::i128())),
        ("float", float()),
        ("double", double()),
        ("float", term::of(ty::maybe_f32())),
        ("void *", term::of(ty::raw())),
        ("void *", pointer()),
    ];
    let one = structure(own, "OneFloat", &[float()]);
    let two = structure(own, "TwoFloats", &[float(), float()]);
    let empty = structure(own, "Empty", &[]);
    let no_floats = structure(own, "NoFloats", &[term::array(ty::f32(), 0)]);
    let option = own.ty(
        "Option",
        1,
        &[],
        &[vec![], vec![ty::term(0)]],
        Repr::default(),
    );
    let maybe = own.structure("Maybe", 0, &[term::uninit(ty::f32())], &[ty::term(0)]);
    let holder = own.structure(
        "Optional",
        0,
        &[pointer(), term::named(option, &[0])],
        &[ty::term(1)],
    );
    let structs: Vec<(&str, Vec<Code>)> = vec![
        ("struct { float a, b, c; }", vec![float(), float(), float()]),
        (
            "struct { float a, b, c, d; }",
            vec![float(), float(), float(), float()],
        ),
        ("struct { float a[5]; }", vec![term::array(ty::f32(), 5)]),
        ("struct { double a; }", vec![double()]),
        ("struct { double a, b; }", vec![double(), double()]),
        ("struct { double a[3]; }", vec![term::array(ty::f64(), 3)]),
        ("struct { double a[4]; }", vec![term::array(ty::f64(), 4)]),
        ("struct { double a[5]; }", vec![term::array(ty::f64(), 5)]),
        ("struct { float a; double b; }", vec![float(), double()]),
        ("struct { float a; int b; }", vec![float(), half()]),
        (
            "struct { struct { float a, b; } a; float b; }",
            vec![two.clone(), float()],
        ),
        (
            "struct { struct { float a; } a; struct { float a, b; } b; }",
            vec![one.clone(), two.clone()],
        ),
        (
            "struct { float a; float b[0]; }",
            vec![float(), term::array(ty::f32(), 0)],
        ),
        (
            "struct { float a; struct {} b; }",
            vec![float(), empty.clone()],
        ),
        (
            "struct { float a; struct { float a[0]; } b; }",
            vec![float(), no_floats],
        ),
        ("struct { struct { float a; int b[0]; } a; }", {
            let fields = [float(), term::array(ty::i32(), 0)];
            vec![structure(own, "FloatAndNoNumbers", &fields)]
        }),
        // C has no name for something that may not be set yet.
        (
            "struct { float a, b; }",
            vec![term::named(maybe, &[]), float()],
        ),
        ("struct { uint8_t a; }", vec![byte()]),
        ("struct { uint8_t a[3]; }", vec![bytes(3)]),
        ("struct { uint8_t a[8]; }", vec![bytes(8)]),
        ("struct { uint8_t a[9]; }", vec![bytes(9)]),
        ("struct { uint8_t a[16]; }", vec![bytes(16)]),
        ("struct { uint8_t a[17]; }", vec![bytes(17)]),
        ("struct { uint32_t a; uint8_t b; }", vec![half(), byte()]),
        ("struct { uint64_t a; uint8_t b; }", vec![word(), byte()]),
        ("struct { uint64_t a[3]; }", vec![term::array(ty::u64(), 3)]),
        ("struct { __int128 a; }", vec![term::of(ty::i128())]),
        (
            "struct { __int128 a; uint8_t b; }",
            vec![term::of(ty::i128()), byte()],
        ),
        ("struct { void *a; }", vec![pointer()]),
        (
            "struct { void *a, *b; }",
            vec![pointer(), term::of(ty::raw())],
        ),
        ("struct { void *a[3]; }", vec![term::array(ty::raw(), 3)]),
        (
            "struct { struct { void *a; } a; void *b; }",
            vec![term::named(holder, &[]), pointer()],
        ),
        ("struct { void *a; size_t b; }", vec![pointer(), word()]),
        ("struct {}", vec![]),
        ("struct { float a[0]; }", vec![term::array(ty::f32(), 0)]),
    ];
    for (number, (c, fields)) in structs.into_iter().enumerate() {
        let ty = structure(own, &format!("Struct{number}"), &fields);
        all.push((c, ty));
    }
    all.push(("struct { float a; }", one));
    all.push(("struct { float a, b; }", two));
    all.extend([
        (
            "struct __attribute__((aligned(8))) { uint32_t a; }",
            aligned(own, "WordOfHalf", 8, &[half()]),
        ),
        (
            "struct __attribute__((aligned(16))) { uint8_t a; }",
            aligned(own, "WideByte", 16, &[byte()]),
        ),
        (
            "struct __attribute__((aligned(16))) { float a; }",
            aligned(own, "WideFloat", 16, &[float()]),
        ),
        (
            "struct __attribute__((aligned(16))) { double a, b; }",
            aligned(own, "WideDoubles", 16, &[double(), double()]),
        ),
        (
            "struct __attribute__((aligned(16))) { void *a, *b; }",
            aligned(own, "WidePointers", 16, &[pointer(), pointer()]),
        ),
        (
            "struct __attribute__((aligned(32))) { uint8_t a; }",
            aligned(own, "WiderByte", 32, &[byte()]),
        ),
    ]);
    let plain = || vec![vec![], vec![]];
    all.extend([
        ("enum : int8_t { ENUM(A), ENUM(B) }", enumeration(own, "Signed", 5, &plain())),
        ("enum : uint16_t { ENUM(A), ENUM(B) }", enumeration(own, "Unsigned", 1, &plain())),
        ("enum : int32_t { ENUM(A), ENUM(B) }", enumeration(own, "Whole", 7, &plain())),
        ("enum : uint64_t { ENUM(A), ENUM(B) }", enumeration(own, "Large", 3, &plain())),
        ("enum : uint8_t { ENUM(A) }", enumeration(own, "Single", 0, &[vec![]])),
        (
            "union { struct { uint8_t tag; } a; struct { uint8_t tag; float a; } b; }",
            enumeration(own, "Tagged", 0, &[vec![], vec![ty::f32()]]),
        ),
        (
            "union { struct { int64_t tag; double a; } a; struct { int64_t tag; double a[3]; } b; }",
            {
                let list = structure(own, "ThreeDoubles", &[term::array(ty::f64(), 3)]);
                let repr = Repr {
                    discriminants: vec![0, 1],
                    tag: Some(8),
                    ..Repr::default()
                };
                let variants = [vec![ty::f64()], vec![ty::term(0)]];
                term::named(own.ty("LargeTagged", 0, &[list], &variants, repr), &[])
            },
        ),
    ]);
    // The library's own `Option` of a pointer is one that may be null.
    let pointer = structure(own, "Pointer", &[pointer()]);
    all.push(("void *", pointer));
    all
}
