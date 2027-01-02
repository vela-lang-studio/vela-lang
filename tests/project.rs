use std::fs;
use tempfile::tempdir;
use xeno::project::init;

#[test]
fn init_creates_an_application_that_can_run() {
    let temp = tempdir().unwrap();
    let app = temp.path().join("demo");
    init(&app, "demo").unwrap();
    let manifest = fs::read_to_string(app.join("Xeno.toml")).unwrap();
    assert!(manifest.contains("name = \"demo\""));
    assert!(manifest.contains("version = \"0.1.0\""));
    let source = fs::read_to_string(app.join("src/main.xeno")).unwrap();
    let mut output = Vec::new();
    xeno::compile(&source)
        .unwrap()
        .run(&mut &b""[..], &mut output)
        .unwrap();
    assert_eq!(output, b"42\n");
}

#[test]
fn init_leaves_existing_projects_and_partial_files_untouched() {
    for existing in ["src/main.xeno", "Xeno.toml", "Xeno.lock"] {
        let temp = tempdir().unwrap();
        let root = temp.path();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join(existing), "mine").unwrap();
        let error = init(root, "demo").unwrap_err();
        assert!(error.contains(existing), "{error}");
        for file in ["src/main.xeno", "Xeno.toml", "Xeno.lock"] {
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
    assert!(!unrelated.path().join("main.xeno").exists());
    assert!(!temp.path().join("Xeno.toml").exists());
}

use xeno::project::{LockMode, resolve};

#[test]
fn resolving_an_app_loads_its_manifest_source_and_lock() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    init(root, "hello").unwrap();
    let project = resolve(&root.join("Xeno.toml"), LockMode::Default).unwrap();
    assert_eq!(project.root(), root.canonicalize().unwrap());
    assert_eq!(project.packages().len(), 1);
    let app = project.app();
    assert_eq!(app.name, "hello");
    assert_eq!(app.version, "0.1.0");
    assert!(app.dependencies.is_empty());
    assert_eq!(app.path, project.root().join("src/main.xeno"));
    assert!(app.source.contains("return 42;"));
    let lock = fs::read_to_string(root.join("Xeno.lock")).unwrap();
    assert!(lock.contains("hello"));
    assert!(!lock.contains(root.to_str().unwrap()));
}

#[test]
fn locked_mode_requires_an_existing_matching_graph_and_never_writes() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    init(root, "hello").unwrap();
    let manifest = root.join("Xeno.toml");
    let lock = root.join("Xeno.lock");
    let error = resolve(&manifest, LockMode::Locked).unwrap_err();
    assert!(error.contains("Xeno.lock"), "{error}");
    assert!(!lock.exists());
    resolve(&manifest, LockMode::Default).unwrap();
    let original = fs::read_to_string(&lock).unwrap();
    resolve(&manifest, LockMode::Locked).unwrap();
    let contents = fs::read_to_string(&manifest)
        .unwrap()
        .replace("0.1.0", "0.2.0");
    fs::write(&manifest, contents).unwrap();
    let error = resolve(&manifest, LockMode::Locked).unwrap_err();
    assert!(error.contains("Xeno.lock"), "{error}");
    assert_eq!(fs::read_to_string(&lock).unwrap(), original);
    resolve(&manifest, LockMode::Default).unwrap();
    assert!(fs::read_to_string(&lock).unwrap().contains("0.2.0"));
}

use std::path::Path;

fn package(dir: &Path, name: &str, version: &str, deps: &str, entry: &str) {
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(
        dir.join("Xeno.toml"),
        format!("[package]\nname = \"{name}\"\nversion = \"{version}\"\n[dependencies]\n{deps}\n"),
    )
    .unwrap();
    let (file, source) = if entry == "app" {
        ("main", "fn main() -> i64 { return 42; }")
    } else {
        ("lib", "pub fn value() -> i64 { return 7; }")
    };
    fs::write(dir.join(format!("src/{file}.xeno")), source).unwrap();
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
        let project = resolve(&root.join("Xeno.toml"), LockMode::Default).unwrap();
        let names: Vec<_> = project.packages().iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["shared", "left", "right", "app"]);
        assert_eq!(project.app().dependencies, ["left", "right"]);
        assert_eq!(project.packages()[1].dependencies, ["shared"]);
        assert!(project.packages()[0].path.ends_with("shared/src/lib.xeno"));
        assert!(project.packages()[0].source.contains("pub fn value"));
        let lock = fs::read_to_string(root.join("Xeno.lock")).unwrap();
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
    let error = resolve(&root.join("Xeno.toml"), LockMode::Default).unwrap_err();
    assert!(
        error.contains("cycle") && error.contains("first -> second -> first"),
        "{error}"
    );
    assert!(!root.join("Xeno.lock").exists());
}

#[test]
fn path_dependency_must_match_the_declared_name_and_version() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    package(
        root,
        "app",
        "0.1.0",
        "calc = { path = 'lib', version = '^1.1' }",
        "app",
    );
    for (name, version) in [("wrong", "1.2.0"), ("calc", "2.0.0")] {
        package(&root.join("lib"), name, version, "", "lib");
        let error = resolve(&root.join("Xeno.toml"), LockMode::Default).unwrap_err();
        assert!(error.contains("calc") && error.contains("app"), "{error}");
        assert!(!root.join("Xeno.lock").exists());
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
            "calc = { path = 'calc' }",
            "lib",
        );
        package(&root.join(name).join("calc"), "calc", "1.0.0", "", "lib");
    }
    let error = resolve(&root.join("Xeno.toml"), LockMode::Default).unwrap_err();
    assert!(
        error.contains("calc") && error.contains("left") && error.contains("right"),
        "{error}"
    );
    assert!(!root.join("Xeno.lock").exists());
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
    package(root, "app", "0.1.0", "calc = '^1.1'", "app");
    for version in ["1.9.0", "1.10.0", "1.11.0-rc.1", "2.0.0"] {
        vendor(root, "calc", version, "");
    }
    let project = resolve(&root.join("Xeno.toml"), LockMode::Default).unwrap();
    assert_eq!(project.packages()[0].version, "1.10.0");
    assert_eq!(project.app().dependencies, ["calc"]);
    let lock = fs::read_to_string(root.join("Xeno.lock")).unwrap();
    assert!(lock.contains("vendor:calc/1.10.0"), "{lock}");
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
    let project = resolve(&root.join("Xeno.toml"), LockMode::Default).unwrap();
    assert_eq!(project.packages().len(), 4);
    assert_eq!(project.packages()[0].name, "shared");
    assert_eq!(project.packages()[0].version, "1.1.0");
}

#[test]
fn a_pinned_vendor_graph_changes_only_on_update() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let manifest = root.join("Xeno.toml");
    let lock = root.join("Xeno.lock");
    package(root, "app", "0.1.0", "calc = '1'", "app");
    vendor(root, "calc", "1.0.0", "units = '2'");
    vendor(root, "units", "2.0.0", "");
    resolve(&manifest, LockMode::Default).unwrap();
    let original = fs::read(&lock).unwrap();
    vendor(root, "calc", "1.2.0", "units = '2'");
    vendor(root, "units", "2.2.0", "");
    for mode in [LockMode::Default, LockMode::Locked] {
        let p = resolve(&manifest, mode).unwrap();
        assert_eq!(p.packages()[0].version, "2.0.0");
        assert_eq!(p.packages()[1].version, "1.0.0");
        assert_eq!(fs::read(&lock).unwrap(), original);
    }
    let p = resolve(&manifest, LockMode::Update).unwrap();
    assert_eq!(p.packages()[0].version, "2.2.0");
    assert_eq!(p.packages()[1].version, "1.2.0");
    assert_ne!(fs::read(&lock).unwrap(), original);
    resolve(&manifest, LockMode::Locked).unwrap();
}

#[test]
fn vendor_manifest_and_source_edits_need_an_explicit_update() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    package(root, "app", "0.1.0", "calc = '1'", "app");
    vendor(root, "calc", "1.0.0", "");
    let manifest = root.join("Xeno.toml");
    let lock = root.join("Xeno.lock");
    resolve(&manifest, LockMode::Default).unwrap();
    for file in ["src/lib.xeno", "Xeno.toml"] {
        let path = root.join("vendor/calc/1.0.0").join(file);
        let original = fs::read(&lock).unwrap();
        let changed = fs::read_to_string(&path).unwrap() + "\n";
        fs::write(&path, changed).unwrap();
        for mode in [LockMode::Default, LockMode::Locked] {
            let error = resolve(&manifest, mode).unwrap_err();
            assert!(
                error.contains("calc") && error.contains("checksum"),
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
    package(root, "app", "0.1.0", "calc = '1'", "app");
    vendor(root, "calc", "1.0.0", "");
    vendor(root, "calc", "1.1.0", "");
    let manifest = root.join("Xeno.toml");
    resolve(&manifest, LockMode::Default).unwrap();
    let lock = fs::read(root.join("Xeno.lock")).unwrap();
    vendor(root, "calc", "1.1.0", "unavailable = '1'");
    let error = resolve(&manifest, LockMode::Default).unwrap_err();
    assert!(
        error.contains("checksum") && error.contains("calc"),
        "{error}"
    );
    assert_eq!(fs::read(root.join("Xeno.lock")).unwrap(), lock);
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
    let manifest = root.join("Xeno.toml");
    resolve(&manifest, LockMode::Default).unwrap();
    let lock = fs::read(root.join("Xeno.lock")).unwrap();
    package(root, "app", "0.1.0", "alpha = '1'\nbeta = '1'", "app");
    let error = resolve(&manifest, LockMode::Update).unwrap_err();
    for part in ["version conflict", "alpha", "beta", "data", "^1.0", "^2.0"] {
        assert!(error.contains(part), "{error}");
    }
    assert_eq!(fs::read(root.join("Xeno.lock")).unwrap(), lock);
    vendor(root, "alpha", "1.2.0", "data = '^2'");
    let project = resolve(&manifest, LockMode::Default).unwrap();
    assert_eq!(project.packages()[0].version, "2.0.0");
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
    let manifest = root.join("Xeno.toml");
    let before = resolve(&manifest, LockMode::Default).unwrap();
    let lock = fs::read(root.join("Xeno.lock")).unwrap();
    fs::write(
        root.join("color/src/lib.xeno"),
        "pub fn value() -> i64 { return 9; }",
    )
    .unwrap();
    let after = resolve(&manifest, LockMode::Locked).unwrap();
    let mut changed = Vec::new();
    for (a, b) in before.packages().iter().zip(after.packages()) {
        if a.fingerprint != b.fingerprint {
            changed.push(a.name.as_str());
        }
    }
    assert_eq!(changed, ["color", "ui", "app"]);
    assert_eq!(fs::read(root.join("Xeno.lock")).unwrap(), lock);
}

#[test]
fn invalid_lock_files_are_never_replaced_even_by_update() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    init(root, "demo").unwrap();
    let path = root.join("Xeno.lock");
    for original in [
        "format = 1\n[[package]]\nname='shared'\nversion='1.0.0'\nsource='path:shared'\ndependencies=[]\n[[package]]\nname='demo'\nversion='1.0.0'\nsource='.'\ndependencies=['shared','shared']",
        "format = 1\n[[package]]\nname='shared'\nversion='1.0.0'\nsource='path:shared'\ndependencies=[]\n[[package]]\nname='demo'\nversion='1.0.0'\nsource='.'\ndependencies=[]",
        "do not replace me",
        "format = 42\npackage = []",
        "format = 1\n[[package]]\nname='demo'\nversion='1.0.0'\nsource='.'\ndependencies=['missing']",
        "format = 1\n[[package]]\nname='demo'\nversion='1.0.0'\nsource='vendor:demo/1.0.0'\ndependencies=[]",
    ] {
        fs::write(&path, original).unwrap();
        let error = resolve(&root.join("Xeno.toml"), LockMode::Update).unwrap_err();
        assert!(error.contains("Xeno.lock"), "{error}");
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
    }
}

#[test]
fn unchanged_builds_reuse_the_output_without_calling_the_emitter() {
    let temp = tempdir().unwrap();
    let cache = tempdir().unwrap();
    let root = temp.path();
    init(root, "demo").unwrap();
    let manifest = root.join("Xeno.toml");
    let fresh = resolve(&manifest, LockMode::Default)
        .unwrap()
        .build_in(&cache.path().join("cache"), "wasm", b"debug", |output| {
            fs::write(output, b"first build").map_err(|e| e.to_string())
        })
        .unwrap();
    assert!(!fresh.cached);
    assert!(fresh.path.starts_with(cache.path()));
    assert!(fresh.path.ends_with("demo.wasm"));
    let reused = resolve(&manifest, LockMode::Locked)
        .unwrap()
        .build_in(&cache.path().join("cache"), "wasm", b"debug", |_| {
            panic!("unexpected rebuild")
        })
        .unwrap();
    assert!(reused.cached);
    assert_eq!(reused.path, fresh.path);
    assert_eq!(fs::read(reused.path).unwrap(), b"first build");
}

#[test]
fn a_corrupt_cache_entry_is_not_used_or_overwritten() {
    let temp = tempdir().unwrap();
    let cache = tempdir().unwrap();
    init(temp.path(), "check").unwrap();
    let project = resolve(&temp.path().join("Xeno.toml"), LockMode::Default).unwrap();
    let build = || {
        project
            .build_in(&cache.path().join("cache"), "native", b"", |p| {
                fs::write(p, "trusted").map_err(|e| e.to_string())
            })
            .unwrap()
    };
    let first = build();
    fs::write(&first.path, "unrelated").unwrap();
    let fresh = build();
    assert!(!fresh.cached);
    assert_eq!(fs::read_to_string(&fresh.path).unwrap(), "trusted");
    assert_eq!(fs::read_to_string(&first.path).unwrap(), "unrelated");
    assert!(build().cached);
}

#[test]
fn cache_root_must_be_outside_application_and_dependency_trees() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let app = root.join("app");
    let dep = root.join("dep");
    package(&app, "app", "0.1.0", "dep = {path='../dep'}", "app");
    package(&dep, "dep", "0.1.0", "", "lib");
    let project = resolve(&app.join("Xeno.toml"), LockMode::Default).unwrap();
    for cache in [app.join(".xeno"), dep.join(".cache")] {
        let err = project
            .build_in(&cache, "native", b"", |_| panic!("invalid cache accepted"))
            .unwrap_err();
        assert!(err.contains("cache"), "{err}");
        assert!(!cache.exists());
    }
}

#[test]
fn separate_tool_processes_share_the_user_build_cache() {
    const ROOT: &str = "XENO_TEST_PROJECT_ROOT";
    if let Some(root) = std::env::var_os(ROOT) {
        let project = resolve(&Path::new(&root).join("Xeno.toml"), LockMode::Default).unwrap();
        let result = project
            .build("wasm", b"debug", |output| {
                fs::write(output, b"emitted wasm").map_err(|e| e.to_string())
            })
            .unwrap();
        assert_eq!(
            result.cached,
            std::env::var("XENO_TEST_HIT").unwrap() == "yes"
        );
        assert!(
            result
                .path
                .starts_with(std::env::var_os("XENO_CACHE_DIR").unwrap())
        );
        return;
    }
    let temp = tempdir().unwrap();
    let root = temp.path().join("project");
    init(&root, "hello").unwrap();
    for hit in ["no", "yes"] {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "separate_tool_processes_share_the_user_build_cache",
            ])
            .env(ROOT, &root)
            .env("XENO_CACHE_DIR", temp.path().join("cache"))
            .env("XENO_TEST_HIT", hit)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
    }
}

#[test]
fn a_failed_or_empty_build_cannot_poison_a_later_retry() {
    let temp = tempdir().unwrap();
    let cache = tempdir().unwrap();
    init(temp.path(), "demo").unwrap();
    let project = resolve(&temp.path().join("Xeno.toml"), LockMode::Default).unwrap();
    let result = project.build_in(&cache.path().join("cache"), "native", b"", |out| {
        fs::write(out, "partial output").unwrap();
        Err("link failed".to_owned())
    });
    assert_eq!(result.unwrap_err(), "link failed");
    let error = project
        .build_in(&cache.path().join("cache"), "native", b"", |out| {
            fs::write(out, b"").map_err(|e| e.to_string())
        })
        .unwrap_err();
    assert!(error.contains("empty"), "{error}");
    let retry = project
        .build_in(&cache.path().join("cache"), "native", b"", |out| {
            fs::write(out, "complete").map_err(|e| e.to_string())
        })
        .unwrap();
    assert!(!retry.cached);
    assert_eq!(fs::read_to_string(retry.path).unwrap(), "complete");
}

#[cfg(unix)]
#[test]
fn links_at_manifest_lock_source_and_output_paths_are_not_followed() {
    use std::os::unix::fs::symlink;
    let temp = tempdir().unwrap();
    let root = temp.path().join("app");
    let cache = temp.path().join("cache");
    init(&root, "demo").unwrap();
    let manifest = root.join("Xeno.toml");
    let project = resolve(&manifest, LockMode::Default).unwrap();
    for relative in ["Xeno.toml", "Xeno.lock", "src/main.xeno"] {
        let file = root.join(relative);
        let other = temp.path().join("unrelated");
        fs::rename(&file, &other).unwrap();
        let original = fs::read(&other).unwrap();
        symlink(&other, &file).unwrap();
        let err = resolve(&manifest, LockMode::Update).unwrap_err();
        assert!(err.contains("symlink"), "{err}");
        assert_eq!(fs::read(&other).unwrap(), original);
        fs::remove_file(&file).unwrap();
        fs::rename(&other, &file).unwrap();
    }
    let other = temp.path().join("unrelated");
    fs::write(&other, b"untouched").unwrap();
    let error = project
        .build_in(&cache, "native", b"", |out| {
            symlink(&other, out).map_err(|e| e.to_string())
        })
        .unwrap_err();
    assert!(error.contains("symlink"), "{error}");
    assert_eq!(fs::read(&other).unwrap(), b"untouched");
}

#[cfg(unix)]
#[test]
fn lost_native_execution_permissions_trigger_a_rebuild() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempdir().unwrap();
    let project_dir = temp.path().join("app");
    init(&project_dir, "demo").unwrap();
    let project = resolve(&project_dir.join("Xeno.toml"), LockMode::Default).unwrap();
    let build = || {
        project
            .build_in(&temp.path().join("cache"), "native", b"", |out| {
                fs::write(out, "executable").unwrap();
                fs::set_permissions(out, fs::Permissions::from_mode(0o700))
                    .map_err(|e| e.to_string())
            })
            .unwrap()
    };
    let first = build();
    assert!(build().cached);
    fs::set_permissions(&first.path, fs::Permissions::from_mode(0o600)).unwrap();
    let rebuilt = build();
    assert!(!rebuilt.cached);
    assert_eq!(
        fs::metadata(rebuilt.path).unwrap().permissions().mode() & 0o700,
        0o700
    );
}

#[test]
fn build_changes_with_target_options_or_transitive_source_and_reuses_previous_inputs() {
    let temp = tempdir().unwrap();
    let cache = temp.path().join("cache");
    let root = temp.path().join("app");
    package(&root, "app", "0.1.0", "ui = {path='ui'}", "app");
    package(
        &root.join("ui"),
        "ui",
        "1.0.0",
        "color = {path='../color'}",
        "lib",
    );
    package(&root.join("color"), "color", "1.0.0", "", "lib");
    let manifest = root.join("Xeno.toml");
    let build = |target: &str, flags: &[u8]| {
        let project = resolve(&manifest, LockMode::Default).unwrap();
        project
            .build_in(&cache, target, flags, |out| {
                fs::write(out, project.packages()[0].source.as_bytes()).map_err(|e| e.to_string())
            })
            .unwrap()
    };
    let first = build("wasm", b"debug");
    assert!(!first.cached);
    assert!(!build("native", b"debug").cached);
    assert!(!build("wasm", b"release").cached);
    assert!(build("wasm", b"debug").cached);
    let src = root.join("color/src/lib.xeno");
    let original = fs::read(&src).unwrap();
    fs::write(&src, "pub fn value() -> i64 { return 9; }").unwrap();
    let edited = build("wasm", b"debug");
    assert!(!edited.cached);
    assert!(
        fs::read_to_string(edited.path)
            .unwrap()
            .contains("return 9;")
    );
    fs::write(&src, original).unwrap();
    assert_eq!(build("wasm", b"debug").path, first.path);
}

#[test]
fn language_keywords_types_and_builtin_names_cannot_shadow_packages() {
    for reserved in [
        "io",
        "vec",
        "text",
        "math",
        "fs",
        "env",
        "process",
        "mem",
        "bytes",
        "std",
        "struct",
        "i8",
        "u8",
        "i16",
        "u16",
        "i32",
        "u32",
        "u64",
        "i64",
        "bool",
        "str",
        "Vec",
        "requires",
        "ensures",
        "result",
        "invariant",
        "decreases",
        "assert",
    ] {
        let temp = tempdir().unwrap();
        let root = temp.path();
        let err = init(root, reserved).unwrap_err();
        assert!(
            err.contains("package name") && err.contains(reserved),
            "{err}"
        );
        package(root, "demo", "1.0.0", &format!("{reserved} = '1'"), "app");
        let error = resolve(&root.join("Xeno.toml"), LockMode::Default).unwrap_err();
        assert!(
            error.contains("package name") && error.contains(reserved),
            "{error}"
        );
        assert!(!root.join("Xeno.lock").exists());
    }
}

#[test]
fn offline_example_is_self_contained_and_uses_its_checked_in_lock() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/offline/Xeno.toml");
    let project = resolve(&manifest, LockMode::Locked).unwrap();
    let names: Vec<_> = project.packages().iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["units", "scale", "answer"]);
    assert_eq!(project.app().dependencies, ["scale", "units"]);
    assert_eq!(project.packages()[1].dependencies, ["units"]);
}

#[test]
fn missing_transitive_versions_skip_unrelated_alternatives() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    package(root, "app", "0.1.0", "a = '1'\nz = '1'", "app");
    vendor(root, "z", "1.1.0", "missing = '1'");
    vendor(root, "z", "1.0.0", "");
    vendor(root, "a", "1.1.0", "");
    // The older version of 'a' need not even be opened to rule out 'z' 1.1.0.
    fs::create_dir(root.join("vendor/a/1.0.0")).unwrap();
    let p = resolve(&root.join("Xeno.toml"), LockMode::Default).unwrap();
    assert_eq!(p.packages()[0].version, "1.1.0");
    assert_eq!(p.packages()[1].version, "1.0.0");
}

#[test]
fn a_renamed_package_can_refresh_a_lock_written_before_its_name_was_reserved() {
    let temp = tempdir().unwrap();
    let manifest = temp.path().join("Xeno.toml");
    init(temp.path(), "memory_tools").unwrap();
    resolve(&manifest, LockMode::Default).unwrap();
    let lock = temp.path().join("Xeno.lock");
    let valid = fs::read_to_string(&lock).unwrap();
    let previous = valid.replace("memory_tools", "mem");
    fs::write(&lock, &previous).unwrap();
    resolve(&manifest, LockMode::Locked).unwrap_err();
    assert_eq!(fs::read_to_string(&lock).unwrap(), previous);
    resolve(&manifest, LockMode::Default).unwrap();
    assert_eq!(fs::read_to_string(&lock).unwrap(), valid);
    resolve(&manifest, LockMode::Locked).unwrap();

    let malformed = previous.replace("\"mem\"", "\"bad/name\"");
    fs::write(&lock, &malformed).unwrap();
    let reason = resolve(&manifest, LockMode::Update).unwrap_err();
    assert!(reason.contains("invalid lock entry"), "{reason}");
    assert_eq!(fs::read_to_string(lock).unwrap(), malformed);
}
