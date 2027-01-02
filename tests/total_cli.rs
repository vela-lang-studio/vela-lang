use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn xeno(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_xeno"))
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
        dir.join("count.xeno"),
        include_str!("../examples/verified/termination.xeno"),
    )
    .unwrap();
    let out = xeno(
        dir,
        &[
            "verify",
            "count.xeno",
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
    let out = xeno(
        temp.path(),
        &["verify", "inc.xeno", "--object", "inc.o", "--total"],
    );
    assert!(!out.status.success());
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(err.contains("--object") && err.contains("--total"), "{err}");
}

#[test]
fn a_total_build_cannot_reuse_a_partially_verified_artifact_for_a_stalled_loop() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    assert!(xeno(dir, &["init", "app"]).status.success());
    let app = dir.join("app");
    fs::write(
        app.join("src/main.xeno"),
        "fn main() { while true decreases 1; {} return; }",
    )
    .unwrap();
    let build = |option: &str| {
        Command::new(env!("CARGO_BIN_EXE_xeno"))
            .current_dir(&app)
            .env("XENO_CACHE_DIR", dir.join("cache"))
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
        dir.join("count.xeno"),
        include_str!("../examples/verified/termination.xeno"),
    )
    .unwrap();
    let out = xeno(
        dir,
        &[
            "build",
            "count.xeno",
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
    let rejected = xeno(
        dir,
        &["build", "count.xeno", "--total", "--emit", "certified-obj"],
    );
    assert!(!rejected.status.success());
    let err = String::from_utf8(rejected.stderr).unwrap();
    assert!(
        err.contains("--total") && err.contains("certified-obj"),
        "{err}"
    );
}

#[test]
fn callers_see_sequence_coverage_when_a_proof_depends_on_the_heap_model() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(
        dir.join("text_bytes.xeno"),
        include_str!("../examples/verified/text_bytes.xeno"),
    )
    .unwrap();
    let verify = xeno(
        dir,
        &[
            "verify",
            "text_bytes.xeno",
            "--total",
            "--emit-smt",
            "sequence.smt2",
        ],
    );
    assert!(verify.status.success(), "{verify:?}");
    let report = String::from_utf8(verify.stdout).unwrap();
    assert!(
        report.contains("scalar and sequence IR") && report.contains("total correctness"),
        "{report}"
    );
    let smt = fs::read_to_string(dir.join("sequence.smt2")).unwrap();
    assert!(
        smt.contains("(set-logic QF_AUFBV)")
            && smt.contains("total correctness of scalar and sequence IR")
    );
    let build = xeno(
        dir,
        &[
            "build",
            "text_bytes.xeno",
            "--verified",
            "--emit",
            "wasm",
            "-o",
            "sequence.wasm",
        ],
    );
    assert!(build.status.success(), "{build:?}");
    let report = String::from_utf8(build.stderr).unwrap();
    assert!(
        report.contains("scalar and sequence IR") && report.contains("partial correctness"),
        "{report}"
    );
}

#[test]
fn cached_unchecked_code_cannot_hide_an_out_of_frame_write() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    assert!(xeno(dir, &["init", "app"]).status.success());
    let app = dir.join("app");
    let source = "fn put(xs:&mut Vec<i64>) requires vec::len(xs) == 1;
        modifies xs[0..0]; { vec::set(xs, 0, 42); return; }
        fn main()->i64 {
            let mut data = vec::new();
            vec::push(&mut data, 0);
            put(&mut data);
            return vec::get(&data, 0);
        }";
    fs::write(app.join("src/main.xeno"), source).unwrap();
    let build = |options: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_xeno"))
            .current_dir(&app)
            .env("XENO_CACHE_DIR", dir.join("cache"))
            .arg("build")
            .args(options)
            .args(["-o", "program"])
            .output()
            .unwrap()
    };
    let ordinary = build(&[]);
    assert!(ordinary.status.success(), "{ordinary:?}");
    let program = app.join("program");
    let run = Command::new(&program).output().unwrap();
    assert!(run.status.success(), "{run:?}");
    assert_eq!(run.stdout, b"42\n");
    fs::remove_file(&program).unwrap();
    for option in ["--verified", "--total"] {
        let result = build(&[option]);
        assert!(!result.status.success());
        assert!(
            String::from_utf8_lossy(&result.stderr).contains("write outside modifies"),
            "{result:?}"
        );
        assert!(!program.exists());
    }
}
