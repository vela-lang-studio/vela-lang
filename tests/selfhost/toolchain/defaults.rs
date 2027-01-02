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
    fs::write(&helper, "#!/bin/sh\n: > ran\n").unwrap();
    fs::set_permissions(&helper, fs::Permissions::from_mode(0o700)).unwrap();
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
    assert_eq!(fs::read(outdir.join("app.o")).unwrap(), b"preserve");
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
