use super::{Project, create, digest, read_text, reject_link, validate_name};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::Builder;

pub(super) fn compiler_id() -> Result<&'static str, String> {
    use std::sync::OnceLock;
    static ID: OnceLock<Result<String, String>> = OnceLock::new();
    ID.get_or_init(|| {
        let executable = std::env::current_exe().map_err(|e| e.to_string())?;
        file_digest(&executable)
    })
    .as_deref()
    .map_err(Clone::clone)
}

const RECEIPT: &str = ".vela-checksum";

fn file_digest(path: &Path) -> Result<String, String> {
    reject_link(path)?;
    if !path.is_file() {
        return Err(format!("{}: expected a regular file", path.display()));
    }
    let mut file = fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let metadata = file.metadata().map_err(|e| e.to_string())?;
        hasher.update(metadata.permissions().mode().to_le_bytes());
    }
    if std::io::copy(&mut file, &mut hasher).map_err(|e| e.to_string())? == 0 {
        return Err(format!("{}: empty output", path.display()));
    }
    Ok(format!("{:x}", hasher.finalize()))
}

#[derive(Debug)]
pub struct Artifact {
    pub path: PathBuf,
    pub cached: bool,
}

fn private_directory(dir: &Path) -> Result<(), String> {
    reject_link(dir)?;
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
        .recursive(true)
        .create(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let metadata = fs::metadata(dir).map_err(|e| e.to_string())?;
        if metadata.uid() != rustix::process::geteuid().as_raw() || metadata.mode() & 0o022 != 0 {
            return Err(format!("{}: untrusted cache directory", dir.display()));
        }
    }
    Ok(())
}

impl Project {
    pub(super) fn cache(&self) -> Result<PathBuf, String> {
        let cache = if let Some(dir) = std::env::var_os("VELA_CACHE_DIR") {
            PathBuf::from(dir)
        } else {
            std::env::var_os("XDG_CACHE_HOME")
                .map(PathBuf::from)
                .or_else(|| std::env::home_dir().map(|home| home.join(".cache")))
                .ok_or("set VELA_CACHE_DIR to an absolute user-owned directory")?
                .join("vela")
        };
        Ok(cache)
    }

    pub(super) fn check_cache(&self, cache: &Path) -> Result<(), String> {
        if !cache.is_absolute()
            || cache
                .components()
                .any(|c| c == std::path::Component::ParentDir)
        {
            return Err("cache must be an absolute path without '..'".into());
        }
        for dir in cache.ancestors() {
            reject_link(dir)?;
        }
        for package in &self.packages {
            if let Some(root) = package.path.ancestors().nth(2)
                && cache.starts_with(root)
            {
                return Err(format!("cache must be outside package {}", package.name));
            }
        }
        private_directory(cache)
    }

    /// Reuse the current tool's verified artifact, or emit into an isolated directory.
    /// Include flags, target details and external link inputs in `inputs`.
    pub fn build(
        &self,
        target: &str,
        inputs: &[u8],
        emit: impl FnOnce(&Path) -> Result<(), String>,
    ) -> Result<Artifact, String> {
        let cache = self.cache()?;
        self.build_in(&cache, target, inputs, emit)
    }

    /// Like `build` with a caller-selected trusted, private cache directory.
    pub fn build_in(
        &self,
        cache: &Path,
        target: &str,
        inputs: &[u8],
        emit: impl FnOnce(&Path) -> Result<(), String>,
    ) -> Result<Artifact, String> {
        let app = self.app();
        validate_name(&app.name)?;
        let extension = match target {
            "wasm" => ".wasm",
            "native" => std::env::consts::EXE_SUFFIX,
            "object" => ".o",
            _ => return Err(format!("unknown build target {target}")),
        };
        let filename = format!("{}{extension}", app.name);
        let key = digest([
            compiler_id()?.as_bytes(),
            self.root.as_os_str().as_encoded_bytes(),
            app.fingerprint.as_bytes(),
            target.as_bytes(),
            inputs,
        ]);
        self.check_cache(cache)?;
        let slot = cache.join(key);
        private_directory(&slot)?;
        for entry in fs::read_dir(&slot).map_err(|e| e.to_string())? {
            let dir = entry.map_err(|e| e.to_string())?.path();
            let path = dir.join(&filename);
            if !dir.is_symlink()
                && let Ok(expected) = read_text(&dir.join(RECEIPT))
                && let Ok(actual) = file_digest(&path)
                && actual == expected
            {
                return Ok(Artifact { path, cached: true });
            }
        }
        let staged = Builder::new()
            .prefix("build-")
            .tempdir_in(&slot)
            .map_err(|e| e.to_string())?;
        let path = staged.path().join(&filename);
        emit(&path)?;
        create(&staged.path().join(RECEIPT), &file_digest(&path)?)?;
        let _ = staged.keep();
        Ok(Artifact {
            path,
            cached: false,
        })
    }
}
