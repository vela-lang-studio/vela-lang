use super::{compile_driver, copy_project, run, success};
use std::fs;
use std::path::Path;

fn tracked(root: &Path) -> [Vec<u8>; 2] {
    ["Xeno.toml", "Xeno.lock"].map(|file| fs::read(root.join(file)).unwrap())
}

fn offer_newer(root: &Path) {
    let vendor = root.join("vendor/units");
    copy_project(&vendor.join("1.2.0"), &vendor.join("1.3.0"));
    let manifest = vendor.join("1.3.0/Xeno.toml");
    let text = fs::read_to_string(&manifest)
        .unwrap()
        .replace("1.2.0", "1.3.0");
    fs::write(manifest, text).unwrap();
}

fn refuses(root: &Path, tool: &Path, args: &[&str], reason: &str) {
    let previous = tracked(root);
    let out = run(root, tool, args);
    assert_eq!(out.status.code(), Some(1), "{args:?} {out:?}");
    let message = if tool == Path::new(env!("CARGO_BIN_EXE_xeno")) {
        out.stderr
    } else {
        assert!(out.stdout.starts_with(b"#error project "), "{out:?}");
        out.stdout
    };
    let diagnostic = String::from_utf8(message).unwrap();
    assert!(diagnostic.contains(reason), "{args:?} {diagnostic}");
    assert_eq!(tracked(root), previous);
}

#[test]
fn added_paths_round_trip_through_both_tools_and_preserve_the_seed_lock() {
    let temp = tempfile::tempdir().unwrap();
    let driver = compile_driver(temp.path());
    let seed = Path::new(env!("CARGO_BIN_EXE_xeno"));
    let root = temp.path().join("app");
    xeno::project::init(&root, "app").unwrap();
    let original = fs::read(root.join("Xeno.toml")).unwrap();
    for dir in [
        "a\"#b",
        "a\\b",
        "a\nb",
        "a\r\nb",
        "a\tb",
        "a\u{8}\u{c}\u{1b}\u{7f}b",
        "a'\"b",
        "a'\\b'",
        "a'''\\\"b",
        "a\n'''\"\"\"\\b",
    ] {
        xeno::project::init_library(&root.join(dir), "units").unwrap();
        let args = ["add", "units", "--path", dir];
        success(run(&root, seed, &args));
        let [_, seed_lock] = tracked(&root);
        success(run(&root, &driver, &["remove", "units"]));
        assert_eq!(fs::read(root.join("Xeno.toml")).unwrap(), original);
        success(run(&root, &driver, &args));
        let [text, lock] = tracked(&root);
        assert_eq!(lock, seed_lock, "{dir:?}");
        let manifest: toml::Table = std::str::from_utf8(&text).unwrap().parse().unwrap();
        assert_eq!(
            manifest["dependencies"]["units"]["path"].as_str(),
            Some(dir)
        );
        success(run(&root, seed, &["check", "--locked", "--offline"]));
        success(run(&root, &driver, &["update", "--offline"]));
        assert_eq!(tracked(&root), [text, lock]);
        success(run(&root, &driver, &["remove", "units"]));
        assert_eq!(fs::read(root.join("Xeno.toml")).unwrap(), original);
    }
}

#[test]
fn edits_of_dotted_and_inline_dependencies_share_seed_locks() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path();
    let driver = compile_driver(base);
    let seed = Path::new(env!("CARGO_BIN_EXE_xeno"));
    for (id, deps) in [
        "dependencies.scale.path='scale'\ndependencies.units='1'\ndependencies.scale.version='1'",
        "dependencies={ scale={\n path='scale', version='1',\n}, units.version='1', }",
        "[dependencies]\nscale.path='scale'\nunits={version='1'}\nscale.version='1'",
    ]
    .iter()
    .enumerate()
    {
        let app = base.join(format!("app{id}"));
        let reference = base.join(format!("seed{id}"));
        for root in [&app, &reference] {
            copy_project(Path::new("examples/offline"), root);
            fs::write(
                root.join("Xeno.toml"),
                format!("package={{name='answer',version='0.1.0'}}\n{deps}\n"),
            )
            .unwrap();
            fs::remove_file(root.join("Xeno.lock")).unwrap();
        }
        for args in [
            &["lock", "--offline"][..],
            &["remove", "scale"],
            &["add", "scale", "--path", "scale", "--version", "1"],
            &["remove", "units"],
            &["add", "units@1"],
        ] {
            success(run(&reference, seed, args));
            success(run(&app, &driver, args));
            let [expected, lock] = tracked(&reference);
            let [actual, generated] = tracked(&app);
            assert_eq!(generated, lock, "{deps} {args:?}");
            let parse = |text| {
                String::from_utf8(text)
                    .unwrap()
                    .parse::<toml::Table>()
                    .unwrap()
            };
            assert_eq!(parse(actual), parse(expected), "{deps} {args:?}");
            let tree = ["tree", "--locked", "--offline"];
            assert_eq!(
                success(run(&app, seed, &tree)),
                success(run(&reference, &driver, &tree))
            );
        }
        success(run(&app, &driver, &["build", "--locked", "-o", "answer"]));
        assert_eq!(success(run(&app, &app.join("answer"), &[])), b"42\n");
    }
}

#[test]
fn malformed_escapes_and_decoded_duplicates_cannot_replace_a_lock_or_manifest() {
    let temp = tempfile::tempdir().unwrap();
    let driver = compile_driver(temp.path());
    let seed = Path::new(env!("CARGO_BIN_EXE_xeno"));
    let root = temp.path().join("app");
    copy_project(Path::new("examples/offline"), &root);
    let path = root.join("Xeno.lock");
    let initial = fs::read_to_string(&path).unwrap();
    for (invalid, reason) in [
        (
            initial.replace("path:scale", r"path:s\qale"),
            "string escape",
        ),
        (
            initial.replace("path:scale", r"path:\uD900"),
            "Unicode scalar",
        ),
        (
            initial.replace("name =", "\"n\\u0061me\" = \"units\"\nname ="),
            "duplicate name",
        ),
        (
            initial.replace("[\"units\"]", r#"["units", "un\x69ts"]"#),
            "duplicate or unordered",
        ),
    ] {
        fs::write(&path, invalid).unwrap();
        let original = tracked(&root);
        for args in [
            ["tree", "--locked"],
            ["remove", "units"],
            ["update", "--offline"],
        ] {
            let reference = run(&root, seed, &args);
            assert_eq!(reference.status.code(), Some(1), "{args:?} {reference:?}");
            assert!(!reference.stderr.is_empty());
            let error = run(&root, &driver, &args);
            let diagnostic = String::from_utf8(error.stdout).unwrap();
            assert_eq!(error.status.code(), Some(1), "{args:?} {diagnostic}");
            assert!(
                diagnostic.starts_with("#error project ") && diagnostic.contains(reason),
                "{args:?} {diagnostic}"
            );
            assert_eq!(tracked(&root), original);
        }
    }
}

#[test]
fn invalid_table_forms_cannot_change_a_manifest_or_its_lock() {
    let temp = tempfile::tempdir().unwrap();
    let driver = compile_driver(temp.path());
    let seed = Path::new(env!("CARGO_BIN_EXE_xeno"));
    let app = temp.path().join("app");
    copy_project(Path::new("examples/offline"), &app);
    let package = "package={name='answer',version='0.1.0'}\n";
    for (invalid, reason) in [
        (r#"dependencies.units = "\v""#, "string escape"),
        (r#"dependencies."\xG0" = "1""#, "hexadecimal"),
        (r#"dependencies.units = "\u12""#, "hexadecimal"),
        (r#"dependencies.units = "\U0001F""#, "hexadecimal"),
        (r#"dependencies.units = "\uD800""#, "Unicode scalar"),
        (r#"dependencies.units = "\uDFFF""#, "Unicode scalar"),
        (r#"dependencies.units = "\U00110000""#, "Unicode scalar"),
        (r#"dependencies.units = "\UFFFFFFFF""#, "Unicode scalar"),
        (r#"dependencies.units = "1\""#, "unterminated"),
        (r#"dependencies.units = """1""#, "unterminated"),
        ("dependencies.units = \"\"\"1\r2\"\"\"", "LF after CR"),
        (r#"dependencies.units = """1\  2""""#, "continuation"),
        (r#"dependencies."""units""" = "1""#, "multiline"),
        (
            r#"dependencies={units="1", "\x75nits"="1"}"#,
            "duplicate dependency",
        ),
        (
            r#"dependencies={units.version="1", units."vers\u0069on"="1"}"#,
            "duplicate dependency",
        ),
        (r#"dependencies.units = "\t1""#, "version"),
        ("package.name='answer'", "duplicate package"),
        ("[package]\nname='answer'", "duplicate package"),
        (
            "dependencies={}\n[dependencies.scale]\npath='scale'",
            "duplicate dependencies",
        ),
        (
            "dependencies.units='1'\n[dependencies]",
            "duplicate dependencies",
        ),
        (
            "dependencies.units='1'\ndependencies.units.version='1'",
            "duplicate dependency",
        ),
        (
            "dependencies={units.version='1', 'units'.version='1'}",
            "duplicate dependency",
        ),
        (
            "dependencies.scale.path='scale'\n[dependencies.scale]\nversion='1'",
            "duplicate dependency",
        ),
        (
            "[dependencies.scale]\npath='scale'\n[dependencies]\nscale.version='1'",
            "duplicate dependency",
        ),
        (
            "dependencies={units={version='1'}, units.path='other'}",
            "duplicate dependency",
        ),
        (
            "dependencies={units={version='1', extra='typo'}}",
            "unknown dependency",
        ),
        ("dependencies.units.unknown='1'", "unknown dependency"),
        ("dependencies={units={}}", "missing dependency"),
        (
            "dependencies={units='1' scale.path='scale'}",
            "unsupported TOML",
        ),
        ("dependencies={units='1',,}", "expected a key"),
        ("dependencies.units.version=1", "expected quoted string"),
        ("dependencies.units.version='1..2'", "version"),
    ] {
        fs::write(app.join("Xeno.toml"), format!("{package}{invalid}\n")).unwrap();
        let original = tracked(&app);
        for args in [
            ["check", "--locked"],
            ["remove", "units"],
            ["update", "--offline"],
        ] {
            let reference = run(&app, seed, &args);
            assert_eq!(reference.status.code(), Some(1), "{invalid} {reference:?}");
            assert!(!reference.stderr.is_empty(), "{reference:?}");
            let error = run(&app, &driver, &args);
            assert_eq!(error.status.code(), Some(1), "{invalid} {error:?}");
            let diagnostic = String::from_utf8(error.stdout).unwrap();
            assert!(
                diagnostic.starts_with("#error project ") && diagnostic.contains(reason),
                "{invalid} {args:?} {diagnostic}"
            );
            assert_eq!(tracked(&app), original);
        }
    }
}

#[test]
fn escaped_pins_keep_their_original_bytes_but_checksums_use_raw_vendor_files() {
    let temp = tempfile::tempdir().unwrap();
    let driver = compile_driver(temp.path());
    let seed = Path::new(env!("CARGO_BIN_EXE_xeno"));
    let root = temp.path().join("app");
    copy_project(Path::new("examples/offline"), &root);
    let path = root.join("Xeno.lock");
    let initial = fs::read_to_string(&path)
        .unwrap()
        .replace("units", r"\x75nits")
        .replace("1.2.0", r"1.\u0032.0")
        .replace("fecf42", r"\u0066ecf42");
    let lock = format!("# preserve this spelling\n{initial}");
    fs::write(&path, &lock).unwrap();
    success(run(&root, &driver, &["update", "--offline"]));
    assert_eq!(fs::read_to_string(&path).unwrap(), lock);
    let vendor = root.join("vendor/units");
    copy_project(&vendor.join("1.2.0"), &vendor.join("1.3.0"));
    let latest = vendor.join("1.3.0/Xeno.toml");
    let text = fs::read_to_string(&latest).unwrap();
    fs::write(&latest, text.replace("1.2.0", "1.3.0")).unwrap();
    success(run(&root, &driver, &["remove", "units"]));
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .contains("vendor:units/1.2.0")
    );
    success(run(&root, seed, &["tree", "--offline", "--locked"]));
    success(run(&root, &driver, &["add", "units@^1"]));
    success(run(&root, &driver, &["update", "--offline"]));
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .contains("vendor:units/1.3.0")
    );
    let updated = tracked(&root);
    let original = fs::read_to_string(&latest).unwrap();
    fs::write(&latest, original.replace("\"units\"", r#""\x75nits""#)).unwrap();
    let failure = run(&root, &driver, &["check", "--locked"]);
    assert_eq!(failure.status.code(), Some(1));
    assert_eq!(
        failure.stdout,
        b"#error project vendor checksum mismatch for vendor:units/1.3.0\n"
    );
    assert_eq!(tracked(&root), updated);
    fs::remove_file(&path).unwrap();
    success(run(&root, &driver, &["lock", "--offline"]));
    assert_ne!(tracked(&root)[1], updated[1]);
    success(run(&root, seed, &["check", "--locked"]));
}

#[test]
fn edits_and_updates_preserve_pins_and_round_trip_a_real_project() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path();
    let driver = compile_driver(base);
    let root = base.join("app");
    copy_project(Path::new("examples/offline"), &root);
    let start = tracked(&root);
    for name in ["scale", "units"] {
        success(run(
            base,
            &driver,
            &["remove", name, "--project", "app/Xeno.toml", "--offline"],
        ));
    }
    let empty = success(run(&root, &driver, &["tree", "--locked"]));
    assert_eq!(empty, b"answer 0.1.0\n");
    success(run(
        base,
        &driver,
        &[
            "add",
            "--project",
            "app",
            "scale",
            "--path",
            "scale",
            "--version",
            "^1.0",
        ],
    ));
    success(run(&root, &driver, &["add", "units@^1.0", "--offline"]));
    assert_eq!(tracked(&root), start);
    offer_newer(&root);
    success(run(&root, &driver, &["remove", "units"]));
    success(run(&root, &driver, &["add", "units", "--version", "^1.0"]));
    assert_eq!(tracked(&root), start);
    success(run(base, &driver, &["update", "app", "--offline"]));
    let next = tracked(&root);
    assert_eq!(next[0], start[0]);
    assert!(String::from_utf8_lossy(&next[1]).contains("1.3.0"));
    let seed = Path::new(env!("CARGO_BIN_EXE_xeno"));
    success(run(&root, seed, &["check", "--locked"]));
    success(run(&root, &driver, &["build", "--locked", "-o", "program"]));
    assert_eq!(success(run(&root, &root.join("program"), &[])), b"42\n");
    assert!(!base.join("Xeno.lock").exists());
}

#[test]
fn concurrent_edits_with_the_seed_share_the_same_directory_lock() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path();
    let driver = compile_driver(base);
    let seed = Path::new(env!("CARGO_BIN_EXE_xeno"));
    success(run(base, &driver, &["init", "app"]));
    let root = base.join("app");
    for i in 0..8 {
        success(run(&root, &driver, &["init", "--lib", &format!("dep{i}")]));
    }
    let start = std::sync::Barrier::new(8);
    std::thread::scope(|s| {
        for i in 0..8 {
            let start = &start;
            let root = &root;
            let tool = if i % 2 == 0 { &driver } else { seed };
            s.spawn(move || {
                let name = format!("dep{i}");
                start.wait();
                success(run(root, tool, &["add", &name, "--path", &name]));
            });
        }
    });
    let tree = success(run(&root, &driver, &["tree", "--locked"]));
    assert_eq!(tree, success(run(&root, seed, &["tree", "--locked"])));
    assert_eq!(tree.iter().filter(|&&b| b == 10).count(), 9);
}

#[test]
fn invalid_edits_and_failed_lock_publication_leave_the_manifest_unchanged() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path();
    let driver = compile_driver(base);
    let root = base.join("app");
    copy_project(Path::new("examples/offline"), &root);
    let initial = tracked(&root);
    let rejected = |args: &[&str]| {
        let out = run(&root, &driver, args);
        assert!(!out.status.success(), "{args:?}");
        assert_eq!(tracked(&root), initial, "{args:?}");
    };
    for args in [
        &["add", "units@^1"][..],
        &["add", "other"],
        &["add", "absent", "--path", "missing"],
        &["add", "name@1", "--version", "1"],
        &["remove", "absent"],
        &["remove", "units", "--version", "1"],
        &["add", "x", "--path", "scale"],
        &["update", "--locked"],
        &["update", "--project", "."],
    ] {
        rejected(args);
    }
    let lock = root.join("Xeno.lock");
    fs::set_permissions(&lock, fs::Permissions::from_mode(0o444)).unwrap();
    rejected(&["remove", "scale"]);
    fs::set_permissions(&lock, fs::Permissions::from_mode(0o640)).unwrap();
    fs::hard_link(&lock, root.join("backup")).unwrap();
    rejected(&["remove", "scale"]);
    fs::remove_file(root.join("backup")).unwrap();
    fs::remove_file(&lock).unwrap();
    success(run(&root, &driver, &["remove", "units"]));
    success(run(&root, &driver, &["add", "units@^1.0"]));
    assert_eq!(tracked(&root), initial);
}

#[path = "edits/format.rs"]
mod format;
#[path = "edits/order.rs"]
mod order;
#[path = "edits/recovery.rs"]
mod recovery;

#[test]
fn a_path_without_a_requirement_accepts_prereleases_but_a_wildcard_does_not() {
    let temp = tempfile::tempdir().unwrap();
    let driver = compile_driver(temp.path());
    let seed = Path::new(env!("CARGO_BIN_EXE_xeno"));
    let root = temp.path().join("app");
    xeno::project::init(&root, "app").unwrap();
    xeno::project::init_library(&root.join("dep"), "dep").unwrap();
    let path = root.join("dep/Xeno.toml");
    let dep = fs::read_to_string(&path)
        .unwrap()
        .replace("0.1.0", "1.2.3-rc.2+local");
    fs::write(&path, &dep).unwrap();
    success(run(&root, seed, &["lock", "--offline"]));
    let empty = tracked(&root);
    for tool in [seed, &driver] {
        for (requirement, allowed) in [
            (None, true),
            (Some("*"), false),
            (Some("1.2"), false),
            (Some(">=1.2.2-rc.1"), false),
            (Some(">=1.2.3-rc.1, <1.2.3"), true),
            (Some(">=1.2.3-rc.10"), false),
            (Some("=1.2.3-rc.2+other"), true),
            (Some("1.2.3-rc.02"), false),
        ] {
            fs::write(root.join("Xeno.toml"), &empty[0]).unwrap();
            let mut add = vec!["add", "dep", "--path", "dep", "--offline"];
            if let Some(req) = requirement {
                add.extend(["--version", req]);
            }
            let result = run(&root, tool, &add);
            if allowed {
                success(result);
                for reader in [seed, &driver] {
                    success(run(&root, reader, &["check", "--locked", "--offline"]));
                }
                success(run(&root, tool, &["remove", "dep", "--offline"]));
                assert_eq!(tracked(&root)[1], empty[1]);
            } else {
                assert_eq!(result.status.code(), Some(1), "{add:?} {result:?}");
                let diagnostic =
                    String::from_utf8([result.stdout, result.stderr].concat()).unwrap();
                let reason = if tool == driver || requirement == Some("1.2.3-rc.02") {
                    "version"
                } else {
                    "requires dep"
                };
                assert!(diagnostic.contains(reason), "{add:?} {diagnostic}");
                assert_eq!(tracked(&root), empty);
            }
            assert_eq!(fs::read_to_string(&path).unwrap(), dep);
        }
    }
}
