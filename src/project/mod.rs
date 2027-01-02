//! Local Xeno packages and reproducible builds.
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

mod build;
mod edit;
#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
mod elf;
#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
pub use elf::DevelopmentElf;
mod lock;
mod publish;
mod resolve;
mod test;

pub use build::Artifact;
pub use edit::{DependencyEdit, edit_dependency};
pub use resolve::resolve;
pub use test::ProjectTest;

fn create(path: &Path, contents: &str) -> Result<(), String> {
    fs::File::create_new(path)
        .and_then(|mut file| file.write_all(contents.as_bytes()))
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn validate_name(name: &str) -> Result<(), String> {
    if !crate::frontend::is_identifier(name) || crate::frontend::builtin_module(name) {
        return Err(format!("invalid package name {name:?}"));
    }
    Ok(())
}

fn reject_link(path: &Path) -> Result<(), String> {
    if path.is_symlink() {
        return Err(format!("{}: symlink not allowed", path.display()));
    }
    Ok(())
}

fn reject_linked_components(path: &Path) -> Result<(), String> {
    // Canonicalizing first would silently follow an intermediate symlink.
    let mut prefix = PathBuf::new();
    for component in path.components() {
        prefix.push(component);
        reject_link(&prefix)?;
    }
    Ok(())
}

// The directory stays in place while the manifest and lock are replaced.
#[cfg(unix)]
fn lock_directory(root: &Path, mode: LockMode) -> Result<fs::File, String> {
    let error = |e| format!("cannot lock project {}: {e}", root.display());
    let dir = fs::File::open(root).map_err(error)?;
    if mode == LockMode::Locked {
        dir.lock_shared().map_err(error)?;
    } else {
        dir.lock().map_err(error)?;
    }
    Ok(dir)
}

const APPLICATION: &str = "src/main.xeno";
const LIBRARY: &str = "src/lib.xeno";

pub fn init(root: &Path, name: &str) -> Result<(), String> {
    init_package(
        root,
        name,
        APPLICATION,
        "fn main() -> i64 {\n    return 42;\n}\n",
    )
}

pub fn init_library(root: &Path, name: &str) -> Result<(), String> {
    init_package(
        root,
        name,
        LIBRARY,
        "pub fn answer() -> i64\n    ensures result == 42;\n{\n    return 42;\n}\n",
    )
}

// A dangling symlink still occupies the name.
fn entry_exists(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Which source file the root package contributes to this build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entry {
    /// Prefer the application and fall back to the library.
    Auto,
    /// Select the library even when both files exist.
    Library,
    /// Use the library when present, otherwise resolve the application's dependencies.
    PreferLibrary,
}

impl Entry {
    fn path(self, dir: &Path) -> Result<PathBuf, String> {
        reject_link(&dir.join("src"))?;
        let library = dir.join(LIBRARY);
        if self == Self::Library || (self == Self::PreferLibrary && entry_exists(&library)?) {
            return Ok(library);
        }
        let app = dir.join(APPLICATION);
        if entry_exists(&app)? {
            Ok(app)
        } else if entry_exists(&library)? {
            Ok(library)
        } else {
            Err(format!(
                "{}: expected {APPLICATION} or {LIBRARY}",
                dir.display()
            ))
        }
    }
}

fn init_package(root: &Path, name: &str, entry: &str, source: &str) -> Result<(), String> {
    validate_name(name)?;
    reject_linked_components(root)?;
    reject_link(&root.join("src"))?;
    for file in ["Xeno.toml", "Xeno.lock", APPLICATION, LIBRARY] {
        let path = root.join(file);
        if entry_exists(&path)? {
            return Err(format!("{} already exists", path.display()));
        }
    }
    let src = root.join("src");
    fs::create_dir_all(&src).map_err(|e| format!("{}: {e}", src.display()))?;
    let manifest = format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n\n[dependencies]\n");
    create(&root.join("Xeno.toml"), &manifest)?;
    create(&root.join(entry), source)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockMode {
    Default,
    Locked,
    Update,
}

/// A resolved snapshot. The sources and their cache fingerprints change together.
///
/// ```compile_fail
/// fn tamper(project: &mut xeno::project::Project) {
///     project.packages[0].source.clear();
/// }
/// ```
#[derive(Debug)]
pub struct Project {
    root: PathBuf,
    packages: Vec<Package>,
}

impl Project {
    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn packages(&self) -> &[Package] {
        &self.packages
    }

    fn sources(&self) -> impl Iterator<Item = (usize, &Package)> {
        self.packages.iter().scan(0, |next, package| {
            let base = *next;
            // Each file owns its EOF position too.
            *next += package.source.len() + 1;
            Some((base, package))
        })
    }

    /// Compile in dependency order. Only an application supplies main.
    pub fn compile(&self) -> Result<crate::Program, crate::Diagnostic> {
        crate::frontend::compile_modules(self.modules())
    }

    fn modules(&self) -> impl Iterator<Item = crate::frontend::Module<'_>> {
        self.sources()
            .map(|(base, package)| crate::frontend::Module {
                package: Some((&package.name, &package.version)),
                library: package.is_library(),
                dependencies: &package.dependencies,
                source: &package.source,
                base,
            })
    }

    /// Interpret a diagnostic offset against the same snapshot used for compilation.
    pub fn render(&self, err: &crate::Diagnostic) -> String {
        let Some(at) = err.offset else {
            return format!("error: {}", err.message);
        };
        let Some((base, package)) = self.sources().take_while(|(base, _)| *base <= at).last()
        else {
            return format!("error: {}", err.message);
        };
        err.render_at(&package.path.to_string_lossy(), &package.source, at - base)
    }

    /// The root package, whether an application or a library.
    pub fn app(&self) -> &Package {
        self.packages
            .last()
            .expect("resolved graph contains the root")
    }
}

#[derive(Debug)]
pub struct Package {
    pub name: String,
    pub version: String,
    pub dependencies: Vec<String>,
    pub path: PathBuf,
    pub source: String,
    pub fingerprint: String,
}

impl Package {
    pub fn is_library(&self) -> bool {
        self.path.ends_with(LIBRARY)
    }
}

fn read_text(path: &Path) -> Result<String, String> {
    reject_link(path)?;
    if !path.is_file() {
        return Err(format!("{}: expected a regular file", path.display()));
    }
    fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn digest<'a>(inputs: impl IntoIterator<Item = &'a [u8]>) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    for data in inputs {
        hasher.update((data.len() as u64).to_le_bytes());
        hasher.update(data);
    }
    format!("{:x}", hasher.finalize())
}
