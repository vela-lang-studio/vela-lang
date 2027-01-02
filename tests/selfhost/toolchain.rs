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
    let release = concat!("xeno ", env!("CARGO_PKG_VERSION"), "\n");
    for tool in [seed, &dir.join("stage2"), compiler.as_path()] {
        for flag in ["-V", "--version"] {
            let result = run(dir, tool, &[flag]);
            assert!(result.stderr.is_empty(), "{tool:?} {result:?}");
            assert_eq!(success(result), release.as_bytes());
        }
        assert!(!run(dir, tool, &["--version", "other"]).status.success());
        let help = success(run(dir, tool, &["--help"]));
        assert!(String::from_utf8_lossy(&help).contains("xeno --version"));
    }
    let tree = success(run(dir, &compiler, &["tree", "tools", "--locked"]));
    assert_eq!(
        tree,
        success(run(dir, seed, &["tree", "tools", "--locked"]))
    );
    let description = String::from_utf8_lossy(&tree);
    for line in description.lines() {
        assert_eq!(
            line.split_whitespace().nth(1),
            Some(env!("CARGO_PKG_VERSION"))
        );
    }
    success(run(dir, seed, &["check", "tools", "--locked"]));
    let interpreted = run(
        dir,
        &compiler,
        &["run", "tools", "--locked", "--offline", "--", "--help"],
    );
    assert_eq!(
        success(interpreted),
        success(run(dir, &compiler, &["--help"]))
    );
    assemble(&compiler, &second);
    let mut files = vec![
        "Xeno.toml".to_owned(),
        "Xeno.lock".to_owned(),
        "src/main.xeno".to_owned(),
    ];
    let packages = include_str!("../../bootstrap/toolchain").lines().skip(1);
    for row in packages {
        let name = row.split_whitespace().next().unwrap();
        assert!(description.contains(name), "{name}");
        files.push(format!("{name}/Xeno.toml"));
        files.push(format!("{name}/src/lib.xeno"));
    }
    for file in files {
        assert!(
            fs::read(first.join(&file)).unwrap() == fs::read(second.join(&file)).unwrap(),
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
fn running_a_library_reports_the_project_entry_before_selecting_an_engine() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let compiler = tools(dir);
    success(run(dir, &compiler, &["init", "my-lib", "--lib"]));
    let root = dir.join("my-lib");
    let lock = root.join("Xeno.lock");
    let before = fs::read(&lock).unwrap();

    for args in [
        &["run", "my-lib", "--locked"][..],
        &["run", "my-lib/Xeno.toml", "--jit", "--locked"],
    ] {
        let out = run(dir, &compiler, args);
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert_eq!(
            String::from_utf8(out.stdout).unwrap(),
            "#error project run requires an application with main, found library my-lib/src/lib.xeno\n"
        );
    }
    fs::write(&lock, b"format = 2\n").unwrap();
    let bad_lock = run(dir, &compiler, &["run", "my-lib", "--locked"]);
    assert_eq!(bad_lock.status.code(), Some(1));
    assert_eq!(bad_lock.stdout, b"#error project unsupported lock format\n");
    assert_eq!(fs::read(&lock).unwrap(), b"format = 2\n");
    fs::write(&lock, &before).unwrap();

    let main = "fn main()->i64{return 42;}";
    fs::write(root.join("src/main.xeno"), main).unwrap();
    assert_eq!(
        success(run(dir, &compiler, &["run", "my-lib", "--locked"])),
        b"42\n"
    );
    assert_eq!(fs::read(&lock).unwrap(), before);

    fs::write(root.join("src/lib.xeno"), main).unwrap();
    assert_eq!(
        success(run(dir, &compiler, &["run", "my-lib/src/lib.xeno"])),
        b"42\n"
    );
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

#[test]
fn package_entries_can_move_inside_a_group_and_cannot_repeat_after_expansion() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let driver = compile_driver(dir);
    for folder in ["bootstrap", "std"] {
        copy_project(Path::new(folder), &dir.join(folder));
    }
    super::copy_compiler_resources(dir);
    let list = dir.join("bootstrap/headers");
    let headers = fs::read_to_string(&list).unwrap();
    for (extra, reason) in [
        (
            "c c_runtime_source src/backends/c/buffers.h",
            "duplicate resource name",
        ),
        (
            "c duplicate src/backends/c/runtime.h",
            "duplicate resource path",
        ),
        (
            "absent x src/backends/c/runtime.h",
            "unknown resource owner",
        ),
        ("c x ../outside.h", "invalid compiler source"),
        (
            "c x src/backends/c/other.lean",
            "invalid compiler header path",
        ),
    ] {
        fs::write(&list, format!("{headers}{extra}\n")).unwrap();
        let rejected = run(dir, &driver, &["bootstrap", "-o", "invalid-project"]);
        assert!(
            !rejected.status.success() && !dir.join("invalid-project").exists(),
            "{extra}"
        );
        assert!(
            String::from_utf8_lossy(&rejected.stdout).contains(reason),
            "{extra} {rejected:?}"
        );
    }
    fs::write(&list, &headers).unwrap();
    let target = dir.join("bootstrap/targets/driver");
    let original = fs::read_to_string(&target).unwrap();
    fs::write(&target, original.replace("cli/native.xeno\n", "")).unwrap();
    let list = dir.join("bootstrap/cli/sources");
    fs::OpenOptions::new()
        .append(true)
        .open(&list)
        .unwrap()
        .write_all(b"native.xeno\n")
        .unwrap();
    success(run(dir, &driver, &["bootstrap", "-o", "dist/"]));
    success(run(dir, &driver, &["check", "dist", "--locked"]));
    fs::write(&target, &original).unwrap();
    for args in [
        &["bootstrap", "-o", "bad"][..],
        &["pack", "--driver", "-o", "bad.xeno"],
    ] {
        let result = run(dir, &driver, args);
        assert!(!result.status.success(), "{args:?}");
        assert!(!dir.join("bad").exists() && !dir.join("bad.xeno").exists());
    }
    fs::write(&target, original.replace("cli/native.xeno\n", "")).unwrap();
    fs::write(
        dir.join("bootstrap/toolchain"),
        "driver cli/native.xeno cli/driver.xeno\n",
    )
    .unwrap();
    assert!(
        !run(dir, &driver, &["bootstrap", "-o", "duplicate"])
            .status
            .success()
    );
    assert!(!dir.join("duplicate").exists());
}

#[test]
fn the_embedded_jit_is_relocatable_keeps_raw_output_and_does_not_fall_back() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let compiler = tools(root);
    fs::remove_dir_all(root.join("tools")).unwrap();
    let node = executable("node");
    let engine = node.to_str().unwrap();
    copy_project(Path::new("examples/offline"), &root.join("demo"));
    let default = success(
        Command::new(&compiler)
            .current_dir(root)
            .env("NODE_OPTIONS", "--require ./unavailable.cjs")
            .args(["run", "demo", "--locked", "--jit"])
            .output()
            .unwrap(),
    );
    assert_eq!(default, b"42\n");
    let mut child = Command::new(&compiler)
        .current_dir(root)
        .env_clear()
        .args(["run", "demo", "--locked", "--jit", "--node", engine])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let open = child.stdin.take().unwrap();
    let started = std::time::Instant::now();
    while child.try_wait().unwrap().is_none() {
        if started.elapsed() > std::time::Duration::from_secs(5) {
            drop(open);
            let _ = child.wait();
            panic!("a module without input waited for EOF");
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(success(child.wait_with_output().unwrap()), b"42\n");
    fs::copy("examples/bytes.xeno", root.join("bytes.xeno")).unwrap();
    let mut reverse = Command::new(&compiler)
        .current_dir(root)
        .env_clear()
        .args(["run", "bytes.xeno", "--jit", "--node", engine])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    reverse.stdin.take().unwrap().write_all(b"\0*\xff").unwrap();
    assert_eq!(success(reverse.wait_with_output().unwrap()), b"\xff*\0");
    let source = "fn main()->i64{io::write(42);return 22/0;}";
    fs::write(root.join("bad.xeno"), source).unwrap();
    let trap = run(
        root,
        &compiler,
        &["run", "bad.xeno", "--jit", "--node", engine],
    );
    assert!(!trap.status.success());
    assert!(trap.stdout.starts_with(b"*"));
    let message = String::from_utf8(trap.stdout).unwrap();
    assert!(
        message.contains(&format!("byte {}", source.find('/').unwrap())),
        "{message}"
    );
    for args in [
        &["run", "demo", "--jit", "--node", "/nonexistent"][..],
        &["run", "demo", "--jit", "--node", "node"],
        &["run", "demo", "--jit", "--node", engine, "--", "stray"],
        &["run", "demo", "--node", engine],
        &["build", "demo", "--jit", "-o", "bad"],
    ] {
        let result = run(root, &compiler, args);
        assert!(!result.status.success(), "{args:?}");
        assert_ne!(result.stdout, b"42\n");
    }
}

#[path = "toolchain/evidence.rs"]
mod evidence;

#[path = "toolchain/c_backend.rs"]
mod c_backend;
#[path = "toolchain/project_tests.rs"]
mod project_tests;

#[path = "toolchain/diagnostics.rs"]
mod diagnostics;

#[path = "toolchain/defaults.rs"]
mod defaults;

#[path = "toolchain/cache.rs"]
mod cache;

#[path = "toolchain/session.rs"]
mod session;

#[path = "toolchain/optimized.rs"]
mod optimized;

#[path = "toolchain/release_order.rs"]
mod release_order;

#[path = "toolchain/rebuild.rs"]
mod rebuild;

#[path = "toolchain/borrow.rs"]
mod borrow;

#[path = "toolchain/replay_core.rs"]
mod replay_core;

#[path = "toolchain/error_stream.rs"]
mod error_stream;
