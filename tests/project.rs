use std::fs;
use tempfile::tempdir;
use vela::project::init;

#[test]
fn init_creates_an_application_that_can_run() {
    let temp = tempdir().unwrap();
    let app = temp.path().join("demo");
    init(&app, "demo").unwrap();
    let manifest = fs::read_to_string(app.join("Vela.toml")).unwrap();
    assert!(manifest.contains("name = \"demo\""));
    assert!(manifest.contains("version = \"0.1.0\""));
    let source = fs::read_to_string(app.join("src/main.vela")).unwrap();
    let mut output = Vec::new();
    vela::compile(&source)
        .unwrap()
        .run(&mut &b""[..], &mut output)
        .unwrap();
    assert_eq!(output, b"42\n");
}

#[test]
fn init_leaves_existing_projects_and_partial_files_untouched() {
    for existing in ["src/main.vela", "Vela.toml", "Vela.lock"] {
        let temp = tempdir().unwrap();
        let root = temp.path();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join(existing), "mine").unwrap();
        let error = init(root, "demo").unwrap_err();
        assert!(error.contains(existing), "{error}");
        for file in ["src/main.vela", "Vela.toml", "Vela.lock"] {
            if file == existing {
                assert_eq!(fs::read_to_string(root.join(file)).unwrap(), "mine");
            } else {
                assert!(!root.join(file).exists(), "{file}");
            }
        }
    }
}

#[test]
fn init_rejects_invalid_names_before_creating_files() {
    for name in [
        "",
        "3odd",
        "a/b",
        "ok\"\nother = \"surprise",
        "fn",
        "two-words",
    ] {
        let temp = tempdir().unwrap();
        let root = temp.path().join("app");
        let error = init(&root, name).unwrap_err();
        assert!(error.contains("package name"), "{error}");
        assert!(!root.exists());
    }
}

#[cfg(unix)]
#[test]
fn init_does_not_follow_a_link_to_an_unrelated_source_directory() {
    let temp = tempdir().unwrap();
    let unrelated = tempdir().unwrap();
    std::os::unix::fs::symlink(unrelated.path(), temp.path().join("src")).unwrap();
    let error = init(temp.path(), "demo").unwrap_err();
    assert!(error.contains("symlink"), "{error}");
    assert!(!unrelated.path().join("main.vela").exists());
    assert!(!temp.path().join("Vela.toml").exists());
}

use vela::project::{LockMode, resolve};

#[test]
fn resolving_an_app_loads_its_manifest_source_and_lock() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    init(root, "hello").unwrap();
    let project = resolve(&root.join("Vela.toml"), LockMode::Default).unwrap();
    assert_eq!(project.root, root.canonicalize().unwrap());
    assert_eq!(project.packages.len(), 1);
    let app = project.app();
    assert_eq!(app.name, "hello");
    assert_eq!(app.version, "0.1.0");
    assert!(app.dependencies.is_empty());
    assert_eq!(app.path, project.root.join("src/main.vela"));
    assert!(app.source.contains("return 42;"));
    let lock = fs::read_to_string(root.join("Vela.lock")).unwrap();
    assert!(lock.contains("hello"));
    assert!(!lock.contains(root.to_str().unwrap()));
}

#[test]
fn locked_mode_requires_an_existing_matching_graph_and_never_writes() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    init(root, "hello").unwrap();
    let manifest = root.join("Vela.toml");
    let lock = root.join("Vela.lock");
    let error = resolve(&manifest, LockMode::Locked).unwrap_err();
    assert!(error.contains("Vela.lock"), "{error}");
    assert!(!lock.exists());
    resolve(&manifest, LockMode::Default).unwrap();
    let original = fs::read_to_string(&lock).unwrap();
    resolve(&manifest, LockMode::Locked).unwrap();
    let contents = fs::read_to_string(&manifest)
        .unwrap()
        .replace("0.1.0", "0.2.0");
    fs::write(&manifest, contents).unwrap();
    let error = resolve(&manifest, LockMode::Locked).unwrap_err();
    assert!(error.contains("Vela.lock"), "{error}");
    assert_eq!(fs::read_to_string(&lock).unwrap(), original);
    resolve(&manifest, LockMode::Default).unwrap();
    assert!(fs::read_to_string(&lock).unwrap().contains("0.2.0"));
}

use std::path::Path;

fn package(dir: &Path, name: &str, version: &str, deps: &str, entry: &str) {
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(
        dir.join("Vela.toml"),
        format!("[package]\nname = \"{name}\"\nversion = \"{version}\"\n[dependencies]\n{deps}\n"),
    )
    .unwrap();
    let (file, source) = if entry == "app" {
        ("main", "fn main() -> i64 { return 42; }")
    } else {
        ("lib", "pub fn value() -> i64 { return 7; }")
    };
    fs::write(dir.join(format!("src/{file}.vela")), source).unwrap();
}

#[test]
fn path_diamond_is_dependency_first_and_portable() {
    let mut locks = Vec::new();
    for _ in 0..2 {
        let temp = tempdir().unwrap();
        let root = temp.path();
        package(
            root,
            "app",
            "0.1.0",
            "right = { path = 'right' }\nleft = { path = 'left' }",
            "app",
        );
        for name in ["left", "right"] {
            package(
                &root.join(name),
                name,
                "1.0.0",
                "shared = { path = '../shared', version = '^1.0' }",
                "lib",
            );
        }
        package(&root.join("shared"), "shared", "1.2.0", "", "lib");
        let project = resolve(&root.join("Vela.toml"), LockMode::Default).unwrap();
        let names: Vec<_> = project.packages.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["shared", "left", "right", "app"]);
        assert_eq!(project.app().dependencies, ["left", "right"]);
        assert_eq!(project.packages[1].dependencies, ["shared"]);
        assert!(project.packages[0].path.ends_with("shared/src/lib.vela"));
        assert!(project.packages[0].source.contains("pub fn value"));
        let lock = fs::read_to_string(root.join("Vela.lock")).unwrap();
        assert!(!lock.contains(root.to_str().unwrap()));
        locks.push(lock);
    }
    assert_eq!(locks[0], locks[1]);
}

#[test]
fn dependency_cycles_report_the_chain_and_leave_no_lock() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    package(root, "app", "0.1.0", "first = { path = 'first' }", "app");
    package(
        &root.join("first"),
        "first",
        "1.0.0",
        "second = { path = '../second' }",
        "lib",
    );
    package(
        &root.join("second"),
        "second",
        "1.0.0",
        "first = { path = '../first' }",
        "lib",
    );
    let error = resolve(&root.join("Vela.toml"), LockMode::Default).unwrap_err();
    assert!(
        error.contains("cycle") && error.contains("first -> second -> first"),
        "{error}"
    );
    assert!(!root.join("Vela.lock").exists());
}

#[test]
fn path_dependency_must_match_the_declared_name_and_version() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    package(
        root,
        "app",
        "0.1.0",
        "math = { path = 'lib', version = '^1.1' }",
        "app",
    );
    for (name, version) in [("wrong", "1.2.0"), ("math", "2.0.0")] {
        package(&root.join("lib"), name, version, "", "lib");
        let error = resolve(&root.join("Vela.toml"), LockMode::Default).unwrap_err();
        assert!(error.contains("math") && error.contains("app"), "{error}");
        assert!(!root.join("Vela.lock").exists());
    }
}

#[test]
fn one_name_cannot_refer_to_two_path_sources() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    package(
        root,
        "app",
        "0.1.0",
        "left = { path = 'left' }\nright = { path = 'right' }",
        "app",
    );
    for name in ["left", "right"] {
        package(
            &root.join(name),
            name,
            "1.0.0",
            "math = { path = 'math' }",
            "lib",
        );
        package(&root.join(name).join("math"), "math", "1.0.0", "", "lib");
    }
    let error = resolve(&root.join("Vela.toml"), LockMode::Default).unwrap_err();
    assert!(
        error.contains("math") && error.contains("left") && error.contains("right"),
        "{error}"
    );
    assert!(!root.join("Vela.lock").exists());
}

fn vendor(root: &Path, name: &str, version: &str, deps: &str) {
    package(
        &root.join("vendor").join(name).join(version),
        name,
        version,
        deps,
        "lib",
    );
}

#[test]
fn vendor_prefers_the_highest_compatible_semantic_version_offline() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    package(root, "app", "0.1.0", "math = '^1.1'", "app");
    for version in ["1.9.0", "1.10.0", "1.11.0-rc.1", "2.0.0"] {
        vendor(root, "math", version, "");
    }
    let project = resolve(&root.join("Vela.toml"), LockMode::Default).unwrap();
    assert_eq!(project.packages[0].version, "1.10.0");
    assert_eq!(project.app().dependencies, ["math"]);
    let lock = fs::read_to_string(root.join("Vela.lock")).unwrap();
    assert!(lock.contains("vendor:math/1.10.0"), "{lock}");
}

#[test]
fn a_later_constraint_can_change_an_earlier_transitive_choice() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    package(
        root,
        "app",
        "0.1.0",
        "alpha = '1'\nbeta = { version = '1' }",
        "app",
    );
    vendor(root, "alpha", "1.0.0", "shared = '1'");
    vendor(root, "beta", "1.0.0", "shared = '=1.1.0'");
    vendor(root, "shared", "1.1.0", "");
    vendor(root, "shared", "1.9.0", "");
    let project = resolve(&root.join("Vela.toml"), LockMode::Default).unwrap();
    assert_eq!(project.packages.len(), 4);
    assert_eq!(project.packages[0].name, "shared");
    assert_eq!(project.packages[0].version, "1.1.0");
}

#[test]
fn a_pinned_vendor_graph_changes_only_on_update() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let manifest = root.join("Vela.toml");
    let lock = root.join("Vela.lock");
    package(root, "app", "0.1.0", "math = '1'", "app");
    vendor(root, "math", "1.0.0", "units = '2'");
    vendor(root, "units", "2.0.0", "");
    resolve(&manifest, LockMode::Default).unwrap();
    let original = fs::read(&lock).unwrap();
    vendor(root, "math", "1.2.0", "units = '2'");
    vendor(root, "units", "2.2.0", "");
    for mode in [LockMode::Default, LockMode::Locked] {
        let p = resolve(&manifest, mode).unwrap();
        assert_eq!(p.packages[0].version, "2.0.0");
        assert_eq!(p.packages[1].version, "1.0.0");
        assert_eq!(fs::read(&lock).unwrap(), original);
    }
    let p = resolve(&manifest, LockMode::Update).unwrap();
    assert_eq!(p.packages[0].version, "2.2.0");
    assert_eq!(p.packages[1].version, "1.2.0");
    assert_ne!(fs::read(&lock).unwrap(), original);
    resolve(&manifest, LockMode::Locked).unwrap();
}

#[test]
fn vendor_manifest_and_source_edits_need_an_explicit_update() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    package(root, "app", "0.1.0", "math = '1'", "app");
    vendor(root, "math", "1.0.0", "");
    let manifest = root.join("Vela.toml");
    let lock = root.join("Vela.lock");
    resolve(&manifest, LockMode::Default).unwrap();
    for file in ["src/lib.vela", "Vela.toml"] {
        let path = root.join("vendor/math/1.0.0").join(file);
        let original = fs::read(&lock).unwrap();
        let changed = fs::read_to_string(&path).unwrap() + "\n";
        fs::write(&path, changed).unwrap();
        for mode in [LockMode::Default, LockMode::Locked] {
            let error = resolve(&manifest, mode).unwrap_err();
            assert!(
                error.contains("math") && error.contains("checksum"),
                "{error}"
            );
            assert_eq!(fs::read(&lock).unwrap(), original);
        }
        resolve(&manifest, LockMode::Update).unwrap();
        assert_ne!(fs::read(&lock).unwrap(), original);
        resolve(&manifest, LockMode::Locked).unwrap();
    }
}

#[test]
fn changed_vendor_edges_cannot_silently_select_an_older_release() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    package(root, "app", "0.1.0", "math = '1'", "app");
    vendor(root, "math", "1.0.0", "");
    vendor(root, "math", "1.1.0", "");
    let manifest = root.join("Vela.toml");
    resolve(&manifest, LockMode::Default).unwrap();
    let lock = fs::read(root.join("Vela.lock")).unwrap();
    vendor(root, "math", "1.1.0", "unavailable = '1'");
    let error = resolve(&manifest, LockMode::Default).unwrap_err();
    assert!(
        error.contains("checksum") && error.contains("math"),
        "{error}"
    );
    assert_eq!(fs::read(root.join("Vela.lock")).unwrap(), lock);
}

#[test]
fn incompatible_requirements_report_both_parents_and_preserve_the_last_lock() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    package(root, "app", "0.1.0", "alpha = '1'", "app");
    vendor(root, "alpha", "1.0.0", "data = '^1.0'");
    vendor(root, "beta", "1.0.0", "data = '^2.0'");
    vendor(root, "data", "1.0.0", "");
    vendor(root, "data", "2.0.0", "");
    let manifest = root.join("Vela.toml");
    resolve(&manifest, LockMode::Default).unwrap();
    let lock = fs::read(root.join("Vela.lock")).unwrap();
    package(root, "app", "0.1.0", "alpha = '1'\nbeta = '1'", "app");
    let error = resolve(&manifest, LockMode::Update).unwrap_err();
    for part in ["version conflict", "alpha", "beta", "data", "^1.0", "^2.0"] {
        assert!(error.contains(part), "{error}");
    }
    assert_eq!(fs::read(root.join("Vela.lock")).unwrap(), lock);
    vendor(root, "alpha", "1.2.0", "data = '^2'");
    let project = resolve(&manifest, LockMode::Default).unwrap();
    assert_eq!(project.packages[0].version, "2.0.0");
}

#[test]
fn editing_a_path_dependency_invalidates_only_its_reverse_dependencies() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    package(
        root,
        "app",
        "0.1.0",
        "ui = {path='ui'}\nother = {path='other'}",
        "app",
    );
    package(
        &root.join("ui"),
        "ui",
        "1.0.0",
        "color = {path='../color'}",
        "lib",
    );
    for name in ["color", "other"] {
        package(&root.join(name), name, "1.0.0", "", "lib");
    }
    let manifest = root.join("Vela.toml");
    let before = resolve(&manifest, LockMode::Default).unwrap();
    let lock = fs::read(root.join("Vela.lock")).unwrap();
    fs::write(
        root.join("color/src/lib.vela"),
        "pub fn value() -> i64 { return 9; }",
    )
    .unwrap();
    let after = resolve(&manifest, LockMode::Locked).unwrap();
    let mut changed = Vec::new();
    for (a, b) in before.packages.iter().zip(&after.packages) {
        if a.fingerprint != b.fingerprint {
            changed.push(a.name.as_str());
        }
    }
    assert_eq!(changed, ["color", "ui", "app"]);
    assert_eq!(fs::read(root.join("Vela.lock")).unwrap(), lock);
}

#[test]
fn invalid_lock_files_are_never_replaced_even_by_update() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    init(root, "demo").unwrap();
    let path = root.join("Vela.lock");
    for original in [
        "do not replace me",
        "format = 42\npackage = []",
        "format = 1\n[[package]]\nname='demo'\nversion='1.0.0'\nsource='.'\ndependencies=['missing']",
        "format = 1\n[[package]]\nname='demo'\nversion='1.0.0'\nsource='vendor:demo/1.0.0'\ndependencies=[]",
    ] {
        fs::write(&path, original).unwrap();
        let error = resolve(&root.join("Vela.toml"), LockMode::Update).unwrap_err();
        assert!(error.contains("Vela.lock"), "{error}");
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
    }
}
