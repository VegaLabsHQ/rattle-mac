//! Apps: folders that macOS opens as one program.

use crate::files::{cannot, if_there};
use crate::json::Value;
use crate::lock::hidden_beside;
use crate::manifest::{Bundle, SystemVersion};
use crate::process;
use std::fmt::Write;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

/// It is a part of macOS. Nothing that it writes for a signature with no name depends on the time or the computer.
const CODESIGN: &str = "/usr/bin/codesign";

/// The app of a program.
pub struct App {
    /// The name of the folder
    folder: String,
    /// The name of the program
    program: String,
    /// The text of `Info.plist`
    info: String,
}

impl App {
    /// The app that a manifest describes for the program with this name.
    ///
    /// # Errors
    ///
    /// If a value for `Info.plist` is one that the rest of the manifest gives, or that such a file can't have.
    pub fn new(bundle: &Bundle, program: &str, oldest: SystemVersion) -> Result<Self, String> {
        let oldest = oldest.to_string();
        let own = [
            ("CFBundleExecutable", program),
            ("CFBundleIdentifier", &bundle.identifier),
            ("CFBundleInfoDictionaryVersion", "6.0"),
            ("CFBundleName", &bundle.name),
            ("CFBundlePackageType", "APPL"),
            ("LSMinimumSystemVersion", &oldest),
        ];
        let is_own = |key: &str| own.iter().any(|(own, _)| *own == key);
        if let Some((key, _)) = bundle.info.iter().find(|(key, _)| is_own(key)) {
            return Err(format!(
                "link.bundle.info: `{key}` is made from the rest of the manifest"
            ));
        }
        let own = own.map(|(key, value)| (key.to_string(), Value::Text(value.to_string())));
        let all = Value::Object(own.into_iter().chain(bundle.info.iter().cloned()).collect());
        let mut info = String::from(concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
            "<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n",
            "<plist version=\"1.0\">\n"
        ));
        write_value(&mut info, &all).map_err(|problem| format!("link.bundle.info: {problem}"))?;
        info += "</plist>\n";
        Ok(App {
            folder: format!("{}.app", bundle.name),
            program: program.to_string(),
            info,
        })
    }

    /// Where the app goes, which is beside the program itself.
    pub fn beside(&self, output: &Path) -> PathBuf {
        output.with_file_name(&self.folder)
    }

    /// Makes the app beside an output, all at once, with this program in it. Gives the path that the program has there. An app that
    /// is the same already stays, as a program does.
    ///
    /// # Errors
    ///
    /// If it can't be written or signed.
    pub fn install(&self, program: &Path, output: &Path) -> Result<PathBuf, String> {
        let app = self.beside(output);
        // `codesign` knows an app by its name, so what isn't whole yet is in a folder.
        let partial = hidden_beside(&app, "partial");
        let new = partial.join(&self.folder);
        let failed = |error| cannot("write", &app, error);
        self.write(program, &partial, &new).map_err(failed)?;
        let mut sign = Command::new(CODESIGN);
        // The linker has signed the program, but not that it belongs to this app.
        sign.args(["--sign", "-", "--force"]).arg(&new);
        let signed = process::output(&mut sign);
        let signed = signed.map_err(|error| cannot("start", Path::new(CODESIGN), error))?;
        if !signed.status.success() {
            let said = String::from_utf8_lossy(&signed.stderr);
            return Err(cannot("sign", &app, said.trim_end()));
        }
        replace(&new, &app)
            .and_then(|()| fs::remove_dir_all(&partial))
            .map_err(failed)?;
        Ok(app.join("Contents/MacOS").join(&self.program))
    }

    fn write(&self, program: &Path, partial: &Path, new: &Path) -> io::Result<()> {
        // A build that was killed may have left one.
        if_there(fs::remove_dir_all(partial))?;
        let programs = new.join("Contents/MacOS");
        fs::create_dir_all(&programs)?;
        fs::copy(program, programs.join(&self.program))?;
        fs::write(new.join("Contents/Info.plist"), &self.info)
    }
}

/// Moves a folder to where another one may be, unless the two are the same.
fn replace(new: &Path, old: &Path) -> io::Result<()> {
    if is_same(new, old)? {
        return Ok(());
    }
    if_there(fs::remove_dir_all(old))?;
    fs::rename(new, old)
}

/// Whether two folders have the same files.
fn is_same(one: &Path, other: &Path) -> io::Result<bool> {
    let names = |folder: &Path| -> io::Result<Vec<_>> {
        let names = fs::read_dir(folder)?.map(|entry| Ok(entry?.file_name()));
        let mut names = names.collect::<io::Result<Vec<_>>>()?;
        names.sort_unstable();
        Ok(names)
    };
    let Some(others) = if_there(names(other))? else {
        return Ok(false);
    };
    let own = names(one)?;
    if own != others {
        return Ok(false);
    }
    for name in own {
        let (one, other) = (one.join(&name), other.join(&name));
        let is_same = match (one.is_dir(), other.is_dir()) {
            (true, true) => is_same(&one, &other)?,
            (false, false) => fs::read(one)? == fs::read(other)?,
            _ => false,
        };
        if !is_same {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Writes a value as a property list has it.
fn write_value(out: &mut String, value: &Value) -> Result<(), String> {
    let line = |out: &mut String, tag: &str, text: &str| {
        writeln!(out, "<{tag}>{text}</{tag}>").expect("a string takes any text");
    };
    match value {
        Value::Null => return Err("a property list has no `null`".into()),
        Value::Bool(value) => writeln!(out, "<{value}/>").expect("a string takes any text"),
        // No whole number that JSON can give loses anything here.
        Value::Number(number) if number.fract() == 0.0 => {
            line(out, "integer", &(*number as i64).to_string());
        }
        Value::Number(number) => line(out, "real", &number.to_string()),
        Value::Text(text) => line(out, "string", &escaped(text)?),
        Value::List(values) => {
            out.push_str("<array>\n");
            values
                .iter()
                .try_for_each(|value| write_value(out, value))?;
            out.push_str("</array>\n");
        }
        Value::Object(fields) => {
            out.push_str("<dict>\n");
            for (key, value) in fields {
                line(out, "key", &escaped(key)?);
                write_value(out, value).map_err(|problem| format!("`{key}`: {problem}"))?;
            }
            out.push_str("</dict>\n");
        }
    }
    Ok(())
}

/// A text as XML has it, which has no way to write most control characters.
fn escaped(text: &str) -> Result<String, String> {
    let is_refused = |c: char| c.is_control() && !matches!(c, '\t' | '\n');
    if text.contains(is_refused) {
        return Err(format!("a property list can't have the text {text:?}"));
    }
    Ok(text
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;"))
}
