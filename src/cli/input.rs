use super::USAGE;
use std::{
    fs,
    path::{Path, PathBuf},
};
use vela::project::{self, Entry, LockMode, Project};

pub enum Input<'a> {
    File { path: &'a str, source: String },
    Project(Project),
}

pub fn manifest(path: &Path) -> Option<PathBuf> {
    if path.is_dir() {
        Some(path.join("Vela.toml"))
    } else if path.file_name() == Some("Vela.toml".as_ref()) {
        Some(path.to_owned())
    } else {
        None
    }
}

impl<'a> Input<'a> {
    pub fn open(path: &'a str, mode: LockMode, entry: Entry) -> Result<Self, String> {
        let file = Path::new(path);
        if let Some(manifest) = manifest(file) {
            return entry.resolve(&manifest, mode).map(Self::Project);
        }
        if entry == Entry::Library {
            return Err("--lib requires a project directory or Vela.toml".into());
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

    pub fn library(&self) -> Option<&project::Package> {
        match self {
            Self::Project(project) if project.app().is_library() => Some(project.app()),
            _ => None,
        }
    }

    pub fn require_application(&self) -> Result<(), String> {
        if let Some(library) = self.library() {
            return Err(format!(
                "{}: an application with main is required. Build a library with --emit wasm or a C ABI target",
                library.path.display()
            ));
        }
        Ok(())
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
    let mut library = false;
    let mut args = args.iter().map(String::as_str);
    while let Some(arg) = args.next() {
        match arg {
            "--name" if name.is_none() => name = Some(super::value(arg, &mut args)?),
            "--lib" if !library => library = true,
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
    let name = name.unwrap_or(&fallback);
    if library {
        project::init_library(root, name)?;
    } else {
        project::init(root, name)?;
    }
    project::resolve(&root.join("Vela.toml"), LockMode::Default)?;
    Ok(())
}

pub fn dependency(command: &str, args: &[String]) -> Result<(), String> {
    use project::DependencyEdit as Edit;
    let (mut name, mut path, mut version) = (None, None, None);
    let mut project = None;
    let mut flags = args.iter().map(String::as_str);
    while let Some(flag) = flags.next() {
        match flag {
            "--path" if command == "add" && path.is_none() => {
                path = Some(Path::new(super::value(flag, &mut flags)?))
            }
            "--version" if command == "add" && version.is_none() => {
                version = Some(super::value(flag, &mut flags)?)
            }
            "--project" if project.is_none() => {
                project = Some(Path::new(super::value(flag, &mut flags)?))
            }
            "--offline" => (),
            arg if !arg.starts_with('-') && name.is_none() => name = Some(arg),
            _ => return Err(format!("unexpected argument '{flag}'\n{USAGE}")),
        }
    }
    let name = name.ok_or_else(|| format!("{command} requires a package name"))?;
    let (name, edit) = match (name.split_once('@'), path, version) {
        _ if command == "remove" => (name, Edit::Remove),
        (None, Some(dir), version) => (name, Edit::Path { dir, version }),
        (None, None, Some(version)) => (name, Edit::Vendor(version)),
        (Some((name, version)), None, None) if !version.is_empty() => (name, Edit::Vendor(version)),
        _ => return Err("add requires NAME@REQ, --path DIR or --version REQ".into()),
    };
    let root = project.unwrap_or(Path::new("."));
    let manifest = if root.is_dir() {
        root.join("Vela.toml")
    } else {
        root.to_owned()
    };
    project::edit_dependency(&manifest, name, edit)
}
