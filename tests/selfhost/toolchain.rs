use super::{compile_driver, copy_project, run, success};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

fn assemble(driver: &Path, output: &Path) {
    success(run(
        Path::new(env!("CARGO_MANIFEST_DIR")),
        driver,
        &["bootstrap", "-o", output.to_str().unwrap()],
    ));
}

fn tools(dir: &Path) -> PathBuf {
    let minimal = compile_driver(dir);
    assemble(&minimal, &dir.join("tools"));
    success(run(
        dir,
        &minimal,
        &["build", "tools", "--locked", "-o", "xeno"],
    ));
    dir.join("xeno")
}

#[test]
fn a_locked_multi_package_toolchain_rebuilds_its_sources_and_itself() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let compiler = tools(dir);
    let first = dir.join("tools");
    let second = dir.join("repacked");
    let seed = Path::new(env!("CARGO_BIN_EXE_xeno"));
    let tree = success(run(dir, &compiler, &["tree", "tools", "--locked"]));
    assert_eq!(
        tree,
        success(run(dir, seed, &["tree", "tools", "--locked"]))
    );
    for name in ["interpreter", "wasm", "verify"] {
        assert!(String::from_utf8_lossy(&tree).contains(name));
    }
    success(run(dir, seed, &["check", "tools", "--locked"]));
    assemble(&compiler, &second);
    for file in [
        "Xeno.toml",
        "Xeno.lock",
        "src/main.xeno",
        "interpreter/Xeno.toml",
        "interpreter/src/lib.xeno",
        "wasm/Xeno.toml",
        "wasm/src/lib.xeno",
        "verify/Xeno.toml",
        "verify/src/lib.xeno",
    ] {
        assert!(
            fs::read(first.join(file)).unwrap() == fs::read(second.join(file)).unwrap(),
            "{file}"
        );
    }
    fs::remove_dir_all(&first).unwrap();
    success(run(
        dir,
        &compiler,
        &["build", "repacked", "--locked", "-o", "next"],
    ));
    assert!(fs::read(&compiler).unwrap() == fs::read(dir.join("next")).unwrap());
    let before = fs::read(second.join("Xeno.lock")).unwrap();
    assert!(
        !run(
            Path::new(env!("CARGO_MANIFEST_DIR")),
            &compiler,
            &["bootstrap", "-o", second.to_str().unwrap()]
        )
        .status
        .success()
    );
    assert_eq!(fs::read(second.join("Xeno.lock")).unwrap(), before);
}

#[test]
fn run_reserves_stdin_and_unedited_argument_bytes_for_the_program() {
    use std::os::unix::ffi::OsStrExt;
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let compiler = tools(dir);
    copy_project(Path::new("examples/offline"), &dir.join("demo"));
    assert_eq!(
        success(run(
            dir,
            &compiler,
            &["run", "demo", "--locked", "--offline"]
        )),
        b"42\n"
    );
    fs::write(
        dir.join("read.xeno"),
        r#"fn main()->i64{
        assert env::count()==3;
        let data=env::arg(0); let empty=env::arg(1); let last=env::arg(2);
        assert vec::get(&data,0)==u8(255) && vec::len(&empty)==0 && vec::get(&last,0)==u8(45);
        return io::read();
    }"#,
    )
    .unwrap();
    let mut child = Command::new(&compiler)
        .current_dir(dir)
        .env_clear()
        .args(["run", "read.xeno", "--"])
        .arg(std::ffi::OsStr::from_bytes(b"\xff"))
        .args(["", "--offline"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"*").unwrap();
    assert_eq!(success(child.wait_with_output().unwrap()), b"42\n");
    fs::write(dir.join("forged.xeno"), "#!xeno-project-v1\n").unwrap();
    for args in [
        &["run", "forged.xeno"][..],
        &["run", "read.xeno", "--locked"],
        &["run", "demo", "--lib"],
        &["run", "demo", "-o", "bad"],
        &["run", "--bad"],
        &["run", "demo", "demo"],
    ] {
        assert!(!run(dir, &compiler, args).status.success(), "{args:?}");
        assert!(!dir.join("bad").exists());
    }
}

#[test]
fn a_wasm_package_receives_the_same_checked_file_or_project_as_the_interpreter() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let compiler = tools(dir);
    copy_project(Path::new("examples/offline"), &dir.join("demo"));
    fs::copy(
        "examples/verified/packed_frame.xeno",
        dir.join("answer.xeno"),
    )
    .unwrap();
    for (input, lock, output) in [
        ("demo", "--locked", "demo.wasm"),
        ("answer.xeno", "--offline", "answer.wasm"),
    ] {
        let interpreted = success(run(dir, &compiler, &["run", input, lock]));
        success(run(
            dir,
            &compiler,
            &["build", input, lock, "--emit", "wasm", "-o", output],
        ));
        let executed = success(
            Command::new("node")
                .env_remove("NODE_OPTIONS")
                .args(["--liftoff-only", "scripts/wasm.cjs"])
                .arg(dir.join(output))
                .output()
                .unwrap(),
        );
        assert_eq!(interpreted, b"42\n");
        assert_eq!(interpreted, executed);
    }
    for args in [
        &[
            "build",
            "demo",
            "--emit",
            "wasm",
            "-o",
            "bad",
            "--allow-ffi",
        ][..],
        &[
            "build",
            "demo",
            "--emit",
            "wasm",
            "--allow-ffi",
            "--link",
            "lib.so",
            "-o",
            "bad",
        ],
        &["link", "--emit", "wasm", "-o", "bad", "input.o"],
    ] {
        assert!(!run(dir, &compiler, args).status.success(), "{args:?}");
        assert!(!dir.join("bad").exists());
    }
}

#[test]
fn the_toolchain_manifest_must_select_an_existing_entry_exactly_once() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let driver = compile_driver(dir);
    fs::create_dir_all(dir.join("bootstrap/targets")).unwrap();
    fs::write(
        dir.join("bootstrap/toolchain"),
        "driver cli/native.xeno cli/tools.xeno\n",
    )
    .unwrap();
    for contents in ["cli/other.xeno\n", "cli/native.xeno\ncli/native.xeno\n"] {
        fs::write(dir.join("bootstrap/targets/driver"), contents).unwrap();
        let err = run(dir, &driver, &["bootstrap", "-o", "output"]);
        assert!(!err.status.success());
        assert!(String::from_utf8_lossy(&err.stdout).contains("compiler entry"));
        assert!(!dir.join("output").exists());
    }
    for row in [
        "",
        "driver ../base.xeno alternative.xeno",
        "driver cli/native.xeno ../alt.xeno",
        "driver cli/native.xeno .xeno",
        "driver cli/native.xeno sub/dir/sources",
        "other cli/native.xeno cli/tools.xeno",
        "driver cli/native.xeno cli/tools.xeno extra",
    ] {
        fs::write(dir.join("bootstrap/toolchain"), row).unwrap();
        assert!(
            !run(dir, &driver, &["bootstrap", "-o", "output"])
                .status
                .success(),
            "{row:?}"
        );
        assert!(!dir.join("output").exists());
    }
}

fn executable(name: &str) -> PathBuf {
    std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|dir| dir.join(name))
        .find(|p| p.is_file())
        .unwrap_or_else(|| panic!("{name} not found"))
}

#[test]
fn solver_checks_a_complete_snapshot_before_any_verified_output_is_published() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let compiler = tools(root);
    let z3 = executable("z3");
    let solver = z3.to_str().unwrap();
    fs::copy(
        "examples/verified/write_range.xeno",
        root.join("ranges.xeno"),
    )
    .unwrap();
    let output = success(run(
        root,
        &compiler,
        &[
            "verify",
            "ranges.xeno",
            "--total",
            "--solver",
            solver,
            "--emit-smt",
            "query.smt2",
        ],
    ));
    assert_eq!(
        output,
        b"checked 92 sequence obligations (total correctness)\n"
    );
    let answers = success(
        Command::new(&z3)
            .arg("-t:5000")
            .arg("-T:30")
            .arg(root.join("query.smt2"))
            .output()
            .unwrap(),
    );
    assert_eq!(
        answers
            .split(|&b| b == b'\n')
            .filter(|line| *line == b"unsat")
            .count(),
        88
    );
    assert_eq!(
        answers
            .split(|&b| b == b'\n')
            .filter(|line| *line == b"sat")
            .count(),
        4
    );
    copy_project(Path::new("examples/offline"), &root.join("demo"));
    let proof = success(run(
        root,
        &compiler,
        &["verify", "demo", "--locked", "--solver", solver],
    ));
    assert!(String::from_utf8_lossy(&proof).contains("scalar obligations"));
    success(run(
        root,
        &compiler,
        &[
            "build", "demo", "--locked", "--total", "--solver", solver, "-o", "app",
        ],
    ));
    assert_eq!(success(run(root, &root.join("app"), &[])), b"42\n");
    success(run(root, &compiler, &["init", "--lib", "units"]));
    success(run(
        root,
        &compiler,
        &["verify", "units", "--lib", "--locked", "--solver", solver],
    ));
    fs::write(
        root.join("wrong.xeno"),
        "fn main()->i64 ensures result==42; {return 0;}",
    )
    .unwrap();
    let wrong = run(
        root,
        &compiler,
        &[
            "build",
            "wrong.xeno",
            "--verified",
            "--solver",
            solver,
            "-o",
            "bad",
        ],
    );
    assert!(!wrong.status.success());
    assert!(String::from_utf8_lossy(&wrong.stdout).contains("counterexample"));
    assert!(!root.join("bad").exists());
    fs::write(
        root.join("good.xeno"),
        "fn main()->i64 ensures result==42; {return 42;}",
    )
    .unwrap();
    for (i, script) in [
        "echo unknown",
        "exit 1",
        "echo timeout",
        "echo sat; echo unsat; echo uncertain >&2",
        "echo sat; echo unsat; echo unsat",
        "echo sat",
        "exit 127",
    ]
    .iter()
    .enumerate()
    {
        let fake = root.join(format!("fake {i}"));
        fs::write(&fake, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&fake, fs::Permissions::from_mode(0o700)).unwrap();
        let result = run(
            root,
            &compiler,
            &[
                "build",
                "good.xeno",
                "--verified",
                "--solver",
                fake.to_str().unwrap(),
                "-o",
                "bad",
            ],
        );
        assert!(!result.status.success(), "accepted {script}");
        assert!(!root.join("bad").exists());
    }
    for args in [
        &["build", "demo", "--solver", solver, "-o", "bad"][..],
        &["build", "demo", "--verified", "--allow-ffi", "-o", "bad"],
        &["verify", "demo", "--total", "--total", "--solver", solver],
        &["verify", "demo", "--emit-smt", "x.xeno", "--solver", solver],
        &["verify", "demo", "--solver", "z3"],
        &[
            "verify",
            "demo",
            "--emit-smt",
            "bad",
            "--solver",
            "./missing",
        ],
        &["check", "demo", "--total"],
        &["run", "demo", "--verified"],
    ] {
        assert!(!run(root, &compiler, args).status.success(), "{args:?}");
        assert!(!root.join("bad").exists());
    }
}
