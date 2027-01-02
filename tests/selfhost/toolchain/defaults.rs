use super::{Command, Path, copy_project, executable, fs, run, success, tools};
use std::os::unix::fs::{PermissionsExt, symlink};

#[test]
fn driver_and_full_toolchain_replace_only_completed_default_outputs() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let compiler = tools(dir);
    let full = compiler.as_path();
    let minimal = dir.join("stage2");
    fs::create_dir(dir.join("code")).unwrap();
    let file = dir.join("code/case.one.xeno");
    let out = dir.join(".xeno/case.one");
    fs::write(&file, "fn main()->i64{return 3;}").unwrap();
    for (i, driver) in [minimal.as_path(), full].into_iter().enumerate() {
        let command = ["build", "code/case.one.xeno"];
        let n = 42 + i;
        fs::write(&file, format!("fn main()->i64{{return {n};}}")).unwrap();
        success(run(dir, driver, &["check", "code/case.one.xeno"]));
        if i == 0 {
            assert!(!out.exists());
        }
        let built = run(dir, driver, &command);
        assert!(
            String::from_utf8_lossy(&built.stderr).contains(".xeno/case.one"),
            "{built:?}"
        );
        success(built);
        assert_eq!(success(run(dir, &out, &[])), format!("{n}\n").as_bytes());
        let before = fs::read(&out).unwrap();
        fs::write(&file, "fn main()->i64{return false;}").unwrap();
        assert!(!run(dir, driver, &command).status.success());
        assert_eq!(fs::read(&out).unwrap(), before);
        fs::write(&file, "fn main()->i64{return 0;}").unwrap();
        assert!(
            !run(
                dir,
                driver,
                &[&command[..], &["-o", ".xeno/case.one"]].concat()
            )
            .status
            .success()
        );
        assert_eq!(fs::read(&out).unwrap(), before);
    }
    fs::write(&file, "fn main()->i64 ensures result==0;{return 1;}").unwrap();
    let solver = executable("z3");
    let bad = run(
        dir,
        full,
        &[
            "build",
            "code/case.one.xeno",
            "--total",
            "--solver",
            solver.to_str().unwrap(),
        ],
    );
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stdout).contains("counterexample"));
    assert_eq!(success(run(dir, &out, &[])), b"43\n");
    fs::remove_file(&out).unwrap();
    symlink(&file, &out).unwrap();
    assert!(
        !run(dir, full, &["build", "code/case.one.xeno"])
            .status
            .success()
    );
    assert!(out.is_symlink());
    fs::remove_file(&out).unwrap();
    fs::hard_link(&file, &out).unwrap();
    assert!(
        !run(dir, full, &["build", "code/case.one.xeno"])
            .status
            .success()
    );
    assert!(fs::read_to_string(&file).unwrap().contains("ensures"));
    fs::remove_file(&out).unwrap();
    fs::remove_dir(dir.join(".xeno")).unwrap();
    symlink("code", dir.join(".xeno")).unwrap();
    assert!(
        !run(dir, full, &["build", "code/case.one.xeno"])
            .status
            .success()
    );
    assert!(!dir.join("code/case.one").exists());
}

#[test]
fn default_names_drive_shared_library_identity_and_relocatable_search_paths() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let compiler = tools(dir);
    let parent = dir.join("layout");
    fs::create_dir(&parent).unwrap();
    success(run(
        &parent,
        &compiler,
        &["init", "--lib", "mathdir", "--name", "arith"],
    ));
    let project = parent.join("mathdir");
    fs::copy("examples/ffi/math.xeno", project.join("src/lib.xeno")).unwrap();
    fs::write(project.join("src/main.xeno"), "fn main()->i64{return 12;}").unwrap();
    for (format, name) in [
        ("shared", "libarith.so"),
        ("static", "libarith.a"),
        ("obj", "arith.o"),
        ("header", "arith.xeno.h"),
        ("c", "arith.c"),
        ("freestanding", "arith.bare.o"),
    ] {
        let args = [
            "build",
            "mathdir/Xeno.toml",
            "--locked",
            "--lib",
            "--emit",
            format,
        ];
        success(run(&parent, &compiler, &args));
        let file = project.join(".xeno").join(name);
        let metadata = file.metadata().unwrap();
        assert_eq!(metadata.permissions().mode() & 0o111, 0);
        let before = fs::read(&file).unwrap();
        success(run(&parent, &compiler, &args));
        assert!(fs::read(&file).unwrap() == before);
    }
    fn dynamic(path: &Path) -> String {
        String::from_utf8(success(
            Command::new("readelf")
                .args(["-dW"])
                .arg(path)
                .output()
                .unwrap(),
        ))
        .unwrap()
    }
    assert!(dynamic(&project.join(".xeno/libarith.so")).contains("(SONAME)"));
    copy_project(Path::new("examples/offline"), &parent.join("app"));
    let app = parent.join("app");
    success(run(&app, &compiler, &["build", "--locked"]));
    assert_eq!(
        success(run(&parent, &app.join(".xeno/answer"), &[])),
        b"42\n"
    );
    success(run(
        &parent,
        &compiler,
        &["build", "app", "--locked", "--emit", "wasm"],
    ));
    assert!(
        fs::read(app.join(".xeno/answer.wasm"))
            .unwrap()
            .starts_with(b"\0asm")
    );
    fs::write(
        app.join("src/main.xeno"),
        r#"extern "C" fn v_add(x:i64,y:i64)->i64;
        fn main()->i64{return v_add(19,23);}"#,
    )
    .unwrap();
    success(run(
        &parent,
        &compiler,
        &[
            "build",
            "app",
            "--locked",
            "--allow-ffi",
            "--link",
            "mathdir/.xeno/libarith.so",
        ],
    ));
    let table = dynamic(&app.join(".xeno/answer"));
    assert!(
        table.contains("$ORIGIN/../../mathdir/.xeno") && table.contains("[libarith.so]"),
        "{table}"
    );
    fs::rename(&parent, dir.join("move")).unwrap();
    assert_eq!(
        success(run(dir, &dir.join("move/app/.xeno/answer"), &[])),
        b"42\n"
    );
}

#[test]
fn default_builds_cannot_replace_explicit_link_or_compiler_inputs() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let compiler = tools(dir);
    let outdir = dir.join(".xeno");
    fs::create_dir(&outdir).unwrap();
    let helper = outdir.join("lib.bare.o");
    let reference = "#!/bin/sh\n: > ran\nexec /usr/bin/cc \"$@\"\n";
    fs::write(&helper, reference).unwrap();
    fs::set_permissions(&helper, fs::Permissions::from_mode(0o700)).unwrap();
    let alias = dir.join("cc");
    symlink(".xeno/lib.bare.o", &alias).unwrap();
    symlink(".xeno", dir.join("solver-dir")).unwrap();
    let solver = dir.join("solver-dir/check");
    fs::write(outdir.join("check"), reference).unwrap();
    fs::set_permissions(outdir.join("check"), fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(
        dir.join("check.xeno"),
        "fn main()->i64 ensures result==42;{return 42;}",
    )
    .unwrap();
    fs::copy("examples/ffi/math.xeno", dir.join("lib.xeno")).unwrap();
    fs::write(dir.join("app.o.xeno"), "fn main(){return;}").unwrap();
    fs::write(outdir.join("app.o"), "preserve").unwrap();
    for args in [
        &[
            "build",
            "lib.xeno",
            "--emit",
            "freestanding",
            "--cc",
            helper.to_str().unwrap(),
        ][..],
        &[
            "build",
            "lib.xeno",
            "--emit",
            "freestanding",
            "--cc",
            alias.to_str().unwrap(),
        ],
        &[
            "build",
            "check.xeno",
            "--total",
            "--solver",
            solver.to_str().unwrap(),
        ],
        &[
            "build",
            "app.o.xeno",
            "--allow-ffi",
            "--link",
            ".xeno/../.xeno/app.o",
        ],
    ] {
        let out = run(dir, &compiler, args);
        assert!(
            !out.status.success()
                && String::from_utf8_lossy(&out.stdout).contains("output would replace an input"),
            "{out:?}"
        );
    }
    assert!(!dir.join("ran").exists());
    assert_eq!(fs::read_to_string(&helper).unwrap(), reference);
    assert_eq!(fs::read_to_string(&solver).unwrap(), reference);
    assert_eq!(fs::read(outdir.join("app.o")).unwrap(), b"preserve");
}

#[test]
fn a_failed_progress_message_does_not_invalidate_a_completed_build() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let tool = tools(dir);
    fs::write(dir.join("app.xeno"), "fn main()->i64{return 42;}").unwrap();
    for driver in [dir.join("stage2"), tool] {
        let full = fs::OpenOptions::new()
            .write(true)
            .open("/dev/full")
            .unwrap();
        success(
            Command::new(driver)
                .current_dir(dir)
                .args(["build", "app.xeno"])
                .stderr(full)
                .output()
                .unwrap(),
        );
        assert_eq!(success(run(dir, &dir.join(".xeno/app"), &[])), b"42\n");
    }
}

#[test]
fn a_known_invalid_proof_destination_cannot_start_lean_or_replace_an_object() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let tool = tools(dir);
    for name in ["successor.lean", "successor.xeno"] {
        fs::copy(Path::new("proof/examples").join(name), dir.join(name)).unwrap();
    }
    fs::create_dir(dir.join(".xeno")).unwrap();
    let object = dir.join(".xeno/successor.o");
    fs::write(&object, "prior").unwrap();
    let lean = dir.join("checker");
    fs::write(
        &lean,
        format!("#!/bin/sh\n: > '{}'\nexit 1\n", dir.join("ran").display()),
    )
    .unwrap();
    fs::set_permissions(&lean, fs::Permissions::from_mode(0o700)).unwrap();
    let name = format!("{}.lean", "w".repeat(251));
    let too_long = format!("{}.o", "x".repeat(254));
    for outputs in [
        &["--emit-lean", name.as_str()][..],
        &["--emit-lean", "w.lean", "-o", too_long.as_str()],
    ] {
        let args = [
            "build",
            "successor.xeno",
            "--emit",
            "certified-obj",
            "--proof",
            "successor.lean",
            "--lean",
            lean.to_str().unwrap(),
        ];
        let result = run(dir, &tool, &[&args[..], outputs].concat());
        assert!(
            !result.status.success() && !dir.join("ran").exists(),
            "{result:?}"
        );
        assert_eq!(fs::read(&object).unwrap(), b"prior");
        assert!(!dir.join("w.lean").exists());
    }
}

#[test]
fn checked_default_objects_can_be_rebuilt_and_cannot_publish_stale_witnesses() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let compiler = tools(dir);
    for file in ["successor.lean", "successor.xeno"] {
        fs::copy(Path::new("proof/examples").join(file), dir.join(file)).unwrap();
    }
    let lean = executable("lean");
    let base = [
        "build",
        "successor.xeno",
        "--emit",
        "certified-obj",
        "--proof",
        "successor.lean",
        "--lean",
        lean.to_str().unwrap(),
    ];
    let object = dir.join(".xeno/successor.o");
    let args = [&base[..], &["--emit-lean", "witness.lean"]].concat();
    let old = dir.join("witness.lean");
    fs::write(&old, "old").unwrap();
    assert!(!run(dir, &compiler, &args).status.success());
    assert!(!object.exists() && fs::read(&old).unwrap() == b"old");
    fs::remove_file(&old).unwrap();
    success(run(dir, &compiler, &args));
    let proof = fs::read_to_string(dir.join("successor.lean")).unwrap();
    let source = fs::read_to_string(dir.join("successor.xeno")).unwrap();
    let first = xeno::certify(&source, Some(&proof)).unwrap();
    assert_eq!(fs::read(&object).unwrap(), first.object);
    assert!(
        fs::read_to_string(&old)
            .unwrap()
            .contains("Certified subject text")
    );
    fs::write(&object, "stale").unwrap();
    success(run(dir, &compiler, &base));
    assert_eq!(fs::read(&object).unwrap(), first.object);
    fs::remove_file(old).unwrap();
    fs::remove_file(&object).unwrap();
    symlink("../successor.xeno", &object).unwrap();
    assert!(!run(dir, &compiler, &args).status.success());
    assert!(object.is_symlink() && !dir.join("witness.lean").exists());
    assert_eq!(
        fs::read_to_string(dir.join("successor.xeno")).unwrap(),
        source
    );
}

#[test]
fn a_tool_located_on_the_search_path_is_also_a_build_input() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let tool = tools(dir);
    fs::create_dir(dir.join(".xeno")).unwrap();
    let checkers = dir.join("bin");
    fs::create_dir(&checkers).unwrap();
    fs::write(
        dir.join("check.xeno"),
        "fn main()->i64 ensures result==42;{return 42;}",
    )
    .unwrap();
    let output = dir.join(".xeno/check");
    let solver = executable("z3");
    let original = format!("#!/bin/sh\n: > ran\nexec '{}' \"$@\"\n", solver.display());
    fs::write(&output, &original).unwrap();
    fs::set_permissions(&output, fs::Permissions::from_mode(0o700)).unwrap();
    symlink(&output, checkers.join("z3")).unwrap();
    for search in ["./bin:/bin", ":bin", checkers.to_str().unwrap()] {
        let result = Command::new(&tool)
            .current_dir(dir)
            .args(["build", "check.xeno", "--total"])
            .env("PATH", search)
            .output()
            .unwrap();
        assert!(
            !result.status.success()
                && String::from_utf8_lossy(&result.stdout)
                    .contains("output would replace an input"),
            "{result:?}"
        );
        assert!(!dir.join("ran").exists());
        assert_eq!(fs::read_to_string(&output).unwrap(), original);
    }
    fs::remove_file(checkers.join("z3")).unwrap();
    symlink(solver, checkers.join("z3")).unwrap();
    success(
        Command::new(&tool)
            .current_dir(dir)
            .args(["build", "check.xeno", "--total"])
            .env("PATH", "bin")
            .output()
            .unwrap(),
    );
    assert_eq!(success(run(dir, &output, &[])), b"42\n");
}
