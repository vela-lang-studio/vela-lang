use super::{compile_driver, copy_project, run, success};
use std::fs;
use std::path::Path;

fn tracked(root: &Path) -> [Vec<u8>; 2] {
    ["Xeno.toml", "Xeno.lock"].map(|file| fs::read(root.join(file)).unwrap())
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
    let vendor = root.join("vendor/units");
    copy_project(&vendor.join("1.2.0"), &vendor.join("1.3.0"));
    let manifest = vendor.join("1.3.0/Xeno.toml");
    fs::write(
        &manifest,
        fs::read_to_string(&manifest)
            .unwrap()
            .replace("1.2.0", "1.3.0"),
    )
    .unwrap();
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
