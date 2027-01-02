use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

pub(super) fn is_library(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str()?.rsplit_once(".so"))
        .is_some_and(|(_, suffix)| {
            suffix.is_empty()
                || suffix.strip_prefix('.').is_some_and(|parts| {
                    parts
                        .split('.')
                        .all(|part| !part.is_empty() && part.bytes().all(|c| c.is_ascii_digit()))
                })
        })
}

fn runpath(origin: &Path, directory: &Path) -> io::Result<String> {
    let base = origin
        .ancestors()
        .find(|base| directory.starts_with(base))
        .ok_or_else(|| io::Error::other("cannot compute shared library search path"))?;
    let mut relative = String::from("$ORIGIN");
    for _ in origin.strip_prefix(base).unwrap().components() {
        relative.push_str("/..");
    }
    for part in directory.strip_prefix(base).unwrap().iter() {
        let part = part
            .to_str()
            .filter(|s| !s.contains([':', '$']) && !s.chars().any(char::is_control))
            .ok_or_else(|| io::Error::other("invalid shared library search path"))?;
        relative.push('/');
        relative.push_str(part);
    }
    Ok(relative)
}

fn metadata(input: &Path) -> io::Result<String> {
    let metadata = Command::new("readelf")
        .env("LC_ALL", "C")
        .args(["-dW", "--dyn-syms"])
        .arg(input)
        .output()
        .map_err(|e| io::Error::other(format!("cannot run readelf: {e}")))?;
    let table = String::from_utf8(metadata.stdout)
        .map_err(|_| io::Error::other("non-UTF-8 shared library metadata"))?;
    if !metadata.status.success()
        || !metadata.stderr.is_empty()
        || !table.contains("Symbol table '.dynsym'")
        || !table
            .lines()
            .any(|line| line.split_whitespace().nth(1) == Some("(STRTAB)"))
    {
        return Err(io::Error::other(format!(
            "invalid shared library {}: {}",
            input.display(),
            String::from_utf8_lossy(&metadata.stderr).trim()
        )));
    }
    Ok(table)
}

fn tags<'a>(table: &'a str, key: &str) -> io::Result<Vec<&'a str>> {
    table
        .lines()
        .filter(|line| line.split_whitespace().nth(1) == Some(key))
        .map(|line| {
            line.split_once('[')
                .and_then(|(_, value)| value.strip_suffix(']'))
                .ok_or_else(|| io::Error::other(format!("invalid ELF {key}")))
        })
        .collect()
}

pub(super) struct Dependencies<'a> {
    origin: &'a Path,
    stage: &'a Path,
    names: BTreeSet<String>,
    needed: BTreeSet<String>,
    directories: Vec<PathBuf>,
    symbols: BTreeMap<String, PathBuf>,
}

impl<'a> Dependencies<'a> {
    pub(super) fn new(origin: &'a Path, output: &Path, stage: &'a Path) -> Self {
        let names = output
            .file_name()
            .and_then(|s| s.to_str())
            .map(str::to_owned)
            .into_iter()
            .collect();
        Self {
            origin,
            stage,
            names,
            needed: BTreeSet::new(),
            directories: Vec::new(),
            symbols: BTreeMap::new(),
        }
    }

    pub(super) fn add(&mut self, command: &mut Command, input: &Path) -> io::Result<()> {
        let file = super::library_name(input)?;
        let table = metadata(input)?;
        let names = tags(&table, "(SONAME)")?;
        let name = match names.as_slice() {
            [] => file,
            [name] => name,
            _ => return Err(io::Error::other("multiple SONAME tags")),
        };
        if super::library_name(Path::new(name)).ok() != Some(name)
            || !super::same_file(input, &input.with_file_name(name)).unwrap_or(false)
        {
            return Err(io::Error::other(format!(
                "SONAME {name:?} does not resolve to {}",
                input.display()
            )));
        }
        if self.names.contains(name) || self.names.contains(file) {
            return Err(io::Error::other(format!(
                "conflicting shared library {file:?} with SONAME {name:?}"
            )));
        }
        self.needed.insert(name.to_owned());
        self.names.insert(name.to_owned());
        self.names.insert(file.to_owned());
        let directory = input.parent().unwrap();
        for prior in self
            .directories
            .iter()
            .take_while(|d| d.as_path() != directory)
        {
            let candidate = prior.join(name);
            if candidate.try_exists()? && !super::same_file(&candidate, input)? {
                return Err(io::Error::other(format!(
                    "{} is shadowed by {}",
                    input.display(),
                    candidate.display()
                )));
            }
        }
        if !self.directories.iter().any(|d| d == directory) {
            let path = runpath(self.origin, directory)?;
            self.directories.push(directory.to_owned());
            command
                .args(["-Wl,--enable-new-dtags", "-Xlinker"])
                .arg(format!("--rpath={path}"));
        }
        self.check_symbols(&table, input)?;
        command.arg("-Wl,--push-state,--no-as-needed");
        if !names.is_empty() {
            command.arg(input);
        } else {
            // An explicit path without a SONAME would otherwise become a non-relocatable DT_NEEDED.
            let lookup = self.stage.join("libs");
            std::fs::create_dir_all(&lookup)?;
            #[cfg(unix)]
            std::os::unix::fs::symlink(input, lookup.join(name))?;
            #[cfg(not(unix))]
            std::fs::copy(input, lookup.join(name))?;
            command
                .arg("-L")
                .arg(lookup)
                .arg("-Xlinker")
                .arg(format!("-l:{name}"));
        }
        command.arg("-Wl,--pop-state");
        Ok(())
    }

    fn check_symbols(&mut self, table: &str, path: &Path) -> io::Result<()> {
        for line in table.lines() {
            // Dynamic symbol columns are index, value, size, type, binding, visibility, section, name.
            let mut fields = line.split_whitespace().skip(4);
            if !matches!(fields.next(), Some("GLOBAL" | "WEAK" | "UNIQUE"))
                || !matches!(fields.next(), Some("DEFAULT" | "PROTECTED"))
                || matches!(fields.next(), None | Some("UND" | "ABS"))
            {
                continue;
            }
            let Some(name) = fields.next() else { continue };
            let symbol = name.split_once('@').map_or(name, |(base, _)| base);
            let owner = self
                .symbols
                .entry(symbol.to_owned())
                .or_insert_with(|| path.to_owned());
            if owner != path {
                return Err(io::Error::other(format!(
                    "conflicting dynamic symbol '{symbol}' in {} and {}",
                    owner.display(),
                    path.display()
                )));
            }
        }
        Ok(())
    }

    pub(super) fn validate(
        &mut self,
        artifact: &Path,
        expected_soname: Option<&str>,
    ) -> io::Result<usize> {
        if expected_soname.is_none() && self.directories.is_empty() {
            return Ok(0);
        }
        let table = metadata(artifact)?;
        if !tags(&table, "(SONAME)")?.into_iter().eq(expected_soname) {
            return Err(io::Error::other("unexpected shared library SONAME"));
        }
        let paths = self
            .directories
            .iter()
            .map(|path| runpath(self.origin, path))
            .collect::<io::Result<Vec<_>>>()?;
        let expected = (!paths.is_empty()).then(|| paths.join(":"));
        if !tags(&table, "(RPATH)")?.is_empty()
            || !tags(&table, "(RUNPATH)")?
                .into_iter()
                .eq(expected.as_deref())
        {
            return Err(io::Error::other("unexpected shared library RUNPATH"));
        }
        let needed = tags(&table, "(NEEDED)")?;
        for name in &self.needed {
            if !needed.contains(&name.as_str()) {
                return Err(io::Error::other(format!(
                    "missing shared library dependency {name:?}"
                )));
            }
        }
        let before = self.symbols.len();
        self.check_symbols(&table, artifact)?;
        Ok(self.symbols.len() - before)
    }
}
