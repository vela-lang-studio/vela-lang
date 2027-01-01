use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn vela(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vela"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

fn ok(dir: &Path, args: &[&str]) -> String {
    let out = vela(dir, args);
    assert!(out.status.success(), "{args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn library(dir: &Path, name: &str, version: &str, deps: &str) {
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(
        dir.join("Vela.toml"),
        format!("[package]\nname='{name}'\nversion='{version}'\n[dependencies]\n{deps}"),
    )
    .unwrap();
    fs::write(dir.join("src/lib.vela"), "pub fn answer()->i64{return 42;}").unwrap();
}

#[test]
fn adding_a_path_dependency_makes_it_callable_in_locked_mode() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    ok(root, &["init", "app"]);
    let app = root.join("app");
    library(&root.join("my lib"), "answers", "1.2.0", "");
    fs::write(
        app.join("src/main.vela"),
        "fn main()->i64{return answers::answer();}",
    )
    .unwrap();
    ok(
        &app,
        &["add", "answers", "--path", "../my lib", "--offline"],
    );
    let manifest = fs::read_to_string(app.join("Vela.toml")).unwrap();
    assert!(
        manifest.contains("answers = { path = \"../my lib\" }"),
        "{manifest}"
    );
    let lock = fs::read_to_string(app.join("Vela.lock")).unwrap();
    assert!(lock.contains("path:../my lib"), "{lock}");
    assert_eq!(ok(&app, &["run", "--locked"]), "42\n");
}

#[test]
fn adding_a_vendor_requirement_keeps_compatible_pins_and_comments_offline() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    vela::project::init(root, "app").unwrap();
    let original = "# keep header\n[package] # app\nname='app'\nversion='0.1.0'\n\n[dependencies]\n# use stable units\nunits  =  '^1' # keep pin\n";
    fs::write(root.join("Vela.toml"), original).unwrap();
    library(&root.join("vendor/units/1.0.0"), "units", "1.0.0", "");
    ok(root, &["lock"]);
    library(&root.join("vendor/units/1.8.0"), "units", "1.8.0", "");
    for version in ["1.0.0", "1.3.0", "1.8.0", "2.0.0"] {
        library(
            &root.join("vendor/mathlib").join(version),
            "mathlib",
            version,
            "units='^1'",
        );
    }
    ok(
        root,
        &["add", "mathlib", "--version", ">=1.1, <1.5", "--offline"],
    );
    let manifest = fs::read_to_string(root.join("Vela.toml")).unwrap();
    assert_eq!(manifest, format!("{original}mathlib = \">=1.1, <1.5\"\n"));
    let tree = ok(root, &["tree", "--locked"]);
    assert_eq!(
        tree,
        "units 1.0.0\nmathlib 1.3.0 -> units\napp 0.1.0 -> mathlib, units\n"
    );
}

#[test]
fn project_selection_is_explicit_and_relative_paths_use_the_manifest_directory() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let app = root.join("app");
    vela::project::init(&app, "app").unwrap();
    library(&app.join("src dir/lib"), "lib", "1.0.2", "");
    ok(
        root,
        &[
            "add",
            "--project",
            "app/Vela.toml",
            "lib",
            "--path",
            "src dir/lib",
            "--version",
            "^1",
        ],
    );
    let manifest = fs::read_to_string(app.join("Vela.toml")).unwrap();
    assert!(
        manifest.contains(r#"lib = { path = "src dir/lib", version = "^1" }"#),
        "{manifest}"
    );
    library(&app.join("vendor/units/2.3.4"), "units", "2.3.4", "");
    ok(root, &["add", "units@=2.3.4", "--project", "app"]);
    assert_eq!(
        ok(&app, &["tree", "--locked"]),
        "lib 1.0.2\nunits 2.3.4\napp 0.1.0 -> lib, units\n"
    );
    assert!(!root.join("Vela.lock").exists());
}

#[test]
fn removing_a_direct_dependency_keeps_shared_transitive_packages_and_prunes_orphans() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    vela::project::init(root, "app").unwrap();
    let original = "[package]\nname='app'\nversion='0.1.0'\n\n[dependencies]\nunits='1'\n# scale still needs units\nscale = { path='scale' } # keep\n";
    fs::write(root.join("Vela.toml"), original).unwrap();
    library(&root.join("scale"), "scale", "1.0.0", "units='1'");
    library(&root.join("vendor/units/1.0.0"), "units", "1.0.0", "");
    ok(root, &["lock"]);
    library(&root.join("vendor/units/1.5.0"), "units", "1.5.0", "");
    ok(root, &["remove", "units", "--offline"]);
    assert_eq!(
        fs::read_to_string(root.join("Vela.toml")).unwrap(),
        original.replace("units='1'\n", "")
    );
    assert_eq!(
        ok(root, &["tree", "--locked"]),
        "units 1.0.0\nscale 1.0.0 -> units\napp 0.1.0 -> scale\n"
    );
    ok(root, &["remove", "scale", "--project", "Vela.toml"]);
    assert_eq!(ok(root, &["tree", "--locked"]), "app 0.1.0\n");
    assert!(root.join("scale/src/lib.vela").is_file());
    assert!(root.join("vendor/units/1.0.0/src/lib.vela").is_file());
}

#[test]
fn editing_crlf_and_inline_manifests_preserves_unrelated_text_and_notes() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    vela::project::init(root, "app").unwrap();
    library(&root.join("vendor/units/1.2.3"), "units", "1.2.3", "");
    library(&root.join("vendor/scale/1.2.3"), "scale", "1.2.3", "");
    let config = root.join("Vela.toml");
    for original in [
        "# heading\r\n[package]\r\nname='app'\r\nversion='0.1.0'\r\n[dependencies]\r\n# local note\r\nunits='1' # units\r\n",
        "dependencies = { units='1' } # local note\n[package]\nname='app'\nversion='0.1.0'\n",
        "package.name='app'\npackage.version='0.1.0'\n# local note\ndependencies.units='1'\n",
    ] {
        fs::write(&config, original).unwrap();
        ok(root, &["add", "scale@1"]);
        ok(root, &["remove", "scale"]);
        assert_eq!(fs::read_to_string(&config).unwrap(), original);
        ok(root, &["remove", "units"]);
        assert!(
            fs::read_to_string(&config)
                .unwrap()
                .contains("# local note")
        );
        assert_eq!(ok(root, &["tree", "--locked"]), "app 0.1.0\n");
    }
}

#[test]
fn removing_a_dependency_keeps_bom_and_notes_but_never_uses_hashes_inside_strings() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    vela::project::init(root, "app").unwrap();
    let path = root.join("Vela.toml");
    let original = "\u{feff}# heading\n[package]\nname='app'\nversion='0.1.0'\n# note\n[dependencies.old] # address\npath='missing#part' # note";
    fs::write(&path, original).unwrap();
    ok(root, &["remove", "old"]);
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.starts_with("\u{feff}# heading\n"), "{text:?}");
    assert_eq!(text.matches("# note").count(), 2);
    assert_eq!(text.matches("# address").count(), 1);
    assert!(!text.contains("#part"));
    assert!(!text.ends_with('\n'));
    ok(root, &["tree", "--locked"]);
}

#[cfg(unix)]
#[test]
fn concurrent_additions_are_serialized_without_losing_successful_changes() {
    let tmp = tempfile::tempdir().unwrap();
    let app = tmp.path();
    ok(app, &["init", "--name", "app"]);
    let names: Vec<_> = (0..16).map(|i| format!("dep{i:02}")).collect();
    for name in &names {
        library(&app.join(name), name, "1.0.0", "");
    }
    let children: Vec<_> = names
        .iter()
        .map(|name| {
            Command::new(env!("CARGO_BIN_EXE_vela"))
                .current_dir(app)
                .args(["add", name, "--path", name])
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    for child in children {
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{output:?}");
    }
    let tree = ok(app, &["tree", "--locked"]);
    assert_eq!(
        tree.lines().last().unwrap(),
        format!("app 0.1.0 -> {}", names.join(", "))
    );
}

fn rejected(root: &Path, args: &[&str], reason: &str) {
    let manifest = root.join("Vela.toml");
    let lock = root.join("Vela.lock");
    let original = fs::read(&manifest).ok();
    let previous = fs::read(&lock).ok();
    let output = vela(root, args);
    assert_eq!(output.status.code(), Some(1), "{args:?}: {output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(reason),
        "{args:?}: {output:?}"
    );
    assert_eq!(
        fs::read(&manifest).ok(),
        original,
        "changed the manifest for {args:?}"
    );
    assert_eq!(
        fs::read(&lock).ok(),
        previous,
        "changed the lock for {args:?}"
    );
}

#[cfg(unix)]
#[test]
fn read_only_files_are_not_replaced_and_read_only_projects_still_run_locked() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    ok(root, &["init", "--name", "app"]);
    library(&root.join("lib"), "lib", "1.0.0", "");
    for file in ["Vela.toml", "Vela.lock"] {
        let path = root.join(file);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
        rejected(root, &["add", "lib", "--path", "lib"], "read-only");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    }
    ok(root, &["add", "lib", "--path", "lib"]);
    for file in ["Vela.toml", "Vela.lock"] {
        let path = root.join(file);
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o640
        );
    }
    fs::set_permissions(root, fs::Permissions::from_mode(0o555)).unwrap();
    let out = vela(root, &["run", "--locked", "--offline"]);
    fs::set_permissions(root, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(out.stdout, b"42\n", "{out:?}");
    assert!(out.status.success());
}
