use super::input::Input;
use std::fs;
use std::path::{Path, PathBuf};
use vela::NativeTarget;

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
fn elf(input: &Input<'_>, out: &Path) -> Result<(), String> {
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
fn elf(_: &Input<'_>, _: &Path) -> Result<(), String> {
    Err("the development backend requires Linux x86-64".into())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Development,
    Release,
    Wasm,
}

#[derive(Default)]
pub struct Options {
    output: Option<PathBuf>,
    target: Option<Target>,
    links: Vec<PathBuf>,
    allow_ffi: bool,
}

impl Options {
    pub fn option<'a>(
        &mut self,
        flag: &str,
        flags: &mut impl Iterator<Item = &'a str>,
    ) -> Result<(), String> {
        let mut value = || {
            flags
                .next()
                .filter(|s| !s.starts_with('-'))
                .ok_or_else(|| format!("missing value for {flag}"))
        };
        match flag {
            "-o" if self.output.is_none() => self.output = Some(PathBuf::from(value()?)),
            "--link" => self.links.push(PathBuf::from(value()?)),
            "--allow-ffi" if !self.allow_ffi => self.allow_ffi = true,
            "--release" if self.target.is_none() => self.target = Some(Target::Release),
            "--emit" | "--target" if self.target.is_none() => {
                self.target = Some(match value()? {
                    "wasm" => Target::Wasm,
                    name => return Err(format!("unknown target '{name}'")),
                })
            }
            _ => return Err(format!("unexpected build option '{flag}'")),
        }
        Ok(())
    }

    pub fn run(&self, input: &Input<'_>) -> Result<(), String> {
        let target = self.target.unwrap_or(Target::Development);
        let (extension, key) = match target {
            Target::Development => ("", Some("native")),
            Target::Wasm => (".wasm", Some("wasm")),
            Target::Release => ("", None),
        };
        if !self.links.is_empty() && target != Target::Release {
            return Err("--link requires --release".into());
        }
        let emit = |out: &Path| match target {
            Target::Release => {
                let p = input.compile()?;
                if (p.has_c_imports() || !self.links.is_empty()) && !self.allow_ffi {
                    return Err("C imports and link inputs require --allow-ffi".into());
                }
                p.build_native(NativeTarget::Executable, out, &self.links)
                    .map_err(|err| input.render(err))
            }
            Target::Development => elf(input, out),
            Target::Wasm => {
                let bytes = input
                    .compile()?
                    .emit_wasm()
                    .map_err(|err| input.render(err))?;
                fs::write(out, bytes).map_err(|e| e.to_string())
            }
        };
        let path = match &self.output {
            Some(path) => path.clone(),
            None => default_path(input, extension)?,
        };
        destination(input, &path)?;
        if let Ok(existing) = path.canonicalize()
            && self
                .links
                .iter()
                .any(|link| link.canonicalize().as_ref().ok() == Some(&existing))
        {
            return Err("cannot overwrite a link input".into());
        }
        let cached = if let (Input::Project(project), Some(key)) = (input, key) {
            let artifact = project.build(key, b"", emit)?;
            publish(&path, |out| {
                fs::copy(&artifact.path, out)
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            })?;
            artifact.cached
        } else {
            publish(&path, emit)?;
            false
        };
        eprintln!(
            "{} {}",
            if cached { "cached" } else { "built" },
            path.display()
        );
        Ok(())
    }
}
