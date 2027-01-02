use super::{Path, compile_driver, copy_project, fs, run, success, tracked};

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

fn checksum(lock: &str) -> String {
    let graph = lock.parse::<toml::Table>().unwrap();
    graph["package"][0]["checksum"].as_str().unwrap().to_owned()
}

#[test]
fn only_explicit_updates_can_recover_old_locks_after_reserved_package_renames() {
    let temp = tempfile::tempdir().unwrap();
    let driver = compile_driver(temp.path());
    let seed = Path::new(env!("CARGO_BIN_EXE_xeno"));
    let root = temp.path().join("app");
    copy_project(Path::new("examples/offline"), &root);
    xeno::project::init_library(&root.join("extra"), "extra").unwrap();
    let lock = root.join("Xeno.lock");
    let valid = tracked(&root);
    let old = String::from_utf8(valid[1].clone())
        .unwrap()
        .replace("\"answer\"", "\"process\"")
        .replace("\"scale\"", "\"mem\"")
        // The old root reached the vendor only through the path package.
        .replace(r#"["mem", "units"]"#, r#"["mem"]"#)
        .replace("path:scale", "path:missing")
        .replace("units", "vec");
    fs::write(&lock, &old).unwrap();
    refuses(
        &root,
        seed,
        &["check", "--locked"],
        "Xeno.lock does not satisfy",
    );
    for args in [
        &["check"][..],
        &["check", "--locked"],
        &["lock", "--offline"],
        &["add", "extra", "--path", "extra"],
        &["remove", "units"],
    ] {
        refuses(&root, &driver, args, "invalid package name");
    }
    refuses(&root, &driver, &["update", "--locked"], "locked");
    for tool in [seed, &driver] {
        fs::write(&lock, &old).unwrap();
        success(run(&root, tool, &["update", "--offline"]));
        assert_eq!(tracked(&root), valid);
        success(run(&root, tool, &["check", "--locked", "--offline"]));
    }
}

#[test]
fn an_update_recomputes_uppercase_vendor_checksums_from_the_current_files() {
    let temp = tempfile::tempdir().unwrap();
    let driver = compile_driver(temp.path());
    let seed = Path::new(env!("CARGO_BIN_EXE_xeno"));
    let root = temp.path().join("app");
    copy_project(Path::new("examples/offline"), &root);
    let path = root.join("Xeno.lock");
    let original = fs::read_to_string(&path).unwrap();
    let digest = checksum(&original);
    let old = original.replace(&digest, &digest.to_ascii_uppercase());
    let lib = root.join("vendor/units/1.2.0/src/lib.xeno");
    let changed = format!("// edited\n{}", fs::read_to_string(&lib).unwrap());
    fs::write(&lib, &changed).unwrap();
    fs::write(&path, &old).unwrap();
    for tool in [seed, &driver] {
        for args in [
            ["check", "--locked"],
            ["lock", "--offline"],
            ["remove", "units"],
        ] {
            refuses(&root, tool, &args, "checksum");
        }
    }
    success(run(&root, seed, &["update", "--offline"]));
    let expected = tracked(&root);
    assert_ne!(expected[1], original.as_bytes());
    fs::write(&path, &old).unwrap();
    success(run(&root, &driver, &["update", "--offline"]));
    assert_eq!(tracked(&root), expected);
    assert_eq!(fs::read_to_string(lib).unwrap(), changed);
    success(run(&root, seed, &["check", "--locked"]));
}

#[test]
fn recovery_still_validates_the_old_graph_and_the_current_manifest() {
    let temp = tempfile::tempdir().unwrap();
    let driver = compile_driver(temp.path());
    let seed = Path::new(env!("CARGO_BIN_EXE_xeno"));
    let root = temp.path().join("app");
    copy_project(Path::new("examples/offline"), &root);
    let manifest = fs::read_to_string(root.join("Xeno.toml")).unwrap();
    let old = fs::read_to_string(root.join("Xeno.lock"))
        .unwrap()
        .replace("\"answer\"", "\"mem\"");
    let digest = checksum(&old);
    let update = ["update", "--offline"];
    for (bad, reason) in [
        (
            old.replace("\"mem\"", "\"bad/name\""),
            "invalid package name",
        ),
        (
            old.replace("path:scale", "path:/scale"),
            "invalid path source",
        ),
        (
            old.replace("vendor:units/", "vendor:other/"),
            "invalid vendor source",
        ),
        (old.replace(&digest, &digest[1..]), "invalid checksum"),
        (old.replace(&digest, &"G".repeat(64)), "invalid checksum"),
        (old.replace("0.1.0", "0.1.0-01"), "invalid version"),
        (
            old.replace("\"scale\", \"units\"", "\"units\", \"scale\""),
            "unordered dependency",
        ),
    ] {
        fs::write(root.join("Xeno.lock"), bad).unwrap();
        refuses(&root, seed, &update, "Xeno.lock");
        refuses(&root, &driver, &update, reason);
    }
    fs::write(root.join("Xeno.lock"), old).unwrap();
    for (bad, reason) in [
        (manifest.replace("answer", "mem"), "invalid package name"),
        (manifest.replace("^1.0", ">=1,"), "version"),
    ] {
        fs::write(root.join("Xeno.toml"), bad).unwrap();
        refuses(&root, seed, &update, "Xeno.toml");
        refuses(&root, &driver, &update, reason);
    }
}
