use std::collections::BTreeSet;
use std::path::Path;

use semver::Version;
use serde::{Deserialize, Serialize};

use super::{LockMode, publish::Change, read_text, reject_link};

pub(super) struct Previous {
    pub lock: Lock,
    pub text: String,
}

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
    pub fn read(path: &Path, mode: LockMode) -> Result<Option<Previous>, String> {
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
        let text = read_text(path)?;
        let lock: Self = toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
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
                || !crate::frontend::identifier_spelling(&p.name)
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
        Ok(Some(Previous { lock, text }))
    }

    pub fn prepare<'a>(
        &self,
        path: &'a Path,
        previous: Option<&'a Previous>,
        mode: LockMode,
    ) -> Result<Option<Change<'a>>, String> {
        if previous.is_some_and(|old| &old.lock == self) {
            return Ok(None);
        }
        if mode == LockMode::Locked {
            return Err(format!("{} is out of date", path.display()));
        }
        let data = toml::to_string(self).map_err(|e| e.to_string())?;
        Change::stage(path, previous.map(|old| old.text.as_str()), &data).map(Some)
    }
}
