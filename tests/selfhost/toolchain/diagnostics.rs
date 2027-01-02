use super::{Path, copy_project, fs, run, tools};

#[test]
fn tools_report_the_checked_file_without_changing_the_byte_diagnostic() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let tool = tools(root);
    let name = "路径\\\t test.xeno";
    let source = "fn main()->i64{\r\n\tlet text=\"层🌱\"; return absent;\r\n}";
    fs::write(root.join(name), source).unwrap();
    let pos = source.find("absent").unwrap();
    for args in [
        &["run", name][..],
        &["verify", name, "--emit-smt", "query.smt2"],
        &["build", name, "--verified", "-o", "native"],
        &["run", name, "--jit"],
        &["build", name, "--emit", "wasm", "-o", "program.wasm"],
        &["build", name, "--emit", "c", "-o", "program.c"],
        &["build", name, "--release", "-o", "release"],
    ] {
        let out = run(root, &tool, args);
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert_eq!(
            out.stdout,
            format!("\n#error byte {pos} unknown local\n").as_bytes()
        );
        assert!(
            out.stderr
                .starts_with("路径\\x5c\\x09 test.xeno:2:24\n".as_bytes()),
            "{args:?} {out:?}"
        );
        for file in [
            "query.smt2",
            "native",
            "program.wasm",
            "program.c",
            "release",
        ] {
            assert!(!root.join(file).exists());
        }
    }
}

#[test]
fn c_outputs_locate_the_export_and_invalid_encoding_before_running_cc() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let tool = tools(root);
    let name = "demo.xeno";
    let cc = root.join("host cc");
    fs::write(&cc, "#!/bin/sh\n: > launched\nexit 1\n").unwrap();
    fs::set_permissions(&cc, fs::Permissions::from_mode(0o700)).unwrap();
    let program = cc.to_str().unwrap();
    fs::write(root.join("client.c"), "").unwrap();
    for (source, location) in [
        (
            &b"pub extern \"C\" fn demo()->i64{\r\n  return absent;\r\n}"[..],
            "demo.xeno:2:10\n",
        ),
        (b"//\r\n//\xe6\x96", "demo.xeno:byte 8\n"),
    ] {
        fs::write(root.join(name), source).unwrap();
        let expected = run(root, &tool, &["check", name]);
        assert_eq!(expected.status.code(), Some(1), "{expected:?}");
        for tail in [
            &["--emit", "c"][..],
            &["--emit", "freestanding", "--cc", program],
            &[
                "--release",
                "--allow-ffi",
                "--link",
                "client.c",
                "--cc",
                program,
            ],
        ] {
            let mut args = vec!["build", name, "-o", "out"];
            args.extend_from_slice(tail);
            let out = run(root, &tool, &args);
            assert_eq!(out.status.code(), Some(1), "{out:?}");
            assert_eq!(out.stdout, expected.stdout, "{args:?} {out:?}");
            assert!(
                out.stderr.starts_with(location.as_bytes()),
                "{args:?} {out:?}"
            );
            assert!(!root.join("out").exists() && !root.join("launched").exists());
        }
    }
    // Backend checks use a placeholder zero, which is not a source coordinate.
    fs::write(root.join(name), "fn main(){return;}").unwrap();
    for (kind, error) in [
        (
            "freestanding",
            "a freestanding object requires an exported C function",
        ),
        ("certified-obj", "unsupported certified function set"),
    ] {
        let out = run(root, &tool, &["build", name, "--emit", kind, "-o", "out"]);
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert_eq!(out.stdout, format!("\n#error byte 0 {error}\n").as_bytes());
        assert!(!String::from_utf8_lossy(&out.stderr).contains("demo.xeno:"));
        assert!(!root.join("out").exists());
    }
}

#[test]
fn the_locked_dependency_is_named_before_proving_emitting_or_executing() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let tool = tools(root);
    let app = root.join("app");
    copy_project(Path::new("examples/offline"), &app);
    let lock = fs::read(app.join("Xeno.lock")).unwrap();
    fs::write(
        app.join("src/lib.xeno"),
        "pub extern \"C\" fn demo()->i64{return 1;}",
    )
    .unwrap();
    let dependency = "pub fn twice()->i64 {\r\n  return absent;\r\n}";
    fs::write(app.join("scale/src/lib.xeno"), dependency).unwrap();
    let units = fs::read(app.join("vendor/units/1.2.0/src/lib.xeno")).unwrap();
    let pos = units.len() + 1 + dependency.find("absent").unwrap();
    for (verb, tail) in [
        ("run", &[][..]),
        ("build", &["--emit", "wasm", "-o", "app.wasm"]),
        ("build", &["--emit", "c", "-o", "app.c"]),
        ("build", &["--release", "-o", "release"]),
        ("build", &["--lib", "--emit", "freestanding", "-o", "app.o"]),
        ("run", &["--jit"]),
        ("verify", &["--total"]),
        ("build", &["--total", "-o", "native"]),
    ] {
        let mut args = vec![verb, "app/Xeno.toml", "--locked", "--offline"];
        args.extend_from_slice(tail);
        let out = run(root, &tool, &args);
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert_eq!(
            out.stdout,
            format!("\n#error byte {pos} unknown local\n").as_bytes()
        );
        assert!(
            out.stderr.starts_with(b"app/scale/src/lib.xeno:2:10\n"),
            "{args:?} {out:?}"
        );
        assert_eq!(fs::read(app.join("Xeno.lock")).unwrap(), lock);
        for file in ["app.wasm", "app.c", "release", "app.o", "native"] {
            assert!(!root.join(file).exists());
        }
    }
}

#[test]
fn verify_locates_the_same_obligation_after_solver_side_effects() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let tool = tools(root);
    let source = "fn main(){\r\n let xs=vec::new();\r\n let x=vec::get(&xs,0);\r\n return;}";
    fs::write(root.join("wrong.xeno"), source).unwrap();
    let solver = root.join("change-source");
    fs::write(
        &solver,
        format!(
            "#!/bin/sh\nprintf replaced > wrong.xeno\nexec '{}' \"$@\"\n",
            super::executable("z3").display()
        ),
    )
    .unwrap();
    fs::set_permissions(&solver, fs::Permissions::from_mode(0o700)).unwrap();
    let out = run(
        root,
        &tool,
        &[
            "verify",
            "wrong.xeno",
            "--total",
            "--solver",
            solver.to_str().unwrap(),
            "--emit-smt",
            "wrong.smt2",
        ],
    );
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert_eq!(
        out.stdout,
        b"\n#error byte 40 vector index obligation counterexample in main() [index=0, length=0]\n"
    );
    assert_eq!(fs::read(root.join("wrong.xeno")).unwrap(), b"replaced");
    assert!(!root.join("wrong.smt2").exists());
    assert!(out.stderr.starts_with(b"wrong.xeno:3:8\n"), "{out:?}");
}

#[test]
fn verify_and_verified_build_report_the_locked_dependency_at_the_failed_contract() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let tool = tools(root);
    let app = root.join("app");
    copy_project(Path::new("examples/offline"), &app);
    let lock = fs::read(app.join("Xeno.lock")).unwrap();
    let dependency = app.join("scale/src/lib.xeno");
    let source = fs::read_to_string(&dependency)
        .unwrap()
        .replace("== 28", "== 27");
    fs::write(dependency, &source).unwrap();
    let units = fs::read(app.join("vendor/units/1.2.0/src/lib.xeno")).unwrap();
    let pos = units.len() + 1 + source.find("== 27").unwrap();
    let solver = super::executable("z3");
    for args in [
        &["verify", "app/Xeno.toml"][..],
        &["build", "app", "--verified", "-o", "bad"],
        &["build", "app", "--total", "-o", "bad"],
    ] {
        let flags = [
            "--locked",
            "--offline",
            "--solver",
            solver.to_str().unwrap(),
        ];
        let out = run(root, &tool, &[args, &flags].concat());
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert_eq!(
            out.stdout,
            format!("\n#error byte {pos} postcondition obligation counterexample in twice()\n")
                .as_bytes()
        );
        assert!(
            out.stderr.starts_with(b"app/scale/src/lib.xeno:2:20\n"),
            "{out:?}"
        );
        assert_eq!(fs::read(app.join("Xeno.lock")).unwrap(), lock);
        assert!(!root.join("bad").exists());
    }
}

#[test]
fn unknown_identifies_the_first_unresolved_goal_but_a_missing_solver_has_no_source_blame() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let tool = tools(root);
    fs::write(
        root.join("test.xeno"),
        "fn main(){\n    assert true; return;\n}",
    )
    .unwrap();
    let solver = root.join("solver");
    let args = ["verify", "test.xeno", "--solver", solver.to_str().unwrap()];
    let missing = run(root, &tool, &args);
    assert_eq!(missing.status.code(), Some(1), "{missing:?}");
    assert!(!missing.stderr.starts_with(b"test.xeno:"));
    fs::write(&solver, "#!/bin/sh\nprintf 'sat\\nunknown\\n'\n").unwrap();
    fs::set_permissions(&solver, fs::Permissions::from_mode(0o700)).unwrap();
    let out = run(root, &tool, &args);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert_eq!(out.stdout, b"\n#error byte 22 solver returned unknown\n");
    assert!(out.stderr.starts_with(b"test.xeno:2:12\n"), "{out:?}");
}

#[test]
fn both_engines_locate_runtime_faults_in_the_compiled_snapshot_and_preserve_guest_output() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let tool = tools(root);
    let source = "fn main(){\r\n io::println(\"ok\");\r\n assert false;\r\n return;}";
    fs::write(root.join("trap.xeno"), source).unwrap();
    let interpreted = run(root, &tool, &["run", "trap.xeno"]);
    assert_eq!(interpreted.status.code(), Some(1), "{interpreted:?}");
    assert!(
        interpreted.stderr.starts_with(b"trap.xeno:3:9\n"),
        "{interpreted:?}"
    );
    let node = root.join("run-node");
    fs::write(
        &node,
        format!(
            "#!/bin/sh\nprintf replaced > trap.xeno\nexec '{}' \"$@\"\n",
            super::executable("node").display()
        ),
    )
    .unwrap();
    fs::set_permissions(&node, fs::Permissions::from_mode(0o700)).unwrap();
    let out = run(
        root,
        &tool,
        &[
            "run",
            "trap.xeno",
            "--jit",
            "--node",
            node.to_str().unwrap(),
        ],
    );
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let pos = source.find("false").unwrap();
    assert_eq!(
        out.stdout,
        format!("ok\n\n#error byte {pos} assertion failed\n").as_bytes()
    );
    assert_eq!(interpreted.stdout, out.stdout);
    assert_eq!(fs::read(root.join("trap.xeno")).unwrap(), b"replaced");
    assert!(out.stderr.starts_with(b"trap.xeno:3:9\n"), "{out:?}");
}

#[test]
fn runtime_traps_name_the_dependency_and_host_errors_do_not() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let tool = tools(root);
    let app = root.join("app");
    copy_project(Path::new("examples/offline"), &app);
    let lock = fs::read(app.join("Xeno.lock")).unwrap();
    let body = "pub fn twice()->i64 {\r\n   assert false;\r\n   return 28;\r\n}";
    fs::write(app.join("scale/src/lib.xeno"), body).unwrap();
    let units = fs::read(app.join("vendor/units/1.2.0/src/lib.xeno")).unwrap();
    let pos = units.len() + 1 + body.find("false").unwrap();
    let invoke = |node: &Path| {
        run(
            root,
            &tool,
            &[
                "run",
                "app",
                "--locked",
                "--jit",
                "--node",
                node.to_str().unwrap(),
            ],
        )
    };
    let out = invoke(&super::executable("node"));
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert_eq!(
        out.stdout,
        format!("\n#error byte {pos} assertion failed\n").as_bytes()
    );
    assert!(
        out.stderr.starts_with(b"app/scale/src/lib.xeno:2:11\n"),
        "{out:?}"
    );
    let interpreted = run(root, &tool, &["run", "app", "--locked"]);
    assert_eq!(interpreted.status.code(), Some(1), "{interpreted:?}");
    assert_eq!(interpreted.stdout, out.stdout);
    assert!(
        interpreted
            .stderr
            .starts_with(b"app/scale/src/lib.xeno:2:11\n"),
        "{interpreted:?}"
    );
    let missing = invoke(&root.join("no-node"));
    assert_eq!(missing.status.code(), Some(1), "{missing:?}");
    assert!(missing.stdout.starts_with(b"#error JIT "), "{missing:?}");
    assert!(!String::from_utf8_lossy(&missing.stderr).contains(".xeno:"));
    assert_eq!(fs::read(app.join("Xeno.lock")).unwrap(), lock);
}

fn interpreter_fault(out: std::process::Output, at: &str, stdout: &str) {
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert_eq!(out.stdout, stdout.as_bytes(), "{out:?}");
    assert!(
        out.stderr.starts_with(format!("{at}\n").as_bytes()),
        "{out:?}"
    );
}

#[test]
fn interpreter_reports_the_exact_arithmetic_operator_after_guest_output() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let tool = tools(root);
    for (expr, byte, column, message) in [
        ("1 / 0", 43, 28, "division by zero"),
        ("u64(1) % u64(0)", 48, 33, "division by zero"),
        ("u64(0) - u64(1)", 48, 33, "integer overflow"),
        ("i8(127) + i8(1)", 49, 34, "integer overflow"),
        ("u8(256)", 41, 26, "integer overflow"),
        ("1 << 64", 43, 28, "shift count out of range"),
    ] {
        let source =
            format!("fn main() {{\r\n io::print(\"🌱\"); let x = {expr};\r\n return;\r\n}}");
        fs::write(root.join("出错.xeno"), source).unwrap();
        let out = run(root, &tool, &["run", "出错.xeno"]);
        interpreter_fault(
            out,
            &format!("出错.xeno:2:{column}"),
            &format!("🌱\n#error byte {byte} {message}\n"),
        );
    }
}

#[test]
fn interpreter_bounds_checks_keep_the_locked_snapshot_after_the_program_replaces_a_dependency() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let tool = tools(root);
    let app = root.join("app");
    copy_project(Path::new("examples/offline"), &app);
    let lock = fs::read(app.join("Xeno.lock")).unwrap();
    fs::write(
        app.join("src/main.xeno"),
        "fn main()->i64 {
            let path=env::arg(0);
            let empty=vec::new(u8);
            assert fs::publish(&path,&empty,false);
            return scale::twice();
        }",
    )
    .unwrap();
    let name = "app/scale/src/lib.xeno";
    let units = fs::read(app.join("vendor/units/1.2.0/src/lib.xeno")).unwrap();
    let prefix = "fn len(a:&[i64])->i64{return a.len();}\r\npub fn twice()->i64 {\r\n let mut v=vec::new(); let mut a=[42];\r\n";
    for (statement, column, message) in [
        ("let x=vec::get(&v,0);", 9, "vector index out of bounds"),
        ("let x=vec::pop(&mut v);", 9, "cannot pop an empty vector"),
        ("vec::set(&mut v,0,1);", 3, "vector index out of bounds"),
        ("let x=text::byte(\"\",0);", 9, "text index out of bounds"),
        ("io::write(256);", 3, "byte out of range"),
        ("let x=env::arg(1);", 9, "argument index out of bounds"),
        ("let x=a[1];", 10, "array index out of bounds"),
        ("a[1]=42;", 4, "array index out of bounds"),
        ("let x=len(&a[..2]);", 15, "slice out of bounds"),
        ("let x=len(&v[..1]);", 15, "slice out of bounds"),
    ] {
        let source = format!("{prefix}  {statement}\r\n return 28;\r\n}}");
        fs::write(root.join(name), source).unwrap();
        let out = run(
            root,
            &tool,
            &["run", "app/Xeno.toml", "--locked", "--offline", "--", name],
        );
        assert!(fs::read(root.join(name)).unwrap().is_empty());
        assert_eq!(fs::read(app.join("Xeno.lock")).unwrap(), lock);
        let byte = units.len() + 1 + prefix.len() + column - 1;
        interpreter_fault(
            out,
            &format!("{name}:4:{column}"),
            &format!("\n#error byte {byte} {message}\n"),
        );
    }
}

#[test]
fn interpreter_identifies_the_unsupported_import_or_missing_entry_in_an_abi_declaration() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let tool = tools(root);
    for (source, byte, at, reason) in [
        (
            "extern \"C\" fn test(n:i64)->i64;\nfn main()->i64 {return 42;}",
            14,
            "1:15",
            "interpreter cannot execute programs with C imports",
        ),
        (
            "pub extern \"C\" fn f()->i64{return 1;}",
            0,
            "1:1",
            "missing main function",
        ),
    ] {
        fs::write(root.join("abi.xeno"), source).unwrap();
        let out = run(root, &tool, &["run", "abi.xeno"]);
        interpreter_fault(
            out,
            &format!("abi.xeno:{at}"),
            &format!("\n#error byte {byte} {reason}\n"),
        );
    }
}

#[test]
fn interpreter_limits_identify_the_rejected_instruction_or_call_site() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let tool = tools(root);
    let check = |source: &str, at: usize, location: &str, output: &str, limit: &str| {
        fs::write(root.join("limits.xeno"), source).unwrap();
        let out = run(root, &tool, &["run", "limits.xeno"]);
        interpreter_fault(
            out,
            &format!("limits.xeno:{location}"),
            &format!("{output}\n#error byte {at} interpreter {limit} limit exceeded\n"),
        );
    };
    for (count, limit) in [(0, "stack"), (800, "memory")] {
        let mut source = String::from("fn again()->i64 {");
        for i in 0..count {
            source.push_str(&format!("let x{i}={i};"));
        }
        source.push_str("\n return again();}\nfn main()->i64{return again();}");
        check(&source, source.find("again();").unwrap(), "2:9", "", limit);
    }
    let exhausted = "fn main(){let mut i=0;while i<111109{i=i+1;}
        io::write(65);io::write(66);io::write(67);io::write(68);io::write(69);io::write(70);
        io::write(71);return;}";
    check(
        exhausted,
        exhausted.rfind("io::write").unwrap(),
        "3:9",
        "ABCDEF",
        "instruction",
    );
}

#[test]
fn verification_and_wasm_use_the_selected_library_and_keep_encoding_errors_byte_precise() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let tool = tools(root);
    let app = root.join("app");
    copy_project(Path::new("examples/offline"), &app);
    fs::write(app.join("src/lib.xeno"), "pub fn demo() -> i64 {return 1 }").unwrap();
    fs::write(root.join("end.xeno"), b"//\r\n//\xe6\x96").unwrap();
    for (file, flags, prefix) in [
        ("app", &["--lib", "--locked"][..], "app/src/lib.xeno:1:32\n"),
        ("end.xeno", &[][..], "end.xeno:byte 8\n"),
    ] {
        let call = |verb, extra: &[&str]| {
            let mut args = vec![verb, file];
            args.extend_from_slice(flags);
            args.extend_from_slice(extra);
            run(root, &tool, &args)
        };
        let expected = call("check", &[]);
        assert_eq!(expected.status.code(), Some(1), "{expected:?}");
        for out in [
            call("verify", &["--emit-smt", "query.smt2"]),
            call("build", &["--emit", "wasm", "-o", "out.wasm"]),
        ] {
            assert_eq!(out.status.code(), Some(1), "{out:?}");
            assert_eq!(out.stdout, expected.stdout);
            assert!(out.stderr.starts_with(prefix.as_bytes()), "{out:?}");
        }
        assert!(!root.join("query.smt2").exists() && !root.join("out.wasm").exists());
    }
}

#[test]
fn certificate_frontends_use_the_checked_source_after_validating_their_inputs() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let tool = tools(root);
    let name = "export.xeno";
    let source = "pub extern \"C\" fn demo()->i64{\r\n  return absent;\r\n}";
    fs::write(root.join(name), source).unwrap();
    fs::write(root.join("given.o"), []).unwrap();
    fs::write(root.join("hand.lean"), []).unwrap();
    for args in [
        &["build", name, "--emit", "certified-obj", "-o", "new.o"][..],
        &["verify", name, "--object", "given.o"],
        &[
            "verify",
            name,
            "--object",
            "given.o",
            "--proof",
            "hand.lean",
        ],
    ] {
        let mut command = args.to_vec();
        command.extend_from_slice(&["--emit-lean", "term.lean"]);
        let out = run(root, &tool, &command);
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert_eq!(out.stdout, b"\n#error byte 41 unknown local\n");
        assert!(
            out.stderr.starts_with(b"export.xeno:2:10\n"),
            "{args:?} {out:?}"
        );
        assert!(!root.join("new.o").exists() && !root.join("term.lean").exists());
    }
    let missing = run(root, &tool, &["verify", name, "--object", "missing.o"]);
    assert_eq!(missing.status.code(), Some(1), "{missing:?}");
    assert_eq!(
        missing.stdout,
        b"#error project cannot read certificate input\n"
    );
    assert!(!String::from_utf8_lossy(&missing.stderr).contains("export.xeno:"));
}

#[test]
fn automatic_certificates_replay_the_same_queries_and_locate_the_original_snapshot() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let tool = tools(root);
    let solver = root.join("change-source");
    fs::write(
        &solver,
        format!(
            "#!/bin/sh\nprintf replaced > export.xeno\n\
             test ! -e replay || exit 1\n\
             if test -e first; then query=replay; else query=first; fi\n\
             /usr/bin/tee \"$query\" | '{}' \"$@\"\n",
            super::executable("z3").display()
        ),
    )
    .unwrap();
    fs::set_permissions(&solver, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(root.join("given.o"), []).unwrap();
    let check = |args: &[&str]| {
        let source = "pub extern \"C\" fn successor(x: i64) -> i64\n    ensures result > x;\n{\n    return x + 1;\n}\n";
        fs::write(root.join("export.xeno"), source).unwrap();
        let mut command = args.to_vec();
        command.extend_from_slice(&["--solver", solver.to_str().unwrap()]);
        let out = run(root, &tool, &command);
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert_eq!(out.stdout, b"\n#error byte 82 integer overflow obligation counterexample in successor(x=9223372036854775807)\n");
        assert!(
            out.stderr.starts_with(b"export.xeno:4:14\n"),
            "{args:?} {out:?}"
        );
        assert_eq!(fs::read(root.join("export.xeno")).unwrap(), b"replaced");
        assert!(!root.join("new.o").exists());
        ["first", "replay"].map(|name| {
            let path = root.join(name);
            let query = fs::read(&path).unwrap();
            fs::remove_file(path).unwrap();
            query
        })
    };
    let expected = check(&["verify", "export.xeno", "--total"]);
    assert_eq!(
        check(&[
            "build",
            "export.xeno",
            "--emit",
            "certified-obj",
            "-o",
            "new.o"
        ]),
        expected
    );
    assert_eq!(
        check(&["verify", "export.xeno", "--object", "given.o"]),
        expected
    );
}
