//! Local Vela packages and reproducible builds.
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

mod build;
mod lock;
mod resolve;

pub use build::Artifact;
pub use resolve::resolve;

fn create(path: &Path, contents: &str) -> Result<(), String> {
    fs::File::create_new(path)
        .and_then(|mut file| file.write_all(contents.as_bytes()))
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn validate_name(name: &str) -> Result<(), String> {
    const RESERVED: &[&str] = &[
        "fn",
        "pub",
        "let",
        "mut",
        "if",
        "else",
        "while",
        "return",
        "true",
        "false",
        "extern",
        "io",
        "vec",
        "text",
        "math",
        "std",
        "i64",
        "bool",
        "str",
        "Vec",
        "requires",
        "ensures",
        "result",
        "invariant",
        "assert",
    ];
    if name.is_empty()
        || name.as_bytes()[0].is_ascii_digit()
        || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        || RESERVED.contains(&name)
    {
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

pub fn init(root: &Path, name: &str) -> Result<(), String> {
    validate_name(name)?;
    reject_link(root)?;
    reject_link(&root.join("src"))?;
    for file in ["Vela.toml", "Vela.lock", "src/main.vela"] {
        let path = root.join(file);
        match fs::symlink_metadata(&path) {
            Ok(_) => return Err(format!("{} already exists", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(format!("{}: {e}", path.display())),
        }
    }
    let src = root.join("src");
    fs::create_dir_all(&src).map_err(|e| format!("{}: {e}", src.display()))?;
    let manifest = format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n\n[dependencies]\n");
    create(&root.join("Vela.toml"), &manifest)?;
    create(
        &src.join("main.vela"),
        "fn main() -> i64 {\n    return 42;\n}\n",
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockMode {
    Default,
    Locked,
    Update,
}

#[derive(Debug)]
pub struct Project {
    pub root: PathBuf,
    pub packages: Vec<Package>,
}

impl Project {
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
