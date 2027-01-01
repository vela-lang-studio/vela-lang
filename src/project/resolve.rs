use semver::{Version, VersionReq};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::lock::{Lock, LockedPackage};
use super::{LockMode, Package, Project, read_text, reject_link, validate_name};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    package: Identity,
    #[serde(default)]
    dependencies: BTreeMap<String, Dependency>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Identity {
    name: String,
    version: Version,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Dependency {
    path: PathBuf,
    version: Option<VersionReq>,
}

fn manifest_at(dir: &Path) -> Result<Manifest, String> {
    let path = dir.join("Vela.toml");
    let manifest: Manifest =
        toml::from_str(&read_text(&path)?).map_err(|e| format!("{}: {e}", path.display()))?;
    validate_name(&manifest.package.name).map_err(|e| format!("{}: {e}", path.display()))?;
    for name in manifest.dependencies.keys() {
        validate_name(name).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(manifest)
}

fn relative(root: &Path, dir: &Path) -> Result<String, String> {
    let mut prefix = String::new();
    for parent in root.ancestors() {
        if let Ok(suffix) = dir.strip_prefix(parent) {
            let path = suffix.to_str().ok_or("non-UTF-8 dependency path")?;
            return Ok(format!(
                "{prefix}{}",
                path.replace(std::path::MAIN_SEPARATOR, "/")
            ));
        }
        prefix.push_str("../");
    }
    Err(format!("{} is not on the project volume", dir.display()))
}

fn directory(path: &Path) -> Result<PathBuf, String> {
    reject_link(path)?;
    path.canonicalize()
        .map_err(|e| format!("{}: {e}", path.display()))
}

enum Step {
    Visit(Node),
    Finish(String),
}

struct Node {
    dir: PathBuf,
    manifest: Manifest,
}

fn select(root: &Path) -> Result<Vec<Node>, String> {
    let mut pending = vec![Step::Visit(Node {
        dir: root.to_owned(),
        manifest: manifest_at(root)?,
    })];
    let mut nodes: BTreeMap<String, Node> = BTreeMap::new();
    let mut order = Vec::new();
    let mut active = Vec::new();
    while let Some(step) = pending.pop() {
        match step {
            Step::Visit(Node { dir, manifest }) => {
                let name = manifest.package.name.clone();
                if let Some(start) = active.iter().position(|n| n == &name) {
                    return Err(format!(
                        "dependency cycle: {} -> {name}",
                        active[start..].join(" -> ")
                    ));
                }
                if let Some(existing) = nodes.get(&name) {
                    if existing.dir != dir {
                        return Err(format!(
                            "conflicting sources for {name}: {} and {}",
                            existing.dir.display(),
                            dir.display()
                        ));
                    }
                    continue;
                }
                active.push(name.clone());
                pending.push(Step::Finish(name.clone()));
                for (dep_name, dep) in manifest.dependencies.iter().rev() {
                    let child = directory(&dir.join(&dep.path))?;
                    let dependency = manifest_at(&child)?;
                    if &dependency.package.name != dep_name {
                        return Err(format!(
                            "{name} requires {dep_name}, found {} at {}",
                            dependency.package.name,
                            child.display()
                        ));
                    }
                    if let Some(version) = &dep.version {
                        let actual = &dependency.package.version;
                        if !version.matches(actual) {
                            return Err(format!(
                                "{name} requires {dep_name} {version}, found {actual}"
                            ));
                        }
                    }
                    pending.push(Step::Visit(Node {
                        dir: child,
                        manifest: dependency,
                    }));
                }
                nodes.insert(name, Node { dir, manifest });
            }
            Step::Finish(name) => {
                active.pop();
                order.push(name);
            }
        }
    }
    Ok(order
        .into_iter()
        .map(|key| nodes.remove(&key).unwrap())
        .collect())
}

pub fn resolve(manifest: &Path, mode: LockMode) -> Result<Project, String> {
    if manifest.file_name() != Some("Vela.toml".as_ref()) {
        return Err(format!("{}: expected Vela.toml", manifest.display()));
    }
    let dir = manifest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let root = directory(dir)?;
    let lock_path = root.join("Vela.lock");
    let previous = Lock::read(&lock_path, mode)?;
    let mut packages = Vec::new();
    let mut lock = Lock {
        format: 1,
        package: Vec::new(),
    };
    for Node { dir, manifest } in select(&root)? {
        let Identity { name, version } = manifest.package;
        let dependencies: Vec<_> = manifest.dependencies.into_keys().collect();
        let src = dir.join("src");
        reject_link(&src)?;
        let (file, source) = if dir == root {
            ("main.vela", ".".to_owned())
        } else {
            ("lib.vela", format!("path:{}", relative(&root, &dir)?))
        };
        let path = src.join(file);
        packages.push(Package {
            name: name.clone(),
            version: version.to_string(),
            dependencies: dependencies.clone(),
            source: read_text(&path)?,
            path,
        });
        lock.package.push(LockedPackage {
            name,
            version,
            source,
            dependencies,
        });
    }
    lock.commit(&lock_path, previous.as_ref(), mode)?;
    Ok(Project { root, packages })
}
