use super::{Command, Path, PathBuf, Stdio, Write, executable, fs, run, success, tools};

fn suite(root: &Path) -> (PathBuf, PathBuf) {
    let compiler = tools(root);
    success(run(root, &compiler, &["init", "--lib", "calc"]));
    let tests = root.join("calc/tests");
    fs::create_dir(&tests).unwrap();
    fs::write(
        root.join("calc/src/main.xeno"),
        "fn main(){assert false;return;}",
    )
    .unwrap();
    (compiler, tests)
}

#[test]
fn all_test_engines_use_the_same_sorted_snapshot_without_application_args_or_stdin() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let (compiler, tests) = suite(dir);
    let old = fs::read(dir.join("calc/Xeno.lock")).unwrap();
    fs::write(
        tests.join("z.xeno"),
        "fn main()->i64 {assert io::read()==-1;return calc::answer();}",
    )
    .unwrap();
    fs::write(
        tests.join("a.xeno"),
        "fn main(){io::write(0);io::write(255);return;}",
    )
    .unwrap();
    fs::write(tests.join("ignore.txt"), "not a program").unwrap();
    let node = executable("node");
    for mode in [
        &[][..],
        &["--native"],
        &["--jit", "--node", node.to_str().unwrap()],
    ] {
        let mut child = Command::new(&compiler)
            .current_dir(dir)
            .env_clear()
            .env("PATH", "/nonexistent")
            .args(["test", "calc/Xeno.toml", "--locked", "--offline"])
            .args(mode)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(b"not for tests")
            .unwrap();
        let out = child.wait_with_output().unwrap();
        let report = String::from_utf8_lossy(&out.stderr);
        assert!(
            report.contains("testing with calc/src/lib.xeno"),
            "{report}"
        );
        let first = report.find("ok calc/tests/a.xeno").unwrap();
        let second = report.find("ok calc/tests/z.xeno").unwrap();
        assert!(first < second && report.ends_with("2 passed\n"), "{report}");
        assert_eq!(success(out), b"\0\xff42\n", "{mode:?}");
        assert_eq!(fs::read(dir.join("calc/Xeno.lock")).unwrap(), old);
        assert_eq!(fs::read_dir(&tests).unwrap().count(), 3);
        assert!(!dir.join("calc/.xeno").exists());
    }
    fs::write(
        tests.join("z.xeno"),
        "fn main()->i64 {assert env::count()==0;return 42;}",
    )
    .unwrap();
    for mode in [&[][..], &["--native"]] {
        assert_eq!(
            success(run(
                &dir.join("calc"),
                &compiler,
                &[&["test"][..], mode].concat()
            )),
            b"\0\xff42\n"
        );
    }
}

#[test]
fn no_test_starts_before_all_entries_pass_backend_checks_and_requested_proofs() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let (compiler, tests) = suite(dir);
    let node = executable("node");
    let solver = executable("z3");
    let first = tests.join("aa.xeno");
    let last = tests.join("zz.xeno");
    assert!(!run(dir, &compiler, &["test", "calc"]).status.success());
    for mode in [
        &[][..],
        &["--native"],
        &["--jit", "--node", node.to_str().unwrap()],
    ] {
        let base = [&["test", "calc", "--locked"][..], mode].concat();
        fs::write(&first, "fn main(){io::println(\"already ran\");return;}").unwrap();
        for bad in [
            "fn main()->bool {return true;}",
            "fn helper(){return;}",
            "fn main(){let b=true+2;return;}",
        ] {
            fs::write(&last, bad).unwrap();
            let out = run(dir, &compiler, &base);
            assert!(!out.status.success(), "{mode:?} {bad}");
            assert!(
                !String::from_utf8_lossy(&out.stdout).contains("already ran"),
                "{mode:?}"
            );
        }
        fs::write(
            &first,
            "fn main()->i64 ensures result == 98765; {return 98765;}",
        )
        .unwrap();
        fs::write(&last, "fn main()->i64 ensures result == 8; {return 9;}").unwrap();
        for flag in ["--verified", "--total"] {
            let args = [
                base.as_slice(),
                &[flag, "--solver", solver.to_str().unwrap()],
            ]
            .concat();
            let out = run(dir, &compiler, &args);
            let log = String::from_utf8_lossy(&out.stdout);
            assert!(
                !out.status.success() && log.contains("counterexample") && !log.contains("98765"),
                "{mode:?} {log}"
            );
            fs::write(&last, "fn main()->i64 ensures result==9; {return 9;}").unwrap();
            let good = run(dir, &compiler, &args);
            let log = String::from_utf8_lossy(&good.stderr);
            assert_eq!(log.matches("obligations").count(), 2, "{log}");
            assert_eq!(
                log.matches("total correctness").count(),
                if flag == "--total" { 2 } else { 0 },
                "{log}"
            );
            assert_eq!(success(good), b"98765\n9\n");
            fs::write(&last, "fn main()->i64 ensures result == 8; {return 9;}").unwrap();
        }
    }
    for args in [
        &["test", "calc", "--jit", "--native"][..],
        &["test", "calc", "--native", "--native"],
        &["run", "calc", "--native"],
        &["test", "calc", "--lib"],
        &["test", "calc", "--allow-ffi"],
        &["test", "calc", "--jit", "--node", "missing"],
        &["test", "calc", "-o", "bad"],
        &["test", "calc", "--solver", "/bin/true"],
        &["test", "calc", "--", "x"],
        &["test", "calc/src/lib.xeno"],
        &["test", "calc", "--emit", "wasm"],
        &["test", "calc", "--emit-smt", "bad"],
    ] {
        assert!(!run(dir, &compiler, args).status.success(), "{args:?}");
        assert!(!dir.join("bad").exists());
    }
}

#[test]
fn one_failed_test_never_counts_as_success_and_never_starts_the_following_program() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let (compiler, tests) = suite(dir);
    let node = executable("node");
    fs::write(tests.join("a.xeno"), "fn main(){io::write(65);return;}").unwrap();
    fs::write(
        tests.join("b.xeno"),
        "fn main(){io::write(66);assert false;return;}",
    )
    .unwrap();
    fs::write(
        tests.join("c.xeno"),
        "fn main(){io::println(\"not reached\");return;}",
    )
    .unwrap();
    for mode in [
        &[][..],
        &["--native"],
        &["--jit", "--node", node.to_str().unwrap()],
    ] {
        let args = [&["test", "calc", "--locked"][..], mode].concat();
        let out = run(dir, &compiler, &args);
        let log = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{mode:?}");
        assert!(
            out.stdout.starts_with(b"AB")
                && !String::from_utf8_lossy(&out.stdout).contains("not reached"),
            "{mode:?}: {out:?}"
        );
        assert!(
            log.contains("ok calc/tests/a.xeno") && log.contains("running calc/tests/b.xeno"),
            "{mode:?}: {log}"
        );
        assert!(
            !log.contains("ok calc/tests/b.xeno")
                && !log.contains("running calc/tests/c.xeno")
                && !log.contains(" passed"),
            "{log}"
        );
    }
}
