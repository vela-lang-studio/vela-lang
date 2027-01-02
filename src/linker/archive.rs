use std::collections::BTreeSet;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

fn check_members(objects: &[PathBuf]) -> io::Result<()> {
    let mut names = BTreeSet::new();
    for path in objects {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|s| !s.chars().any(char::is_control))
            .ok_or_else(|| io::Error::other("invalid archive member name"))?;
        if !names.insert(name) {
            return Err(io::Error::other(format!(
                "duplicate archive member '{name}'"
            )));
        }
        // A regular archive may contain arbitrary bytes. Require ELF64 LE, ET_REL, EM_X86_64.
        let mut header = [0u8; 20];
        if path.extension().is_none_or(|s| s != "o")
            || fs::File::open(path)?.read_exact(&mut header).is_err()
            || &header[..7] != b"\x7fELF\x02\x01\x01"
            || header[16..] != [1, 0, 62, 0]
        {
            return Err(io::Error::other(format!(
                "expected a relocatable x86-64 ELF .o file: {}",
                path.display()
            )));
        }
    }
    Ok(())
}

fn validate(output: &Path, objects: &[PathBuf]) -> io::Result<()> {
    let mut magic = [0u8; 8];
    if fs::File::open(output)?.read_exact(&mut magic).is_err() || &magic != b"!<arch>\n" {
        return Err(io::Error::other("expected a regular archive"));
    }
    let report = Command::new("readelf")
        .env("LC_ALL", "C")
        .args(["-Wcs"])
        .arg(output)
        .output()
        .map_err(|e| io::Error::other(format!("cannot run readelf: {e}")))?;
    let table = String::from_utf8_lossy(&report.stdout);
    if !report.status.success()
        || !report.stderr.is_empty()
        || !table.starts_with("Index of archive ")
    {
        return Err(io::Error::other(format!(
            "missing or invalid archive index: {}",
            String::from_utf8_lossy(&report.stderr).trim()
        )));
    }
    let prefix = format!("File: {}(", output.display());
    let members = table
        .lines()
        .filter_map(|line| line.strip_prefix(&prefix)?.strip_suffix(')'));
    if !members.eq(objects.iter().filter_map(|path| path.file_name()?.to_str())) {
        return Err(io::Error::other("unexpected archive members or order"));
    }
    let mut definitions = BTreeSet::new();
    for line in table.lines() {
        let mut columns = line.split_whitespace().skip(4);
        if columns.next() == Some("GLOBAL")
            && !matches!(columns.nth(1), Some("UND" | "COM"))
            && let Some(name) = columns.next()
            && !definitions.insert(name)
        {
            return Err(io::Error::other(format!(
                "duplicate strong archive symbol '{name}'"
            )));
        }
    }
    Ok(())
}

pub(super) fn create(output: &Path, objects: &[PathBuf]) -> io::Result<()> {
    check_members(objects)?;
    let mut ar = Command::new(env::var_os("AR").unwrap_or_else(|| "ar".into()));
    super::run(ar.arg("rcsD").arg(output).args(objects), "archiver", output)?;
    validate(output, objects)
}
