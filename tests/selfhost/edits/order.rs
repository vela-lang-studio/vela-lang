use super::{Path, compile_driver, copy_project, fs, offer_newer, refuses, run, success, tracked};

const SEED: &str = env!("CARGO_BIN_EXE_xeno");
const ADD: &[&str] = &["add", "extra", "--path", "extra", "--offline"];
const REMOVE: &[&str] = &["remove", "alpha", "--offline"];
const UPDATE: &[&str] = &["update", "--offline"];

fn reordered(root: &Path) -> String {
    copy_project(Path::new("examples/offline"), root);
    for name in ["alpha", "extra"] {
        xeno::project::init_library(&root.join(name), name).unwrap();
    }
    success(run(
        root,
        Path::new(SEED),
        &["add", "alpha", "--path", "alpha", "--offline"],
    ));
    let canonical = fs::read_to_string(root.join("Xeno.lock")).unwrap();
    let mut entries: Vec<_> = canonical.split("[[package]]").collect();
    // Both alpha and units precede their consumers in either order.
    assert!(entries[1].contains("name = \"alpha\""));
    assert!(entries[2].contains("name = \"units\""));
    entries.swap(1, 2);
    entries.join("[[package]]")
}

#[test]
fn an_edit_resolves_a_permuted_graph_from_current_manifests_and_matching_pins() {
    let temp = tempfile::tempdir().unwrap();
    let driver = compile_driver(temp.path());
    let root = temp.path().join("app");
    let old = reordered(&root);
    let [manifest, canonical] = tracked(&root);
    let lock = root.join("Xeno.lock");
    let seed = Path::new(SEED);
    fs::write(&lock, &old).unwrap();
    for cmd in ["check", "tree", "lock", "build"] {
        let args = &[cmd, "--locked", "--offline"];
        refuses(&root, seed, args, "out of date");
        refuses(&root, &driver, args, "out-of-order package");
        refuses(&root, &driver, &[cmd, "--offline"], "out-of-order package");
    }
    assert!(!root.join(".xeno/answer").exists());
    success(run(&root, &driver, UPDATE));
    assert_eq!(fs::read(&lock).unwrap(), canonical);

    offer_newer(&root);
    let moved = old
        .replace("path:alpha", "path:missing")
        .replace("format = 1", "format = 0x0_1");
    for args in [ADD, REMOVE, UPDATE] {
        let edit = |tool: &Path| {
            fs::write(root.join("Xeno.toml"), &manifest).unwrap();
            fs::write(&lock, &moved).unwrap();
            success(run(&root, tool, args));
            for reader in [seed, driver.as_path()] {
                success(run(&root, reader, &["check", "--locked", "--offline"]));
            }
            tracked(&root)
        };
        let expected = edit(seed);
        assert_eq!(edit(&driver), expected);
        let version = if args == UPDATE { "1.3.0" } else { "1.2.0" };
        assert!(String::from_utf8_lossy(&expected[1]).contains(&format!("vendor:units/{version}")));
    }
}

#[test]
fn an_edit_cannot_replace_a_missing_or_changed_pin_with_a_newer_release() {
    let temp = tempfile::tempdir().unwrap();
    let driver = compile_driver(temp.path());
    let root = temp.path().join("app");
    let old = reordered(&root);
    offer_newer(&root);
    let lock = root.join("Xeno.lock");
    fs::write(&lock, &old).unwrap();
    let pinned = root.join("vendor/units/1.2.0");
    fs::write(pinned.join("src/lib.xeno"), "pub fn base()->i64{return 0;}").unwrap();
    for reason in ["checksum mismatch", "missing"] {
        if reason == "missing" {
            fs::rename(&pinned, root.join("old")).unwrap();
        }
        for tool in [Path::new(SEED), driver.as_path()] {
            for args in [ADD, REMOVE] {
                refuses(&root, tool, args, reason);
            }
        }
    }
    for tool in [Path::new(SEED), driver.as_path()] {
        fs::write(&lock, &old).unwrap();
        success(run(&root, tool, UPDATE));
        assert!(
            fs::read_to_string(&lock)
                .unwrap()
                .contains("vendor:units/1.3.0")
        );
        success(run(&root, tool, &["check", "--locked", "--offline"]));
    }
}

#[test]
fn every_edit_still_rejects_unreachable_forward_duplicate_or_malformed_entries() {
    let temp = tempfile::tempdir().unwrap();
    let driver = compile_driver(temp.path());
    let root = temp.path().join("app");
    let old = reordered(&root);
    for (graph, reason) in [
        (
            old.replace("\"alpha\", \"scale\"", "\"scale\""),
            "unreachable package",
        ),
        (
            old.replacen("dependencies = []", "dependencies = [\"scale\"]", 1),
            "must precede",
        ),
        (
            old.replace("\"alpha\", \"scale\"", "\"scale\", \"alpha\""),
            "unordered dependency",
        ),
        (
            old.replace("\"alpha\", \"scale\"", "\"alpha\", \"alpha\", \"scale\""),
            "duplicate",
        ),
        (
            old.replace("path:alpha", "path:/alpha"),
            "invalid path source",
        ),
        (
            old.replace("vendor:units/", "vendor:scale/"),
            "invalid vendor source",
        ),
        (
            old.replace("checksum = \"", "checksum = \"z"),
            "invalid checksum",
        ),
    ] {
        fs::write(root.join("Xeno.lock"), graph).unwrap();
        for args in [ADD, REMOVE, UPDATE] {
            refuses(&root, Path::new(SEED), args, "Xeno.lock");
            refuses(&root, &driver, args, reason);
        }
    }
}
