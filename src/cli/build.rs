use super::input::Input;
use std::fs;
use std::path::{Path, PathBuf};

fn default_path(input: &Input<'_>, extension: &str) -> Result<PathBuf, String> {
    let (root, name) = match input {
        Input::File { path, .. } => (
            Path::new("."),
            Path::new(path).file_stem().ok_or("invalid file name")?,
        ),
        Input::Project(p) => (p.root(), p.app().name.as_ref()),
    };
    let dir = root.join(".vela");
    if dir.is_symlink() {
        return Err(format!("{} is a symlink", dir.display()));
    }
    fs::create_dir_all(&dir).map_err(|err| format!("{}: {err}", dir.display()))?;
    let mut name = name.to_owned();
    name.push(extension);
    Ok(dir.join(name))
}

fn destination(input: &Input<'_>, output: &Path) -> Result<(), String> {
    if matches!(
        output.file_name().and_then(|n| n.to_str()),
        Some("Vela.toml" | "Vela.lock")
    ) || output.extension().is_some_and(|ext| ext == "vela")
        || output.symlink_metadata().is_ok_and(|m| !m.is_file())
        || matches!(input, Input::File {path,..} if output.exists() && output.canonicalize().ok() == Path::new(path).canonicalize().ok())
    {
        return Err(format!("refusing to overwrite {}", output.display()));
    }
    Ok(())
}

fn publish(out: &Path, emit: impl FnOnce(&Path) -> Result<(), String>) -> Result<(), String> {
    let parent = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let report = |err| format!("{}: {err}", out.display());
    let staged = tempfile::tempdir_in(parent).map_err(report)?;
    let temp = staged.path().join("artifact");
    emit(&temp)?;
    fs::rename(temp, out).map_err(report)
}

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
fn emit(input: &Input<'_>, out: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let bytes = input
        .compile()?
        .emit_elf()
        .map_err(|err| input.render(err))?;
    fs::write(out, bytes)
        .and_then(|_| fs::set_permissions(out, fs::Permissions::from_mode(0o755)))
        .map_err(|e| e.to_string())
}

#[cfg(not(all(target_arch = "x86_64", target_os = "linux")))]
fn emit(_: &Input<'_>, _: &Path) -> Result<(), String> {
    Err("the development backend requires Linux x86-64".into())
}

pub fn build(input: &Input<'_>, output: Option<&str>) -> Result<(), String> {
    let path = match output {
        Some(path) => PathBuf::from(path),
        None => default_path(input, "")?,
    };
    destination(input, &path)?;
    let cached = if let Input::Project(project) = input {
        let artifact = project.build("native", b"fast", |out| emit(input, out))?;
        publish(&path, |out| {
            fs::copy(&artifact.path, out)
                .map(|_| ())
                .map_err(|e| e.to_string())
        })?;
        artifact.cached
    } else {
        publish(&path, |out| emit(input, out))?;
        false
    };
    eprintln!(
        "{} {}",
        if cached { "cached" } else { "built" },
        path.display()
    );
    Ok(())
}
