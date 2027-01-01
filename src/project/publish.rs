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
            // Renaming over a file only requires directory write access.
            fs::OpenOptions::new()
                .write(true)
                .open(path)
                .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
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
        self.commit().map_err(|(error, _)| error)
    }

    pub fn restore(self) -> Result<(), String> {
        self.commit()
            .map_err(|(error, backup)| match backup.keep() {
                Ok((_, path)) => format!("{error}, original manifest saved to {}", path.display()),
                Err(e) => format!("{error}, failed to preserve backup: {e}"),
            })
    }

    fn commit(self) -> Result<(), (String, NamedTempFile)> {
        if let Some(original) = self.expected {
            match read_text(self.path) {
                Ok(text) if text == original => (),
                Ok(_) => {
                    let error = format!("{} changed during resolution", self.path.display());
                    return Err((error, self.staged));
                }
                Err(error) => return Err((error, self.staged)),
            }
            self.staged.persist(self.path)
        } else {
            self.staged.persist_noclobber(self.path)
        }
        .map_err(|e| (format!("{}: {e}", self.path.display()), e.file))?;
        Ok(())
    }
}
