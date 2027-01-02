use semver::{Version, VersionReq};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use super::lock::{Lock, LockedPackage};
use super::{Entry, LockMode, Package, Project, digest, read_text, reject_link, validate_name};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Manifest {
    package: Identity,
    #[serde(default)]
    dependencies: BTreeMap<String, Dependency>,
}

impl Manifest {
    pub fn parse(path: &Path, text: &str) -> Result<Self, String> {
        let manifest: Self =
            toml::from_str(text).map_err(|e| format!("{}: {e}", path.display()))?;
        for name in std::iter::once(&manifest.package.name).chain(manifest.dependencies.keys()) {
            validate_name(name).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        Ok(manifest)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Identity {
    name: String,
    version: Version,
}

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Dependency {
    Requirement(VersionReq),
    Path {
        path: PathBuf,
        version: Option<VersionReq>,
    },
    Vendor {
        version: VersionReq,
    },
}

pub(super) fn relative(root: &Path, dir: &Path) -> Result<String, String> {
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

pub(super) fn directory(path: &Path) -> Result<PathBuf, String> {
    super::reject_linked_components(path)?;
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
    source: String,
    path: PathBuf,
    text: String,
    content: String,
}

fn load(root: &Path, dir: PathBuf, source: String, choices: &Choices) -> Result<Node, String> {
    let manifest_path = dir.join("Vela.toml");
    let (raw, entry) = if dir == root {
        (choices.root_manifest.to_owned(), choices.entry)
    } else {
        (read_text(&manifest_path)?, Entry::Library)
    };
    let path = entry.path(&dir)?;
    let text = read_text(&path)?;
    let content = digest([raw.as_bytes(), text.as_bytes()]);
    if choices.mode != LockMode::Update
        && source.starts_with("vendor:")
        && let Some(pin) = choices
            .previous
            .and_then(|l| l.package.iter().find(|p| p.source == source))
        && pin.checksum.as_deref() != Some(&content)
    {
        return Err(format!(
            "checksum mismatch for {source}, restore its contents or update"
        ));
    }
    let manifest = Manifest::parse(&manifest_path, &raw)?;
    Ok(Node {
        dir,
        manifest,
        source,
        path,
        text,
        content,
    })
}

enum Failure {
    Conflict(String, BTreeSet<String>),
    Invalid(String),
}

impl Failure {
    fn conflict<'a>(message: String, causes: impl IntoIterator<Item = &'a String>) -> Self {
        Self::Conflict(message, causes.into_iter().cloned().collect())
    }
}

impl From<String> for Failure {
    fn from(s: String) -> Self {
        Self::Invalid(s)
    }
}

fn vendor_versions(root: &Path, name: &str, req: &VersionReq) -> Result<Vec<Version>, String> {
    let vendor = root.join("vendor");
    reject_link(&vendor)?;
    let dir = vendor.join(name);
    reject_link(&dir)?;
    let mut versions = Vec::new();
    if !dir.try_exists().map_err(|e| e.to_string())? {
        return Ok(versions);
    }
    for entry in std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        if let Ok(version) = Version::parse(&entry.file_name().to_string_lossy())
            && req.matches(&version)
        {
            versions.push(version);
        }
    }
    versions.sort_unstable();
    Ok(versions)
}

struct Choice {
    name: String,
    first_request: String,
    versions: Vec<Version>,
    // The original request and rejected alternatives may depend on earlier choices.
    causes: BTreeSet<String>,
}

struct Choices<'a> {
    root_manifest: &'a str,
    entry: Entry,
    previous: Option<&'a Lock>,
    mode: LockMode,
    keep_pins: bool,
    picks: Vec<Choice>,
}

impl Choices<'_> {
    fn choose(
        &mut self,
        root: &Path,
        parents: &[String],
        name: &str,
        req: &VersionReq,
    ) -> Result<Version, Failure> {
        let parent = parents.last().expect("the requesting package is active");
        let request = format!("{parent} requires {name} {req}");
        let previous = self.previous.and_then(|lock| {
            lock.package
                .iter()
                .find(|p| p.name == name && p.source.starts_with("vendor:"))
        });
        let locked = previous.filter(|p| req.matches(&p.version));
        if self.keep_pins && previous.is_some() && locked.is_none() {
            return Err(Failure::conflict(
                format!("pin does not satisfy {request}"),
                parents,
            ));
        }
        if let Some(choice) = self.picks.iter().find(|p| p.name == name) {
            let selected = choice.versions.last().unwrap();
            if !req.matches(selected) {
                let reason = format!(
                    "version conflict: {}, {request}, selected {selected}",
                    choice.first_request
                );
                return Err(Failure::conflict(
                    reason,
                    parents.iter().chain([&choice.name]),
                ));
            }
            return Ok(selected.clone());
        }
        reject_link(&root.join("vendor"))?;
        reject_link(&root.join("vendor").join(name))?;
        let versions = if self.mode == LockMode::Locked {
            let package = locked.ok_or_else(|| format!("Vela.lock does not satisfy {request}"))?;
            vec![package.version.clone()]
        } else {
            let mut available =
                vendor_versions(root, name, req).map_err(|e| format!("{request}: {e}"))?;
            if self.mode == LockMode::Default
                && let Some(pin) = locked
            {
                let index = available
                    .iter()
                    .position(|v| v == &pin.version)
                    .ok_or_else(|| {
                        format!(
                            "{} {} pinned in Vela.lock is missing, restore it or update",
                            name, pin.version
                        )
                    })?;
                let preferred = available.remove(index);
                if self.keep_pins {
                    available.clear();
                }
                available.push(preferred);
            }
            available
        };
        let Some(selected) = versions.last().cloned() else {
            return Err(Failure::conflict(
                format!("{request}, no compatible vendor version"),
                parents,
            ));
        };
        self.picks.push(Choice {
            name: name.into(),
            first_request: request,
            causes: parents.iter().cloned().collect(),
            versions,
        });
        Ok(selected)
    }

    // Only change choices that could affect at least one rejected candidate.
    fn retry(&mut self, mut causes: BTreeSet<String>) -> bool {
        while let Some(mut pick) = self.picks.pop() {
            if !causes.remove(&pick.name) {
                continue;
            }
            causes.append(&mut pick.causes);
            pick.versions.pop();
            if !pick.versions.is_empty() {
                pick.causes = causes;
                self.picks.push(pick);
                return true;
            }
        }
        false
    }
}

fn select(
    root: &Path,
    root_manifest: &str,
    entry: Entry,
    previous: Option<&Lock>,
    mode: LockMode,
) -> Result<Vec<Node>, String> {
    let mut choices = Choices {
        root_manifest,
        entry,
        previous,
        mode,
        keep_pins: mode == LockMode::Default
            && previous.is_some_and(|lock| lock.package.iter().any(|p| p.checksum.is_some())),
        picks: Vec::new(),
    };
    // An older candidate may remove or replace any of its transitive dependencies.
    loop {
        match attempt(root, &mut choices) {
            Ok(nodes) => return Ok(nodes),
            Err(Failure::Invalid(e)) => return Err(e),
            Err(Failure::Conflict(e, causes)) => {
                if choices.retry(causes) {
                    continue;
                }
                // Only relax existing pins after trying every compatible new choice.
                if !choices.keep_pins {
                    return Err(e);
                }
                choices.keep_pins = false;
            }
        }
    }
}

fn attempt(root: &Path, choices: &mut Choices) -> Result<Vec<Node>, Failure> {
    let mut pending = vec![Step::Visit(load(
        root,
        root.to_owned(),
        ".".into(),
        choices,
    )?)];
    let mut nodes: BTreeMap<String, (Node, Option<String>)> = BTreeMap::new();
    let mut order = Vec::new();
    let mut active = Vec::new();
    while let Some(step) = pending.pop() {
        match step {
            Step::Visit(node) => {
                let name = node.manifest.package.name.clone();
                if let Some(start) = active.iter().position(|n| n == &name) {
                    return Err(Failure::conflict(
                        format!(
                            "dependency cycle: {} -> {name}",
                            active[start..].join(" -> ")
                        ),
                        &active,
                    ));
                }
                if let Some((existing, first_parent)) = nodes.get(&name) {
                    if existing.dir != node.dir || existing.source != node.source {
                        // Either chain may select another version and drop its request.
                        let first =
                            std::iter::successors(first_parent.as_ref(), |p| nodes[*p].1.as_ref());
                        return Err(Failure::conflict(
                            format!(
                                "conflicting sources for {name}: {} and {}",
                                existing.dir.display(),
                                node.dir.display()
                            ),
                            active.iter().chain(first),
                        ));
                    }
                    continue;
                }
                let parent = active.last().cloned();
                active.push(name.clone());
                pending.push(Step::Finish(name.clone()));
                for (dep_name, dep) in node.manifest.dependencies.iter().rev() {
                    let (child, origin, required, exact) = match dep {
                        Dependency::Path { path, version } => {
                            let child = directory(&node.dir.join(path))?;
                            let origin = format!("path:{}", relative(root, &child)?);
                            (child, origin, version.as_ref(), None)
                        }
                        Dependency::Requirement(req) | Dependency::Vendor { version: req } => {
                            let version = choices.choose(root, &active, dep_name, req)?;
                            let key = format!("{dep_name}/{version}");
                            (
                                directory(&root.join("vendor").join(&key))?,
                                format!("vendor:{key}"),
                                Some(req),
                                Some(version),
                            )
                        }
                    };
                    let dependency = load(root, child, origin, choices)?;
                    let identity = &dependency.manifest.package;
                    if &identity.name != dep_name {
                        return Err(format!(
                            "{name} requires {dep_name}, found {} at {}",
                            identity.name,
                            dependency.dir.display()
                        )
                        .into());
                    }
                    let actual = &identity.version;
                    if let Some(exact) = exact
                        && &exact != actual
                    {
                        return Err(
                            format!("{name} requires {dep_name} {exact}, found {actual}").into(),
                        );
                    }
                    if let Some(version) = required
                        && !version.matches(actual)
                    {
                        return Err(Failure::conflict(
                            format!("{name} requires {dep_name} {version}, found {actual}"),
                            &active,
                        ));
                    }
                    pending.push(Step::Visit(dependency));
                }
                nodes.insert(name, (node, parent));
            }
            Step::Finish(name) => {
                active.pop();
                order.push(name);
            }
        }
    }
    Ok(order
        .into_iter()
        .map(|key| nodes.remove(&key).unwrap().0)
        .collect())
}

pub(super) fn project_root(manifest: &Path) -> Result<PathBuf, String> {
    if manifest.file_name() != Some("Vela.toml".as_ref()) {
        return Err(format!("{}: expected Vela.toml", manifest.display()));
    }
    let dir = manifest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    directory(dir)
}

pub fn resolve(manifest: &Path, mode: LockMode) -> Result<Project, String> {
    Entry::Auto.resolve(manifest, mode)
}

impl Entry {
    pub fn resolve(self, manifest: &Path, mode: LockMode) -> Result<Project, String> {
        let root = project_root(manifest)?;
        #[cfg(unix)]
        let _guard = super::lock_directory(&root, mode)?;
        let lock_path = root.join("Vela.lock");
        let previous = Lock::read(&lock_path, mode)?;
        let text = read_text(&root.join("Vela.toml"))?;
        let (project, lock) = plan(
            &root,
            &text,
            self,
            previous.as_ref().map(|old| &old.lock),
            mode,
        )?;
        if let Some(change) = lock.prepare(&lock_path, previous.as_ref(), mode)? {
            change.publish()?;
        }
        Ok(project)
    }
}

pub(super) fn plan(
    root: &Path,
    text: &str,
    entry: Entry,
    previous: Option<&Lock>,
    mode: LockMode,
) -> Result<(Project, Lock), String> {
    let mut packages = Vec::new();
    let mut fingerprints: BTreeMap<String, String> = BTreeMap::new();
    let mut lock = Lock {
        format: 1,
        package: Vec::new(),
    };
    for Node {
        manifest,
        source,
        path,
        text,
        content,
        ..
    } in select(root, text, entry, previous, mode)?
    {
        let Identity { name, version } = manifest.package;
        let dependencies: Vec<_> = manifest.dependencies.into_keys().collect();
        let children = dependencies.iter().map(|dep| fingerprints[dep].as_bytes());
        // Renaming unchanged source between main.vela and lib.vela changes entry rules.
        let entry = path.file_name().unwrap().as_encoded_bytes();
        let fingerprint = digest(
            [content.as_bytes(), source.as_bytes(), entry]
                .into_iter()
                .chain(children),
        );
        fingerprints.insert(name.clone(), fingerprint.clone());
        let checksum = source.starts_with("vendor:").then_some(content);
        packages.push(Package {
            name: name.clone(),
            version: version.to_string(),
            dependencies: dependencies.clone(),
            source: text,
            fingerprint,
            path,
        });
        lock.package.push(LockedPackage {
            name,
            version,
            source,
            checksum,
            dependencies,
        });
    }
    Ok((
        Project {
            root: root.to_owned(),
            packages,
        },
        lock,
    ))
}
