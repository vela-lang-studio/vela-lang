use super::USAGE;
use std::{fs, path::Path};
use vela::project::{self, LockMode, Project};

pub enum Input<'a> {
    File { path: &'a str, source: String },
    Project(Project),
}

impl<'a> Input<'a> {
    pub fn open(path: &'a str, mode: LockMode) -> Result<Self, String> {
        let file = Path::new(path);
        if file.is_dir() {
            return project::resolve(&file.join("Vela.toml"), mode).map(Self::Project);
        }
        if file.file_name() == Some("Vela.toml".as_ref()) {
            return project::resolve(file, mode).map(Self::Project);
        }
        if mode != LockMode::Default {
            return Err("lock options require a project directory or Vela.toml".into());
        }
        let source = fs::read_to_string(file).map_err(|err| format!("{path}: {err}"))?;
        Ok(Self::File { path, source })
    }

    pub fn compile(&self) -> Result<vela::Program, String> {
        match self {
            Self::File { source, .. } => vela::compile(source),
            Self::Project(p) => p.compile(),
        }
        .map_err(|err| self.render(err))
    }

    pub fn render(&self, err: vela::Diagnostic) -> String {
        match self {
            Self::File { path, source } => err.render(path, source),
            Self::Project(p) => p.render(&err),
        }
    }
}

pub fn init(args: &[String]) -> Result<(), String> {
    let (mut name, mut dir) = (None, None);
    let mut args = args.iter().map(String::as_str);
    while let Some(arg) = args.next() {
        match arg {
            "--name" if name.is_none() => name = Some(super::value(arg, &mut args)?),
            path if !path.starts_with('-') && dir.is_none() => dir = Some(Path::new(path)),
            _ => return Err(USAGE.into()),
        }
    }
    let root = dir.unwrap_or_else(|| Path::new("."));
    let absolute = std::path::absolute(root).map_err(|e| e.to_string())?;
    let fallback = absolute
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .replace('-', "_");
    project::init(root, name.unwrap_or(&fallback))?;
    project::resolve(&root.join("Vela.toml"), LockMode::Default)?;
    Ok(())
}

pub fn add(args: &[String]) -> Result<(), String> {
    let (mut name, mut path) = (None, None);
    let mut flags = args.iter().map(String::as_str);
    while let Some(flag) = flags.next() {
        match flag {
            "--path" if path.is_none() => path = Some(Path::new(super::value(flag, &mut flags)?)),
            "--offline" => (),
            arg if !arg.starts_with('-') && name.is_none() => name = Some(arg),
            _ => return Err(format!("unexpected argument '{flag}'\n{USAGE}")),
        }
    }
    project::add_path(
        Path::new("Vela.toml"),
        name.ok_or(USAGE)?,
        path.ok_or(USAGE)?,
    )
}
