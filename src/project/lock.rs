use std::collections::BTreeSet;
use std::io::Write;
use std::path::Path;

use semver::Version;
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

use super::{LockMode, read_text, reject_link};

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Lock {
    pub format: u32,
    pub package: Vec<LockedPackage>,
}

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct LockedPackage {
    pub name: String,
    pub version: Version,
    pub source: String,
    pub checksum: Option<String>,
    pub dependencies: Vec<String>,
}

impl Lock {
    pub fn read(path: &Path, mode: LockMode) -> Result<Option<Self>, String> {
        reject_link(path)?;
        if !path
            .try_exists()
            .map_err(|e| format!("{}: {e}", path.display()))?
        {
            if mode == LockMode::Locked {
                return Err(format!("{} is required in locked mode", path.display()));
            }
            return Ok(None);
        }
        let lock: Self =
            toml::from_str(&read_text(path)?).map_err(|e| format!("{}: {e}", path.display()))?;
        if lock.format != 1 || lock.package.is_empty() {
            return Err(format!("{}: unsupported lock file", path.display()));
        }
        let mut seen = BTreeSet::new();
        let mut referenced = BTreeSet::<&String>::new();
        for (index, p) in lock.package.iter().enumerate() {
            let valid_source = if index + 1 == lock.package.len() {
                p.source == "." && p.checksum.is_none()
            } else if let Some(relative) = p.source.strip_prefix("path:") {
                !relative.is_empty() && Path::new(relative).is_relative() && p.checksum.is_none()
            } else {
                p.source == format!("vendor:{}/{}", p.name, p.version)
                    && p.checksum
                        .as_ref()
                        .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            };
            if !valid_source
                // An old lock may predate a newly reserved word. The live manifest is stricter.
                || !crate::parse::identifier_spelling(&p.name)
                || p.dependencies.windows(2).any(|pair| pair[0] >= pair[1])
                || p.dependencies.iter().any(|dep| !seen.contains(dep))
                || !seen.insert(&p.name)
            {
                return Err(format!(
                    "{}: invalid lock entry for {}",
                    path.display(),
                    p.name
                ));
            }
            referenced.extend(&p.dependencies);
        }
        // Edges point strictly backwards, so only the last package can be unreferenced.
        if referenced.len() + 1 != seen.len() {
            return Err(format!(
                "{}: unreachable package in lock file",
                path.display()
            ));
        }
        Ok(Some(lock))
    }

    pub fn commit(
        &self,
        path: &Path,
        previous: Option<&Self>,
        mode: LockMode,
    ) -> Result<(), String> {
        if previous == Some(self) {
            return Ok(());
        }
        if mode == LockMode::Locked {
            return Err(format!("{} is out of date", path.display()));
        }
        let data = toml::to_string(self).map_err(|e| e.to_string())?;
        let mut file = NamedTempFile::new_in(path.parent().unwrap()).map_err(|e| e.to_string())?;
        file.write_all(data.as_bytes()).map_err(|e| e.to_string())?;
        if Self::read(path, mode)?.as_ref() != previous {
            return Err(format!("{} changed during resolution", path.display()));
        }
        if previous.is_some() {
            file.persist(path)
        } else {
            file.persist_noclobber(path)
        }
        .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(())
    }
}
