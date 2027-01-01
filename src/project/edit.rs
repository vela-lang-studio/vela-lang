use std::{fs, io::Write, path::Path};
use tempfile::NamedTempFile;
use toml_edit::{DocumentMut, InlineTable, table, value};

use super::{LockMode, lock::Lock, read_text, resolve, validate_name};

pub fn add_path(manifest: &Path, name: &str, path: &Path) -> Result<(), String> {
    validate_name(name)?;
    let root = resolve::project_root(manifest)?;
    let manifest = root.join("Vela.toml");
    let lock_path = root.join("Vela.lock");
    let previous = Lock::read(&lock_path, LockMode::Default)?;
    let original = read_text(&manifest)?;
    let mut doc = original
        .parse::<DocumentMut>()
        .map_err(|e| format!("{}: {e}", manifest.display()))?;
    let dependencies = doc
        .entry("dependencies")
        .or_insert_with(table)
        .as_table_like_mut()
        .ok_or("expected a dependencies table")?;
    if dependencies.contains_key(name) {
        return Err(format!("direct dependency {name} already exists"));
    }
    let dir = resolve::directory(&root.join(path))?;
    let mut spec = InlineTable::new();
    spec.insert("path", resolve::relative(&root, &dir)?.into());
    dependencies.insert(name, value(spec));
    let edited = doc.to_string();
    let (_, next) = resolve::plan(&root, &edited, previous.as_ref(), LockMode::Default)?;

    let permissions = fs::metadata(&manifest)
        .map_err(|e| e.to_string())?
        .permissions();
    let stage = |text: &str| -> std::io::Result<NamedTempFile> {
        let mut file = NamedTempFile::new_in(&root)?;
        file.write_all(text.as_bytes())?;
        file.as_file().set_permissions(permissions.clone())?;
        Ok(file)
    };
    let replacement = stage(&edited).map_err(|e| e.to_string())?;
    let backup = stage(&original).map_err(|e| e.to_string())?;
    if read_text(&manifest)? != original {
        return Err(format!("{} changed during resolution", manifest.display()));
    }
    replacement.persist(&manifest).map_err(|e| e.to_string())?;
    if let Err(error) = next.commit(&lock_path, previous.as_ref(), LockMode::Default) {
        backup
            .persist(&manifest)
            .map_err(|e| format!("{error}, cannot restore manifest: {e}"))?;
        return Err(error);
    }
    Ok(())
}
