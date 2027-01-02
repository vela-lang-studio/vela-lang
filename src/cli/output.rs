use super::input::Input;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

fn identity(path: &Path) -> Result<PathBuf, String> {
    let err = |e| format!("{}: {e}", path.display());
    if path.try_exists().map_err(err)? {
        path.canonicalize().map_err(err)
    } else {
        let name = path.file_name().ok_or("missing output name")?;
        Ok(parent(path).canonicalize().map_err(err)?.join(name))
    }
}

pub fn same_file(a: &Path, b: &Path) -> Result<bool, String> {
    Ok(identity(a)? == identity(b)?)
}

pub fn new_evidence(file: &Path, bytes: &[u8]) -> Result<fs::File, String> {
    let err = |e| format!("{}: {e}", file.display());
    let mut tmp = tempfile::NamedTempFile::new_in(parent(file)).map_err(err)?;
    tmp.write_all(bytes).map_err(err)?;
    tmp.persist_noclobber(file).map_err(|e| err(e.error))
}

pub fn destination(input: &Input<'_>, output: &Path) -> Result<(), String> {
    artifact(output)?;
    if matches!(input, Input::File {path,..} if same_file(Path::new(path),output)?) {
        return Err(format!("refusing to overwrite {}", output.display()));
    }
    Ok(())
}

pub fn artifact(output: &Path) -> Result<(), String> {
    if output
        .to_str()
        .is_some_and(|s| s.ends_with(std::path::is_separator))
        || matches!(
            output.file_name().and_then(|n| n.to_str()),
            Some("Xeno.toml" | "Xeno.lock" | "Vela.toml" | "Vela.lock")
        )
        || output
            .extension()
            .is_some_and(|ext| ext == "xeno" || ext == "vela")
        || output
            .symlink_metadata()
            .is_ok_and(|m| !m.is_file() || output.extension().is_some_and(|ext| ext == "lean"))
    {
        return Err(format!("refusing to overwrite {}", output.display()));
    }
    Ok(())
}

pub fn publish(out: &Path, emit: impl FnOnce(&Path) -> Result<(), String>) -> Result<(), String> {
    let parent = parent(out);
    let report = |err| format!("{}: {err}", out.display());
    let staged = tempfile::tempdir_in(parent).map_err(report)?;
    let temp = staged.path().join("artifact");
    emit(&temp)?;
    fs::rename(temp, out).map_err(report)
}

pub fn publish_certificate(
    out: &Path,
    object: &[u8],
    witness: Option<(&Path, &[u8])>,
) -> Result<(), String> {
    let mut created = None;
    let result = publish(out, |temp| {
        fs::write(temp, object).map_err(|err| err.to_string())?;
        if let Some((path, text)) = witness {
            created = Some((path, new_evidence(path, text)?));
        }
        Ok(())
    });
    if let (Err(err), Some((path, file))) = (&result, created) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let id = |m: fs::Metadata| (m.dev(), m.ino());
            let same = file
                .metadata()
                .and_then(|f| path.symlink_metadata().map(|m| id(f) == id(m)));
            if !matches!(same, Ok(true)) {
                return Err(format!("{err}, witness path changed: {}", path.display()));
            }
        }
        drop(file);
        fs::remove_file(path)
            .map_err(|e| format!("{err}, cannot remove {}: {e}", path.display()))?;
    }
    result
}
