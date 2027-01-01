use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn vela(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vela"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn total_verification_exports_its_own_replayable_obligations() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(
        dir.join("count.vela"),
        include_str!("../examples/verified/termination.vela"),
    )
    .unwrap();
    let out = vela(
        dir,
        &[
            "verify",
            "count.vela",
            "--total",
            "--emit-smt",
            "count.smt2",
        ],
    );
    assert!(out.status.success(), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("total correctness"),
        "{out:?}"
    );
    let script = fs::read_to_string(dir.join("count.smt2")).unwrap();
    assert!(script.contains("loop decrease") && script.contains("recursive call decrease"));
    let replay = Command::new("z3")
        .current_dir(dir)
        .arg("count.smt2")
        .output()
        .unwrap();
    assert!(replay.status.success(), "{replay:?}");
    let expectations = script
        .lines()
        .filter_map(|l| l.split_once("expect ").map(|(_, v)| v));
    assert!(
        String::from_utf8(replay.stdout)
            .unwrap()
            .lines()
            .eq(expectations)
    );
}

#[test]
fn total_verification_does_not_alias_a_machine_proof() {
    let temp = tempfile::tempdir().unwrap();
    let out = vela(
        temp.path(),
        &["verify", "inc.vela", "--object", "inc.o", "--total"],
    );
    assert!(!out.status.success());
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(err.contains("--object") && err.contains("--total"), "{err}");
}

#[test]
fn a_total_build_cannot_reuse_a_partially_verified_artifact_for_a_stalled_loop() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    assert!(vela(dir, &["init", "app"]).status.success());
    let app = dir.join("app");
    fs::write(
        app.join("src/main.vela"),
        "fn main() { while true decreases 1; {} return; }",
    )
    .unwrap();
    let build = |option: &str| {
        Command::new(env!("CARGO_BIN_EXE_vela"))
            .current_dir(&app)
            .env("VELA_CACHE_DIR", dir.join("cache"))
            .args(["build", option, "--emit", "wasm", "-o", "program.wasm"])
            .output()
            .unwrap()
    };
    let partial = build("--verified");
    assert!(partial.status.success(), "{partial:?}");
    let previous = app.join("program.wasm");
    fs::write(&previous, b"previous").unwrap();
    let rejected = build("--total");
    assert!(!rejected.status.success());
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("loop decrease"),
        "{rejected:?}"
    );
    assert_eq!(fs::read(previous).unwrap(), b"previous");
}

#[test]
fn total_builds_run_the_verified_example_and_distinguish_unsupported_modes() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(
        dir.join("count.vela"),
        include_str!("../examples/verified/termination.vela"),
    )
    .unwrap();
    let out = vela(
        dir,
        &[
            "build",
            "count.vela",
            "--verified",
            "--total",
            "--release",
            "-o",
            "program",
        ],
    );
    assert!(out.status.success(), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("total correctness"),
        "{out:?}"
    );
    let result = Command::new(dir.join("program")).output().unwrap();
    assert!(result.status.success(), "{result:?}");
    assert_eq!(result.stdout, b"42\n");
    let rejected = vela(
        dir,
        &["build", "count.vela", "--total", "--emit", "certified-obj"],
    );
    assert!(!rejected.status.success());
    let err = String::from_utf8(rejected.stderr).unwrap();
    assert!(
        err.contains("--total") && err.contains("certified-obj"),
        "{err}"
    );
}
