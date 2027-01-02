use super::{Path, compile_driver, copy_project, fs, run, success, tracked};

fn lock_with(value: &str) -> String {
    let graph = include_str!("../../../examples/offline/Xeno.lock");
    graph
        .replacen("format = 1", &format!("format\t=\t{value}# pin"), 1)
        .replace('\n', "\r\n")
}

#[test]
fn all_integer_spellings_of_one_survive_locked_reads_and_no_op_updates() {
    let temp = tempfile::tempdir().unwrap();
    let driver = compile_driver(temp.path());
    let seed = Path::new(env!("CARGO_BIN_EXE_xeno"));
    let root = temp.path().join("app");
    copy_project(Path::new("examples/offline"), &root);
    let lock = root.join("Xeno.lock");
    for value in [
        "1", "+1", "0b1", "0b00_01", "0o01", "0o0_0_1", "0x1", "0x000_01",
    ] {
        fs::write(&lock, lock_with(value)).unwrap();
        let expected = tracked(&root);
        for tool in [seed, driver.as_path()] {
            for args in [
                &["check", "--locked", "--offline"][..],
                &["lock", "--locked", "--offline"],
                &["update", "--offline"],
            ] {
                let out = run(&root, tool, args);
                assert!(out.status.success(), "{tool:?} {value} {args:?} {out:?}");
                assert_eq!(tracked(&root), expected, "{tool:?} {value} {args:?}");
            }
            let path = temp.path().join("program");
            success(run(
                &root,
                tool,
                &[
                    "build",
                    "--locked",
                    "--offline",
                    "-o",
                    path.to_str().unwrap(),
                ],
            ));
            assert_eq!(success(run(&root, &path, &[])), b"42\n");
            fs::remove_file(&path).unwrap();
            assert_eq!(tracked(&root), expected);
        }
    }
}

#[test]
fn editing_a_lock_with_a_padded_format_emits_the_canonical_changed_graph() {
    let temp = tempfile::tempdir().unwrap();
    let driver = compile_driver(temp.path());
    let seed = Path::new(env!("CARGO_BIN_EXE_xeno"));
    let root = temp.path().join("app");
    copy_project(Path::new("examples/offline"), &root);
    xeno::project::init_library(&root.join("extra"), "extra").unwrap();
    let original = tracked(&root);
    let lock = root.join("Xeno.lock");
    let add = &["add", "extra", "--path", "extra", "--offline"];
    let remove = &["remove", "extra", "--offline"];
    for tool in [seed, driver.as_path()] {
        let token = format!("0x{}1", "0_".repeat(1024));
        fs::write(&lock, lock_with(&token)).unwrap();
        success(run(&root, tool, add));
        let expanded = fs::read_to_string(&lock).unwrap();
        assert!(expanded.starts_with("format = 1\n"));
        for reader in [seed, driver.as_path()] {
            success(run(&root, reader, &["check", "--locked", "--offline"]));
        }
        fs::write(&lock, expanded.replacen("format = 1", "format = +1", 1)).unwrap();
        success(run(&root, tool, remove));
        assert_eq!(tracked(&root), original);
    }
}

#[test]
fn unsupported_numbers_or_invalid_separators_never_authorize_a_rewrite() {
    let temp = tempfile::tempdir().unwrap();
    let driver = compile_driver(temp.path());
    let seed = Path::new(env!("CARGO_BIN_EXE_xeno"));
    let root = temp.path().join("app");
    copy_project(Path::new("examples/offline"), &root);
    xeno::project::init_library(&root.join("extra"), "extra").unwrap();
    let lock = root.join("Xeno.lock");
    for value in [
        "",
        "-1",
        "++1",
        "+ 1",
        "0",
        "2",
        "01",
        "+01",
        "0_1",
        "_1",
        "1_",
        "1_0",
        "1 0",
        "+0x1",
        "-0o1",
        "0B1",
        "0O1",
        "0X1",
        "0x",
        "0b_1",
        "0o0__1",
        "0x0_1_",
        "0b10",
        "0b2",
        "0o08",
        "0xg",
        "0x1f",
        "1.0",
        "1e0",
        "true",
        "'1'",
        "１",
        "0x0000",
        "0x10000000000000001",
        "18446744073709551617",
    ] {
        fs::write(&lock, lock_with(value)).unwrap();
        let original = tracked(&root);
        for tool in [seed, driver.as_path()] {
            for args in [
                &["check", "--locked", "--offline"][..],
                &["update", "--offline"],
                &["add", "extra", "--path", "extra", "--offline"],
                &["remove", "units", "--offline"],
            ] {
                let out = run(&root, tool, args);
                assert_eq!(
                    out.status.code(),
                    Some(1),
                    "{tool:?} {value:?} {args:?} {out:?}"
                );
                if tool == seed {
                    assert!(
                        String::from_utf8_lossy(&out.stderr).contains("Xeno.lock"),
                        "{out:?}"
                    );
                } else {
                    assert!(
                        matches!(
                            out.stdout.as_slice(),
                            b"#error project unsupported lock format\n"
                                | b"#error project expected end of line\n"
                        ),
                        "{out:?}"
                    );
                }
                assert_eq!(tracked(&root), original, "{tool:?} {value:?} {args:?}");
            }
        }
    }
}
