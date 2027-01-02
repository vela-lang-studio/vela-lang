use super::{Path, copy_project, fs, run, tools};

#[test]
fn run_reports_the_checked_file_without_changing_the_byte_diagnostic() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let tool = tools(root);
    let name = "路径\\\t test.xeno";
    let source = "fn main()->i64{\r\n\tlet text=\"层🌱\"; return absent;\r\n}";
    fs::write(root.join(name), source).unwrap();
    let pos = source.find("absent").unwrap();
    let out = run(root, &tool, &["run", name]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert_eq!(
        out.stdout,
        format!("\n#error byte {pos} unknown local\n").as_bytes()
    );
    assert!(
        out.stderr
            .starts_with("路径\\x5c\\x09 test.xeno:2:24\n".as_bytes()),
        "{out:?}"
    );
}

#[test]
fn run_locates_the_failed_dependency_before_execution() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let tool = tools(root);
    let app = root.join("app");
    copy_project(Path::new("examples/offline"), &app);
    let lock = fs::read(app.join("Xeno.lock")).unwrap();
    let dependency = "pub fn twice()->i64 {\r\n  return absent;\r\n}";
    fs::write(app.join("scale/src/lib.xeno"), dependency).unwrap();
    let units = fs::read(app.join("vendor/units/1.2.0/src/lib.xeno")).unwrap();
    let pos = units.len() + 1 + dependency.find("absent").unwrap();
    let out = run(
        root,
        &tool,
        &["run", "app/Xeno.toml", "--locked", "--offline"],
    );
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert_eq!(
        out.stdout,
        format!("\n#error byte {pos} unknown local\n").as_bytes()
    );
    assert!(
        out.stderr.starts_with(b"app/scale/src/lib.xeno:2:10\n"),
        "{out:?}"
    );
    assert_eq!(fs::read(app.join("Xeno.lock")).unwrap(), lock);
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
        assert_eq!(out.status.code(), Some(1), "{expr} {out:?}");
        assert_eq!(
            out.stdout,
            format!("🌱\n#error byte {byte} {message}\n").as_bytes(),
            "{expr}"
        );
        assert!(
            out.stderr
                .starts_with(format!("出错.xeno:2:{column}\n").as_bytes()),
            "{expr} {out:?}"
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
        assert_eq!(out.status.code(), Some(1), "{statement} {out:?}");
        assert!(fs::read(root.join(name)).unwrap().is_empty());
        assert_eq!(fs::read(app.join("Xeno.lock")).unwrap(), lock);
        let byte = units.len() + 1 + prefix.len() + column - 1;
        assert_eq!(
            out.stdout,
            format!("\n#error byte {byte} {message}\n").as_bytes(),
            "{statement}"
        );
        assert!(
            out.stderr
                .starts_with(format!("{name}:4:{column}\n").as_bytes()),
            "{statement} {out:?}"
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
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert_eq!(
            out.stdout,
            format!("\n#error byte {byte} {reason}\n").as_bytes()
        );
        assert!(
            out.stderr
                .starts_with(format!("abi.xeno:{at}\n").as_bytes()),
            "{out:?}"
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
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert_eq!(
            out.stdout,
            format!("{output}\n#error byte {at} interpreter {limit} limit exceeded\n").as_bytes()
        );
        assert!(
            out.stderr
                .starts_with(format!("limits.xeno:{location}\n").as_bytes()),
            "{out:?}"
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
