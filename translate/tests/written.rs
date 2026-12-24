//! What was read of MIR can be written again, byte for byte. The tool that makes programs smaller (`examples/shrink.rs`) does.

mod support;

use support::bodies::{Repr, declared_type, whole_program};
use support::build::Builder;
use support::encode::{constant, function, rvalue, term, ty};
use translate::file::program::{MAGIC, MAIN, read};
use translate::mir::{Function, ItemId, Pack, Reader};

fn item(id: ItemId, value: &impl Pack, out: &mut Vec<u8>) {
    let mut own = Vec::new();
    value.write(&mut own);
    out.extend_from_slice(&id.0.to_le_bytes());
    out.extend_from_slice(&(own.len() as u32).to_le_bytes());
    out.extend(own);
}

#[test]
fn a_program_is_written_as_it_was_read() {
    const PAIR: u64 = 1000 << 10;
    let mut main = Builder::new(&[], ty::u8());
    let both = main.ty(term::named(PAIR, &[]));
    let fields = [constant(ty::u64(), 7), constant(ty::u8(), 9)];
    let both = main.set(both.clone(), rvalue::construct(both, 0, &fields));
    let own = main.set(ty::u8(), rvalue::extract(both, 0, 1));
    main.call(ty::u8(), function(5 << 10, &[]), &[]);
    let pair = declared_type(0, &[], &[vec![ty::u64(), ty::u8()]], Repr::default());
    let other = Builder::new(&[], ty::u8()).done();
    let bytes = whole_program(
        &[(MAIN.0, main.give(own)), (5 << 10, other)],
        &[(PAIR, pair)],
    );

    let bodies = read(&bytes).unwrap();
    let mut out = MAGIC.to_vec();
    out.extend_from_slice(&2u32.to_le_bytes());
    for it in &bodies.functions {
        item(it.id, it.function.as_ref().unwrap(), &mut out);
    }
    out.extend_from_slice(&1u32.to_le_bytes());
    for it in &bodies.declarations {
        item(it.id, &it.declaration, &mut out);
    }
    assert_eq!(out, bytes);
}

/// The cases have nearly every kind of statement and value.
#[test]
fn every_function_of_the_cases_is_written_as_the_file_has_it() {
    let file = support::cases::all_cases().own.file();
    let bodies = translate::file::read(&file).unwrap();
    assert!(bodies.functions.len() > 100);
    for it in &bodies.functions {
        let Some(own) = &it.function else { continue };
        let mut bytes = Vec::new();
        own.write(&mut bytes);
        let has = file.windows(bytes.len()).any(|part| part == bytes);
        assert!(has, "{}", it.name);
        let mut reader = Reader::new(&bytes);
        let again = Function::read(&mut reader).unwrap();
        reader.end().unwrap();
        assert_eq!(format!("{again:?}"), format!("{own:?}"));
    }
}
