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

pub fn new_evidence(file: &Path, bytes: &[u8]) -> Result<(), String> {
    let err = |e| format!("{}: {e}", file.display());
    let mut tmp = tempfile::NamedTempFile::new_in(parent(file)).map_err(err)?;
    tmp.write_all(bytes).map_err(err)?;
    tmp.persist_noclobber(file).map_err(|e| err(e.error))?;
    Ok(())
}

pub fn destination(input: &Input<'_>, output: &Path) -> Result<(), String> {
    if matches!(
        output.file_name().and_then(|n| n.to_str()),
        Some("Vela.toml" | "Vela.lock")
    ) || output.extension().is_some_and(|ext| ext == "vela")
        || output.symlink_metadata().is_ok_and(|m| !m.is_file())
        || matches!(input, Input::File {path,..} if same_file(Path::new(path),output)?)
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
