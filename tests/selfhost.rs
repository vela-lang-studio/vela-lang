#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn success(out: Output) -> Vec<u8> {
    assert!(
        out.status.success(),
        "status {:?}, output {} / {}",
        out.status,
        String::from_utf8_lossy(&out.stdout[..out.stdout.len().min(512)]),
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

fn run(cwd: &Path, exe: &Path, args: &[&str]) -> Output {
    Command::new(exe)
        .args(args)
        .current_dir(cwd)
        .env_clear()
        .env("PATH", "/nonexistent")
        .output()
        .unwrap()
}

fn compile_driver(dir: &Path) -> PathBuf {
    let compiler = success(
        Command::new("scripts/bootstrap-native-source.py")
            .arg("--driver")
            .output()
            .unwrap(),
    );
    fs::write(dir.join("compiler.xeno"), compiler).unwrap();
    let seed = env!("CARGO_BIN_EXE_xeno");
    success(
        Command::new(seed)
            .args(["build", "compiler.xeno", "-o", "stage1"])
            .current_dir(dir)
            .output()
            .unwrap(),
    );
    success(run(
        dir,
        &dir.join("stage1"),
        &["build", "compiler.xeno", "-o", "stage2"],
    ));
    let driver = dir.join("stage2");
    fs::remove_file(dir.join("stage1")).unwrap();
    success(run(
        dir,
        &driver,
        &["build", "compiler.xeno", "-o", "stage3"],
    ));
    assert!(fs::read(&driver).unwrap() == fs::read(dir.join("stage3")).unwrap());
    driver
}

fn copy_project(src: &Path, dst: &Path) {
    fs::create_dir(dst).unwrap();
    for item in fs::read_dir(src).unwrap() {
        let item = item.unwrap();
        let from = item.path();
        let to = dst.join(item.file_name());
        if item.file_type().unwrap().is_file() {
            fs::copy(from, to).unwrap();
        } else if !item.file_name().as_encoded_bytes().starts_with(b".") {
            copy_project(&from, &to);
        }
    }
}

#[test]
fn an_independent_driver_rebuilds_itself_and_a_locked_offline_project() {
    let scratch = tempfile::tempdir().unwrap();
    let dir = scratch.path();
    let driver = compile_driver(dir);
    let root = dir.join("application with space");
    copy_project(Path::new("examples/offline"), &root);
    let lock = fs::read(root.join("Xeno.lock")).unwrap();
    success(run(&root, &driver, &["check", "--locked", "--offline"]));
    success(run(
        &root,
        &driver,
        &["build", "Xeno.toml", "--locked", "--offline", "-o", "demo"],
    ));
    assert_eq!(success(run(&root, &root.join("demo"), &[])), b"42\n");
    success(run(
        dir,
        &driver,
        &["build", "application with space", "-o", "out"],
    ));
    assert!(fs::read(dir.join("out")).unwrap() == fs::read(root.join("demo")).unwrap());
    let user = dir.join("small.xeno");
    fs::write(&user, "fn main()->i64 { return 42; }").unwrap();
    success(run(dir, &driver, &["build", "small.xeno", "-o", "answer"]));
    assert_eq!(success(run(dir, &dir.join("answer"), &[])), b"42\n");
    let binary = fs::read(dir.join("answer")).unwrap();
    for (args, why) in [
        (&["build", "small.xeno", "-o", "answer"][..], "create"),
        (
            &["build", "small.xeno", "-o", "protected.xeno"][..],
            "protect",
        ),
        (&["build", "small.xeno", "-o", "Vela.lock"][..], "protect"),
        (&["build", "small.xeno", "-o", "Xeno.toml"][..], "protect"),
        (&["build", "missing.xeno", "-o", "failed"][..], "read"),
        (
            &["build", "--verified", "small.xeno", "-o", "failed"][..],
            "option",
        ),
        (&["build", "--emit", "shared", "-o", "failed"][..], "option"),
    ] {
        let result = run(dir, &driver, args);
        assert!(!result.status.success(), "{args:?}");
        assert!(
            String::from_utf8_lossy(&result.stdout).contains(why),
            "{args:?} {result:?}"
        );
    }
    assert_eq!(binary, fs::read(dir.join("answer")).unwrap());
    fs::write(&user, "fn main()->i64 {42}").unwrap();
    assert!(
        !run(dir, &driver, &["build", "small.xeno", "-o", "failed"])
            .status
            .success()
    );
    assert!(!dir.join("failed").exists());
    let source = root.join("vendor/units/1.2.0/src/lib.xeno");
    fs::write(source, "pub fn changed()->i64 {return 43;}").unwrap();
    let failed = run(&root, &driver, &["build", ".", "-o", "invalid"]);
    assert_eq!(failed.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&failed.stdout).contains("vendor checksum mismatch"),
        "{failed:?}"
    );
    assert_eq!(fs::read(root.join("Xeno.lock")).unwrap(), lock);
    assert!(!root.join("invalid").exists());
    fs::remove_file(root.join("Xeno.lock")).unwrap();
    assert!(!run(&root, &driver, &["check", "--locked"]).status.success());
    assert!(!root.join("Xeno.lock").exists());
}
