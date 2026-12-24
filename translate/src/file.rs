//! A crate's `.bodies` file: a header line, the versions of what it was made from, and then its items.
//! This container has fixed-width numbers where packed MIR has short ones, except in counts.

use crate::mir::*;

pub struct Defined { pub id: ItemId, pub name: String, pub header: Option<Function>, pub function: Option<Function>, pub inline: bool, pub insistent: bool, pub cold: bool }
pub struct Declared { pub id: ItemId, pub name: String, pub declaration: Declaration }
pub struct Bodies { pub functions: Vec<Defined>, pub declarations: Vec<Declared>, pub roots: Vec<ItemId>, pub foreign: Vec<String>, pub linked: Vec<Defined> }

fn text(r: &mut Reader) -> Result<String> {
    let n = u32::read(r)? as usize;
    Ok(String::from_utf8_lossy(r.take(n)?).into_owned())
}
fn list<T>(r: &mut Reader, each: impl Fn(&mut Reader) -> Result<T>) -> Result<Vec<T>> {
    let n = u32::read(r)?;
    (0..n).map(|_| each(r)).collect()
}
fn option<T>(r: &mut Reader, each: impl Fn(&mut Reader) -> Result<T>) -> Result<Option<T>> {
    match r.byte()? { 0 => Ok(None), 1 => Ok(Some(each(r)?)), t => r.bad(format!("option tag {t}")) }
}
/// Packed MIR, which has to fill its own byte string exactly.
fn packed<T: Pack>(r: &mut Reader) -> Result<T> {
    let mut inner = Reader::new(r.counted()?);
    let value = T::read(&mut inner)?;
    inner.end()?;
    Ok(value)
}
fn defined(r: &mut Reader) -> Result<Defined> {
    let (id, name) = (ItemId::read(r)?, text(r)?);
    let at = |e: Bad| Bad(format!("in {name}: {}", e.0), e.1);
    let header = option(r, packed).map_err(at)?;
    let source = option(r, |r| {
        let function = packed(r)?;
        let inline = r.byte()? != 0;
        let (insistent, cold) = (r.byte()? != 0, r.byte()? != 0);
        option(r, |r| r.fixed_u32())?; // size
        r.fixed_u32()?; // loop depth
        r.counted()?; // references
        Ok((function, inline, insistent, cold))
    }).map_err(at)?;
    let (inline, insistent, cold) = source.as_ref().map_or((false, false, false), |s| (s.1, s.2, s.3));
    Ok(Defined { id, name: name.clone(), header, function: source.map(|s| s.0), inline, insistent, cold })
}

pub fn read(file: &[u8]) -> Result<Bodies> {
    let mut r = Reader::new(file);
    let line = file.iter().position(|b| *b == b'\n').unwrap_or(0);
    if !file.starts_with(b"rattle ") || !file[..line].ends_with(b" bodies") { return r.bad("not a .bodies file"); }
    r.at = line + 1;
    let versions = r.fixed_u64()? as usize;
    r.take(versions)?;
    r.take(4 + 8)?; // the maximum type depth, and its checksum
    let functions = list(&mut r, defined)?;
    let declarations = list(&mut r, |r| {
        let (id, name) = (ItemId::read(r)?, text(r)?);
        let declaration = packed(r).map_err(|e| Bad(format!("in {name}: {}", e.0), e.1))?;
        Ok(Declared { id, name, declaration })
    })?;
    let roots = list(&mut r, ItemId::read)?;
    let foreign = list(&mut r, text)?;
    let linked = list(&mut r, defined)?;
    // A checksum follows, and then perhaps a directory, which only speeds up lookups.
    r.take(8)?;
    Ok(Bodies { functions, declarations, roots, foreign, linked })
}
