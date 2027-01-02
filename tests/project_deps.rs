use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn xeno(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_xeno"))
        .env("PATH", "")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

fn ok(dir: &Path, args: &[&str]) -> String {
    let out = xeno(dir, args);
    assert!(out.status.success(), "{args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn library(dir: &Path, name: &str, version: &str, deps: &str) {
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(
        dir.join("Xeno.toml"),
        format!("[package]\nname='{name}'\nversion='{version}'\n[dependencies]\n{deps}"),
    )
    .unwrap();
    fs::write(dir.join("src/lib.xeno"), "pub fn answer()->i64{return 42;}").unwrap();
}

#[test]
fn adding_a_path_dependency_makes_it_callable_in_locked_mode() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    ok(root, &["init", "app"]);
    let app = root.join("app");
    library(&root.join("my lib"), "answers", "1.2.0", "");
    fs::write(
        app.join("src/main.xeno"),
        "fn main()->i64{return answers::answer();}",
    )
    .unwrap();
    ok(
        &app,
        &["add", "answers", "--path", "../my lib", "--offline"],
    );
    let manifest = fs::read_to_string(app.join("Xeno.toml")).unwrap();
    assert!(
        manifest.contains("answers = { path = \"../my lib\" }"),
        "{manifest}"
    );
    let lock = fs::read_to_string(app.join("Xeno.lock")).unwrap();
    assert!(lock.contains("path:../my lib"), "{lock}");
    assert_eq!(ok(&app, &["run", "--locked"]), "42\n");
}

#[test]
fn adding_a_vendor_requirement_keeps_compatible_pins_and_comments_offline() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    xeno::project::init(root, "app").unwrap();
    let original = "# keep header\n[package] # app\nname='app'\nversion='0.1.0'\n\n[dependencies]\n# use stable units\nunits  =  '^1' # keep pin\n";
    fs::write(root.join("Xeno.toml"), original).unwrap();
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
    let manifest = fs::read_to_string(root.join("Xeno.toml")).unwrap();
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
    xeno::project::init(&app, "app").unwrap();
    library(&app.join("src dir/lib"), "lib", "1.0.2", "");
    ok(
        root,
        &[
            "add",
            "--project",
            "app/Xeno.toml",
            "lib",
            "--path",
            "src dir/lib",
            "--version",
            "^1",
        ],
    );
    let manifest = fs::read_to_string(app.join("Xeno.toml")).unwrap();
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
    assert!(!root.join("Xeno.lock").exists());
}

#[test]
fn removing_a_direct_dependency_keeps_shared_transitive_packages_and_prunes_orphans() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    xeno::project::init(root, "app").unwrap();
    let original = "[package]\nname='app'\nversion='0.1.0'\n\n[dependencies]\nunits='1'\n# scale still needs units\nscale = { path='scale' } # keep\n";
    fs::write(root.join("Xeno.toml"), original).unwrap();
    library(&root.join("scale"), "scale", "1.0.0", "units='1'");
    library(&root.join("vendor/units/1.0.0"), "units", "1.0.0", "");
    ok(root, &["lock"]);
    library(&root.join("vendor/units/1.5.0"), "units", "1.5.0", "");
    ok(root, &["remove", "units", "--offline"]);
    assert_eq!(
        fs::read_to_string(root.join("Xeno.toml")).unwrap(),
        original.replace("units='1'\n", "")
    );
    assert_eq!(
        ok(root, &["tree", "--locked"]),
        "units 1.0.0\nscale 1.0.0 -> units\napp 0.1.0 -> scale\n"
    );
    ok(root, &["remove", "scale", "--project", "Xeno.toml"]);
    assert_eq!(ok(root, &["tree", "--locked"]), "app 0.1.0\n");
    assert!(root.join("scale/src/lib.xeno").is_file());
    assert!(root.join("vendor/units/1.0.0/src/lib.xeno").is_file());
}

#[test]
fn editing_crlf_and_inline_manifests_preserves_unrelated_text_and_notes() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    xeno::project::init(root, "app").unwrap();
    library(&root.join("vendor/units/1.2.3"), "units", "1.2.3", "");
    library(&root.join("vendor/scale/1.2.3"), "scale", "1.2.3", "");
    let config = root.join("Xeno.toml");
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
    xeno::project::init(root, "app").unwrap();
    let path = root.join("Xeno.toml");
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
            Command::new(env!("CARGO_BIN_EXE_xeno"))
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
    let manifest = root.join("Xeno.toml");
    let lock = root.join("Xeno.lock");
    let original = fs::read(&manifest).ok();
    let previous = fs::read(&lock).ok();
    let output = xeno(root, args);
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
    for file in ["Xeno.toml", "Xeno.lock"] {
        let path = root.join(file);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
        rejected(root, &["add", "lib", "--path", "lib"], "read-only");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o464)).unwrap();
        // The owner cannot write even when group members can. Root may override it.
        if fs::OpenOptions::new().write(true).open(&path).is_err() {
            rejected(root, &["add", "lib", "--path", "lib"], "cannot write");
        }
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    }
    ok(root, &["add", "lib", "--path", "lib"]);
    for file in ["Xeno.toml", "Xeno.lock"] {
        let path = root.join(file);
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o640
        );
    }
    fs::set_permissions(root, fs::Permissions::from_mode(0o555)).unwrap();
    let out = xeno(root, &["run", "--locked", "--offline"]);
    fs::set_permissions(root, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(out.stdout, b"42\n", "{out:?}");
    assert!(out.status.success());
}

#[cfg(unix)]
#[test]
fn dependency_edits_reject_linked_inputs_even_in_ancestor_components() {
    use std::os::unix::fs::symlink;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    ok(root, &["init", "--name", "app"]);
    library(&root.join("local/lib"), "lib", "1.0.0", "");
    let add = ["add", "lib", "--path", "local/lib"];
    for file in [
        "Xeno.toml",
        "Xeno.lock",
        "local/lib/Xeno.toml",
        "local/lib/src/lib.xeno",
    ] {
        let path = root.join(file);
        let real = path.with_extension("original");
        fs::rename(&path, &real).unwrap();
        symlink(&real, &path).unwrap();
        let previous = fs::read(&real).unwrap();
        rejected(root, &add, "symlink");
        assert_eq!(fs::read(&real).unwrap(), previous);
        assert!(path.is_symlink());
        fs::remove_file(&path).unwrap();
        fs::rename(&real, &path).unwrap();
    }
    symlink(root.join("local/lib"), root.join("pkg")).unwrap();
    for path in ["pkg/", "pkg/.", "./pkg//.", "pkg/././"] {
        rejected(root, &["add", "lib", "--path", path], "symlink");
    }
    symlink(root.join("local"), root.join("linked")).unwrap();
    rejected(root, &["add", "lib", "--path", "linked/lib"], "symlink");
    symlink(root, root.join("alias")).unwrap();
    rejected(
        root,
        &[
            "add",
            "lib",
            "--path",
            "local/lib",
            "--project",
            "alias/local/..",
        ],
        "symlink",
    );
}

#[cfg(unix)]
#[test]
fn an_edit_never_severs_a_hard_link_or_replaces_a_non_file() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    ok(root, &["init", "--name", "app"]);
    library(&root.join("lib"), "lib", "1.0.0", "");
    let args = ["add", "lib", "--path", "lib"];
    for name in ["Xeno.toml", "Xeno.lock"] {
        let path = root.join(name);
        let other = root.join("elsewhere");
        fs::hard_link(&path, &other).unwrap();
        rejected(root, &args, "hard link");
        fs::remove_file(&other).unwrap();
        fs::rename(&path, &other).unwrap();
        fs::create_dir(&path).unwrap();
        rejected(root, &args, "regular file");
        assert!(path.is_dir());
        fs::remove_dir(&path).unwrap();
        fs::rename(&other, &path).unwrap();
    }
}

#[test]
fn malformed_edits_fail_before_writing_the_manifest_or_a_first_lock() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    xeno::project::init(root, "app").unwrap();
    library(&root.join("src#lib"), "lib", "1.0.2", "");
    for (args, reason) in [
        (vec!["add", "lib"], "requires"),
        (vec!["add", "lib@1", "--path", "."], "requires"),
        (vec!["add", "lib@1", "--version", "2"], "requires"),
        (vec!["add", "lib@oops"], "invalid version requirement"),
        (
            vec!["add", "lib", "--path", "src#lib", "--version", "oops"],
            "invalid version requirement",
        ),
        (
            vec!["add", "lib", "--path", "src#lib", "--version", "2"],
            "found 1.0.2",
        ),
        (vec!["add", "other", "--path", "src#lib"], "found lib"),
        (vec!["add", "x.y@1"], "invalid package name"),
        (vec!["add", "fn@1"], "invalid package name"),
        (vec!["add", "io@1"], "invalid package name"),
        (vec!["add", "missing@1"], "no compatible vendor version"),
        (vec!["add", "lib", "--path"], "missing value"),
        (vec!["add", "lib@1", "--locked"], "unexpected argument"),
        (
            vec!["add", "lib@1", "--path", "src#lib", "--path", "lib"],
            "unexpected argument",
        ),
        (
            vec!["remove", "lib", "--version", "1"],
            "unexpected argument",
        ),
        (vec!["remove", "lib"], "no direct dependency"),
        (
            vec!["remove", "lib", "--project", "src/main.xeno"],
            "expected Xeno.toml",
        ),
    ] {
        rejected(root, &args, reason);
    }
    assert!(!root.join("Xeno.lock").exists());
    ok(root, &["add", "lib", "--path", "src#lib"]);
    rejected(root, &["add", "lib@1"], "already exists");
}

#[test]
fn an_addition_exhausts_new_candidates_before_relaxing_an_existing_pin() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    ok(root, &["init", "--name", "app"]);
    library(&root.join("vendor/units/1.0.0"), "units", "1.0.0", "");
    ok(root, &["add", "units@1"]);
    library(&root.join("vendor/units/1.9.0"), "units", "1.9.0", "");
    library(
        &root.join("vendor/zoom/1.2.0"),
        "zoom",
        "1.2.0",
        "units='1.9'",
    );
    library(
        &root.join("vendor/zoom/1.1.0"),
        "zoom",
        "1.1.0",
        "units='1'",
    );
    ok(root, &["add", "zoom@1"]);
    assert_eq!(
        ok(root, &["tree", "--locked"]),
        "units 1.0.0\nzoom 1.1.0 -> units\napp 0.1.0 -> units, zoom\n"
    );
    ok(root, &["remove", "zoom"]);
    ok(root, &["add", "zoom@=1.2.0"]);
    assert_eq!(
        ok(root, &["tree", "--locked"]),
        "units 1.9.0\nzoom 1.2.0 -> units\napp 0.1.0 -> units, zoom\n"
    );
}

#[test]
fn a_fixed_pin_conflict_does_not_force_opening_unrelated_versions() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    ok(root, &["init", "--name", "app"]);
    library(&root.join("vendor/units/1.0.0"), "units", "1.0.0", "");
    ok(root, &["add", "units@1"]);
    library(&root.join("vendor/units/1.9.0"), "units", "1.9.0", "");
    library(
        &root.join("vendor/zoom/1.2.0"),
        "zoom",
        "1.2.0",
        "units='1.9'",
    );
    library(
        &root.join("vendor/zoom/1.1.0"),
        "zoom",
        "1.1.0",
        "units='1'",
    );
    library(&root.join("vendor/extra/1.2.0"), "extra", "1.2.0", "");
    fs::create_dir(root.join("vendor/extra/1.0.0")).unwrap();
    library(
        &root.join("bundle"),
        "bundle",
        "1.1.0",
        "extra='1'\nzoom='1'",
    );
    ok(root, &["add", "bundle", "--path", "bundle"]);
    let tree = ok(root, &["tree", "--locked"]);
    assert!(tree.contains("units 1.0.0\nzoom 1.1.0 -> units"), "{tree}");
    assert!(tree.contains("extra 1.2.0"), "{tree}");
}

#[test]
fn removing_a_key_cannot_hide_an_invalid_original_manifest() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    ok(root, &["init", "--name", "app"]);
    fs::write(
        root.join("Xeno.toml"),
        "[package]\nname='app'\nversion='0.1.0'\n[dependencies]\nold={path='old', typo=42}\n",
    )
    .unwrap();
    rejected(root, &["remove", "old"], "Xeno.toml");
}

#[cfg(unix)]
#[test]
fn initialization_does_not_create_unusable_projects_through_directory_links() {
    use std::os::unix::fs::symlink;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::create_dir(root.join("real")).unwrap();
    symlink(root.join("real"), root.join("linked")).unwrap();
    rejected(root, &["init", "linked/app"], "symlink");
    assert!(!root.join("real/app").exists());
}

#[test]
fn dependency_edits_keep_graph_errors_and_invalid_locks_visible() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    ok(root, &["init", "--name", "app"]);
    library(&root.join("lib"), "lib", "1.0.0", "");
    let pin = root.join("vendor/units/1.0.0");
    library(&pin, "units", "1.0.0", "");
    ok(root, &["add", "units@1"]);
    library(&root.join("vendor/units/1.9.0"), "units", "1.9.0", "");
    let add = ["add", "lib", "--path", "lib"];
    fs::write(pin.join("src/lib.xeno"), "# changed\n").unwrap();
    rejected(root, &add, "checksum mismatch");
    fs::rename(&pin, root.join("missing")).unwrap();
    rejected(root, &add, "pinned in Xeno.lock is missing");
    library(&pin, "units", "1.0.0", "");

    library(&root.join("lib"), "lib", "1.0.0", "app={path='..'}");
    rejected(root, &add, "dependency cycle");
    library(
        &root.join("lib"),
        "lib",
        "1.0.0",
        "units={path='../vendor/units/1.0.0'}",
    );
    rejected(root, &add, "conflicting sources");
    library(&root.join("lib"), "lib", "1.0.0", "units='1'");
    ok(root, &add);
    ok(root, &["remove", "units"]);
    rejected(root, &["remove", "units"], "no direct dependency");

    fs::write(root.join("Xeno.lock"), "format=2\npackage=[]\n").unwrap();
    rejected(root, &["remove", "lib"], "unsupported lock file");
    rejected(root, &["add", "units@1"], "unsupported lock file");
}

#[test]
fn relaxing_one_pin_does_not_probe_an_unrelated_unlocked_version() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    ok(root, &["init", "--name", "app"]);
    for name in ["extra", "units"] {
        library(
            &root.join("vendor").join(name).join("1.0.0"),
            name,
            "1.0.0",
            "",
        );
        ok(root, &["add", &format!("{name}@1")]);
    }
    fs::create_dir(root.join("vendor/extra/1.9.0")).unwrap();
    library(&root.join("vendor/units/1.9.0"), "units", "1.9.0", "");
    library(
        &root.join("vendor/zoom/1.2.0"),
        "zoom",
        "1.2.0",
        "units='1.9'",
    );
    ok(root, &["add", "zoom@1"]);
    assert_eq!(
        ok(root, &["tree", "--locked"]),
        "extra 1.0.0\nunits 1.9.0\nzoom 1.2.0 -> units\napp 0.1.0 -> extra, units, zoom\n"
    );
}

#[test]
fn a_required_upgrade_skips_intervening_siblings_in_either_choice_order() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    ok(root, &["init", "--name", "app"]);
    for name in ["zulu", "middle"] {
        library(
            &root.join("vendor").join(name).join("1.0.0"),
            name,
            "1.0.0",
            "",
        );
        ok(root, &["add", &format!("{name}@1")]);
    }
    fs::create_dir(root.join("vendor/middle/1.9.0")).unwrap();
    library(&root.join("vendor/zulu/1.9.0"), "zulu", "1.9.0", "");
    library(
        &root.join("vendor/alpha/1.0.0"),
        "alpha",
        "1.0.0",
        "zulu='1.9'",
    );
    ok(root, &["add", "alpha@1"]);
    let tree = ok(root, &["tree", "--locked"]);
    assert!(
        tree.contains("middle 1.0.0") && tree.contains("zulu 1.9.0"),
        "{tree}"
    );
}

#[test]
fn editing_a_crlf_manifest_preserves_a_continued_requirement() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    ok(root, &["init", "--name", "app"]);
    for name in ["units", "scale"] {
        library(
            &root.join("vendor").join(name).join("1.0.0"),
            name,
            "1.0.0",
            "",
        );
    }
    let path = root.join("Xeno.toml");
    for bom in ["", "\u{feff}"] {
        for ending in ["", "\r\n"] {
            let text = format!(
                "{bom}[package]\r\nname='app'\r\nversion='0.1.0'\r\n[dependencies]\r\nunits=\"\"\"\\\r\n   1\"\"\" # hello{ending}"
            );
            fs::write(&path, &text).unwrap();
            ok(root, &["lock"]);
            ok(root, &["add", "scale@1"]);
            ok(root, &["tree", "--locked"]);
            ok(root, &["remove", "scale"]);
            assert_eq!(fs::read_to_string(&path).unwrap(), text);
        }
    }
}

#[test]
fn cycles_and_path_conflicts_do_not_retry_unrelated_vendor_releases() {
    for conflict in [
        "zulu='1'",
        "unit={path='../../../first',version='2'}",
        "unit={path='../../../second'}",
        "unit='1'",
    ] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        ok(root, &["init", "--name", "app"]);
        for (dir, name, ver) in [
            ("first", "unit", "1.0.0"),
            ("second", "unit", "1.0.0"),
            ("vendor/unit/1.0.0", "unit", "1.0.0"),
            ("vendor/middle/1.9.0", "middle", "1.9.0"),
            ("vendor/zulu/1.0.0", "zulu", "1.0.0"),
        ] {
            library(&root.join(dir), name, ver, "");
        }
        fs::create_dir(root.join("vendor/middle/1.0.0")).unwrap();
        library(&root.join("vendor/zulu/1.9.0"), "zulu", "1.9.0", conflict);
        library(
            &root.join("bundle"),
            "bundle",
            "1.0.0",
            "middle='1'\nunit={path='../first'}\nzulu='1'",
        );
        ok(root, &["add", "bundle", "--path", "bundle"]);
        let tree = ok(root, &["tree", "--locked"]);
        assert!(
            tree.contains("zulu 1.0.0") && tree.contains("middle 1.9.0"),
            "{tree}"
        );
    }
}

#[test]
fn switching_the_first_requester_can_resolve_two_paths_with_the_same_package_name() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    ok(root, &["init", "--name", "app"]);
    for dir in ["first", "second"] {
        library(&root.join(dir), "unit", "1.0.0", "");
    }
    for (name, version, path) in [
        ("alpha", "1.9.0", "second"),
        ("alpha", "1.0.0", "first"),
        ("zulu", "1.0.0", "first"),
    ] {
        library(
            &root.join("vendor").join(name).join(version),
            name,
            version,
            &format!("unit={{path='../../../{path}'}}"),
        );
    }
    library(
        &root.join("bundle"),
        "bundle",
        "1.0.0",
        "alpha='1'\nzulu='1'",
    );
    ok(root, &["add", "bundle", "--path", "bundle"]);
    let tree = ok(root, &["tree", "--locked"]);
    assert!(
        tree.contains("alpha 1.0.0") && tree.contains("zulu 1.0.0"),
        "{tree}"
    );
}
