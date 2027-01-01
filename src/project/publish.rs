use super::read_text;
use std::{fs, io::Write, path::Path};
use tempfile::NamedTempFile;

pub(super) struct Change<'a> {
    path: &'a Path,
    expected: Option<&'a str>,
    staged: NamedTempFile,
}

impl<'a> Change<'a> {
    pub fn stage(path: &'a Path, expected: Option<&'a str>, text: &str) -> Result<Self, String> {
        let error = |e| format!("{}: {e}", path.display());
        let mut staged = NamedTempFile::new_in(path.parent().unwrap()).map_err(error)?;
        staged.write_all(text.as_bytes()).map_err(error)?;
        if expected.is_some() {
            let meta = fs::symlink_metadata(path).map_err(error)?;
            if !meta.is_file() {
                return Err(format!("{}: expected a regular file", path.display()));
            }
            #[cfg(unix)]
            if std::os::unix::fs::MetadataExt::nlink(&meta) != 1 {
                return Err(format!("{}: hard link not allowed", path.display()));
            }
            if meta.permissions().readonly() {
                return Err(format!("{} is read-only", path.display()));
            }
            staged
                .as_file()
                .set_permissions(meta.permissions())
                .map_err(error)?;
        }
        Ok(Self {
            path,
            expected,
            staged,
        })
    }

    pub fn publish(self) -> Result<(), String> {
        if let Some(original) = self.expected {
            if read_text(self.path)? != original {
                return Err(format!("{} changed during resolution", self.path.display()));
            }
            self.staged.persist(self.path)
        } else {
            self.staged.persist_noclobber(self.path)
        }
        .map_err(|e| format!("{}: {e}", self.path.display()))?;
        Ok(())
    }
}
