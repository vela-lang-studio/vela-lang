use super::{Command, Path, executable, fs, run, success, tools};
use sha2::{Digest, Sha256};
use std::os::unix::fs::PermissionsExt;

fn inputs(dir: &Path) {
    for extension in ["xeno", "lean"] {
        let name = format!("successor.{extension}");
        fs::copy(Path::new("proof/examples").join(&name), dir.join(name)).unwrap();
    }
}

#[test]
fn issued_object_and_independent_lean_file_match_the_seed_and_can_be_rechecked() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let compiler = tools(dir);
    inputs(dir);
    let lean = executable("lean");
    let solver = executable("z3");
    let hand = ["--proof", "successor.lean"];
    let automatic = ["--solver", solver.to_str().unwrap()];
    let base = ["build", "successor.xeno", "--emit", "certified-obj"];
    let seed = env!("CARGO_BIN_EXE_xeno");
    success(
        Command::new(seed)
            .current_dir(dir)
            .args(base)
            .args(hand)
            .args(["--emit-lean", "seed.lean", "-o", "seed.o"])
            .output()
            .unwrap(),
    );
    let cert = ["--lean", lean.to_str().unwrap()];
    let args = [
        base.as_slice(),
        &hand,
        &cert,
        &["--emit-lean", "hand.lean", "-o", "issued.o"],
    ]
    .concat();
    let report = success(run(dir, &compiler, &args));
    assert!(String::from_utf8_lossy(&report).contains("checked Lean axiom reports for 1 theorem"));
    assert_eq!(
        fs::read(dir.join("issued.o")).unwrap(),
        fs::read(dir.join("seed.o")).unwrap()
    );
    assert!(fs::read(dir.join("hand.lean")).unwrap() == fs::read(dir.join("seed.lean")).unwrap());

    let verify = ["verify", "successor.xeno", "--object", "seed.o"];
    let args = [
        verify.as_slice(),
        &automatic,
        &cert,
        &["--emit-lean", "auto.lean"],
    ]
    .concat();
    let report = success(run(dir, &compiler, &args));
    let report = String::from_utf8_lossy(&report);
    assert!(
        report.contains("checked Lean axiom reports") && report.contains("total"),
        "{report}"
    );
    let theorem = fs::read_to_string(dir.join("auto.lean")).unwrap();
    assert!(theorem.contains("Preserves"));
    assert_ne!(theorem, fs::read_to_string(dir.join("hand.lean")).unwrap());

    success(
        Command::new("cc")
            .current_dir(dir)
            .args(["-shared", "issued.o", "-o", "libinc.so"])
            .output()
            .unwrap(),
    );
    let linked = [
        verify.as_slice(),
        &hand,
        &cert,
        &["--linked", "libinc.so", "--emit-lean", "linked.lean"],
    ]
    .concat();
    let report = success(run(dir, &compiler, &linked));
    assert!(String::from_utf8_lossy(&report).contains("matched 121 linked function bytes"));
    let mut image = fs::read(dir.join("libinc.so")).unwrap();
    let digest = format!("linked image sha256 {:x}", Sha256::digest(&image));
    assert!(
        String::from_utf8_lossy(&report)
            .lines()
            .any(|line| line == digest)
    );
    assert!(fs::read(dir.join("hand.lean")).unwrap() == fs::read(dir.join("linked.lean")).unwrap());

    let mut changed = fs::read(dir.join("issued.o")).unwrap();
    let code = &changed[64..64 + 121];
    let pos = image.windows(code.len()).position(|b| b == code).unwrap();
    image[pos] ^= 1;
    image.extend_from_slice(code);
    fs::write(dir.join("bad.so"), image).unwrap();
    let args = [
        verify.as_slice(),
        &hand,
        &[
            "--linked",
            "bad.so",
            "--lean",
            "/bin/false",
            "--emit-lean",
            "bad.lean",
        ],
    ]
    .concat();
    let result = run(dir, &compiler, &args);
    let failure = String::from_utf8_lossy(&result.stdout);
    assert!(
        !result.status.success()
            && failure.contains("function bytes differ")
            && !failure.contains("matched "),
        "{result:?}"
    );
    assert!(!dir.join("bad.lean").exists());
    changed[64] ^= 1;
    fs::write(dir.join("tampered.o"), changed).unwrap();
    let args = [
        &[
            "verify",
            "successor.xeno",
            "--object",
            "tampered.o",
            "--emit-lean",
            "bad.lean",
        ][..],
        &hand,
        &cert,
    ]
    .concat();
    assert!(!run(dir, &compiler, &args).status.success());
    fs::write(dir.join("invalid.lean"), "by sorry\n").unwrap();
    let args = [
        base.as_slice(),
        &cert,
        &[
            "--proof",
            "invalid.lean",
            "--emit-lean",
            "bad.lean",
            "-o",
            "bad.o",
        ],
    ]
    .concat();
    assert!(!run(dir, &compiler, &args).status.success());
    assert!(!dir.join("bad.o").exists() && !dir.join("bad.lean").exists());
}

#[test]
fn failed_or_contaminated_proof_processes_never_publish_an_object_or_a_theorem() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let compiler = tools(dir);
    inputs(dir);
    let base = [
        "build",
        "successor.xeno",
        "--emit",
        "certified-obj",
        "-o",
        "bad.o",
        "--emit-lean",
        "bad.lean",
    ];
    let tool = dir.join("proof checker");
    let checker = tool.to_str().unwrap();
    let good = "echo \"'Xeno.object_correct' does not depend on any axioms\"";
    for body in [
        "exit 0",
        "exit 124",
        "echo \"'Xeno.object_correct' depends on axioms: [sorryAx]\"",
        &format!("{good}\nexit 1"),
        &format!("{good}\necho warning >&2"),
        &format!("{good}\necho extra"),
    ] {
        fs::write(&tool, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&tool, fs::Permissions::from_mode(0o700)).unwrap();
        let args = [
            base.as_slice(),
            &["--lean", checker, "--proof", "successor.lean"],
        ]
        .concat();
        let output = run(dir, &compiler, &args);
        assert!(!output.status.success(), "{body}");
        assert!(
            String::from_utf8_lossy(&output.stdout).contains("Lean"),
            "{body}: {:?}",
            output.stdout
        );
        assert!(!dir.join("bad.o").exists() && !dir.join("bad.lean").exists());
    }
    fs::write(&tool, format!("#!/bin/sh\n{good}\n")).unwrap();
    let args = [
        base.as_slice(),
        &["--lean", checker, "--solver", "/bin/false"],
    ]
    .concat();
    let output = run(dir, &compiler, &args);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("solver"));
    assert!(!dir.join("bad.o").exists() && !dir.join("bad.lean").exists());
}

#[test]
fn validation_preserves_existing_outputs_and_rejects_mixed_proof_modes_before_loading_projects() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let compiler = tools(dir);
    inputs(dir);
    let checker = dir.join("known-report");
    fs::write(
        &checker,
        "#!/bin/sh\necho \"'Xeno.object_correct' does not depend on any axioms\"\n",
    )
    .unwrap();
    fs::set_permissions(&checker, fs::Permissions::from_mode(0o700)).unwrap();
    let cert = [
        "--proof",
        "successor.lean",
        "--lean",
        checker.to_str().unwrap(),
    ];
    let build = [
        "build",
        "successor.xeno",
        "--emit",
        "certified-obj",
        "-o",
        "old.o",
    ];
    fs::write(dir.join("old.o"), b"previous").unwrap();
    assert!(
        !run(
            dir,
            &compiler,
            &[&build[..], &cert, &["--emit-lean", "unused.lean"]].concat()
        )
        .status
        .success()
    );
    assert_eq!(fs::read(dir.join("old.o")).unwrap(), b"previous");
    assert!(!dir.join("unused.lean").exists());
    fs::remove_file(dir.join("old.o")).unwrap();
    std::os::unix::fs::symlink("absent", dir.join("dangling.o")).unwrap();
    for path in ["missing/a.o", "dangling.o", "tools", "./.."] {
        let args = [&build[..5], &[path], &cert, &["--emit-lean", "unused.lean"]].concat();
        assert!(!run(dir, &compiler, &args).status.success(), "{path}");
        assert!(!dir.join("unused.lean").exists(), "{path}");
    }
    let original = fs::read(dir.join("successor.lean")).unwrap();
    for flags in [
        &["--emit-lean", "successor.lean"][..],
        &["--emit-lean", "main.xeno"],
        &["--solver", "/bin/true"],
        &["--proof", "successor.lean"],
        &["--object", "object.o"],
        &["--linked", "app"],
        &["--lib"],
        &["--total"],
        &["--verified"],
        &["--allow-ffi"],
        &["--link", "a.o"],
        &["--emit-smt", "m.smt2"],
        &["--lean", "lean"],
    ] {
        assert!(
            !run(dir, &compiler, &[&build[..], &cert, flags].concat())
                .status
                .success(),
            "{flags:?}"
        );
        assert!(!dir.join("old.o").exists(), "{flags:?}");
    }
    assert_eq!(fs::read(dir.join("successor.lean")).unwrap(), original);
    for flags in [
        &["build", "tools", "--emit", "certified-obj", "-o", "old.o"][..],
        &["verify", "tools/Xeno.toml", "--object", "missing.o"],
        &["verify", "successor.xeno"],
        &["build", "successor.xeno", "-o", "old.o"],
        &["run", "successor.xeno"],
        &["check", "successor.xeno"],
    ] {
        fs::remove_file(dir.join("tools/Xeno.lock")).ok();
        assert!(
            !run(dir, &compiler, &[flags, &cert].concat())
                .status
                .success(),
            "{flags:?}"
        );
        assert!(
            !dir.join("tools/Xeno.lock").exists() && !dir.join("old.o").exists(),
            "{flags:?}"
        );
    }
}

#[test]
fn the_first_failed_obligation_reports_arguments_and_inconsistent_replay_fails_closed() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let compiler = tools(dir);
    let solver = executable("z3");
    fs::write(
        dir.join("bad.xeno"),
        "fn main(){return;}\nfn successor(x:i64)->i64 ensures result>x; {return x+1;}",
    )
    .unwrap();
    let check = |program: &Path| {
        let output = run(
            dir,
            &compiler,
            &[
                "build",
                "bad.xeno",
                "--total",
                "--solver",
                program.to_str().unwrap(),
                "-o",
                "bad",
            ],
        );
        assert!(!output.status.success() && !dir.join("bad").exists());
        String::from_utf8(output.stdout).unwrap()
    };
    let report = check(&solver);
    assert!(
        report.contains("counterexample in successor(x=9223372036854775807)"),
        "{report}"
    );
    let script = dir.join("solver");
    for fail in ["exit 1", "echo warning >&2", "echo unsat"] {
        fs::write(
            &script,
            format!(
                "#!/bin/sh\nif test ! -e again; then\n : >again\n exec {} \"$@\"\nfi\n{fail}\n",
                solver.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(!check(&script).contains("counterexample in successor("));
        fs::remove_file(dir.join("again")).unwrap();
    }
}

#[test]
fn verification_summaries_name_the_selected_project_entry_for_both_commands() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let compiler = tools(dir);
    let z3 = executable("z3");
    success(run(dir, &compiler, &["init", "--lib", "both"]));
    let app = dir.join("both/src/main.xeno");
    for (add_app, explicit_lib, expected) in [
        (false, false, "lib.xeno"),
        (true, false, "main.xeno"),
        (true, true, "lib.xeno"),
    ] {
        if add_app {
            fs::write(&app, "fn main()->i64 ensures result==42; {return 42;}").unwrap();
        }
        for mode in ["verify", "--verified", "--total"] {
            let mut args = if mode == "verify" {
                vec!["verify", "both"]
            } else {
                vec![
                    "build",
                    "both/Xeno.toml",
                    mode,
                    "--emit",
                    "wasm",
                    "-o",
                    "out.wasm",
                ]
            };
            if explicit_lib {
                args.push("--lib");
            }
            args.extend(["--locked", "--solver", z3.to_str().unwrap()]);
            let report = success(run(dir, &compiler, &args));
            let report = String::from_utf8(report).unwrap();
            assert!(
                report
                    .trim_end()
                    .ends_with(&format!("from both/src/{expected}")),
                "{args:?}: {report}"
            );
            if mode != "verify" {
                fs::remove_file(dir.join("out.wasm")).unwrap();
            }
        }
    }
}

#[test]
fn assembled_verification_packages_and_c_need_only_the_declared_byte_channels() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let compiler = tools(dir);
    let source = dir.join("stream.xeno");
    success(run(
        Path::new(env!("CARGO_MANIFEST_DIR")),
        &compiler,
        &["pack", "--c", "-o", source.to_str().unwrap()],
    ));
    for (package, input, channels) in [
        (
            "verify",
            &["tools/verify", "--lib"][..],
            "read write write_err",
        ),
        (
            "certificate",
            &["tools/certificate", "--lib"],
            "read write write_err",
        ),
        ("c", &["tools/c", "--lib"], "read write write_err"),
        ("stream", &["stream.xeno"], "read write"),
    ] {
        for (name, builder) in [
            ("seed", Path::new(env!("CARGO_BIN_EXE_xeno"))),
            ("stage", compiler.as_path()),
        ] {
            let output = format!("{name}.{package}.wasm");
            let mut command = vec!["build"];
            command.extend_from_slice(input);
            command.extend_from_slice(&["--emit", "wasm", "-o", &output]);
            success(run(dir, builder, &command));
            success(
                Command::new("node")
                    .current_dir(dir)
                    .args([
                        "-e",
                        r#"const code = new WebAssembly.Module(require("node:fs").readFileSync(process.argv[1]));
                           const expected = process.argv[2].split(" ").map(name => ({module:"xeno", name, kind:"function"}));
                           require("node:assert/strict").deepEqual(WebAssembly.Module.imports(code), expected);"#,
                        &output,
                        channels,
                    ])
                    .output()
                    .unwrap(),
            );
        }
    }
}
