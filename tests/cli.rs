use std::process::Command;

#[test]
fn check_does_not_run_programs_and_run_interprets_main() {
    let xeno = env!("CARGO_BIN_EXE_xeno");
    let path = "examples/count.xeno";
    let checked = Command::new(xeno).args(["check", path]).output().unwrap();
    assert!(checked.status.success(), "{checked:?}");
    assert!(checked.stdout.is_empty());
    let run = Command::new(xeno).args(["run", path]).output().unwrap();
    assert!(run.status.success(), "{run:?}");
    assert_eq!(run.stdout, b"42\n");
}

#[test]
fn malformed_programs_report_source_location_and_context() {
    let path = std::env::temp_dir().join(format!("xeno-bad-{}.xeno", std::process::id()));
    std::fs::write(&path, "fn main()->i64 {\n    return 42\n}\n").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_xeno"))
        .arg("check")
        .arg(&path)
        .output()
        .unwrap();
    std::fs::remove_file(path).unwrap();
    assert!(!result.status.success());
    let message = String::from_utf8(result.stderr).unwrap();
    assert!(
        message.contains(":3:1: error: expected ';'") && message.contains("}\n^"),
        "{message}"
    );
}

#[test]
fn checking_an_assertion_never_executes_it() {
    let path = std::env::temp_dir().join(format!("xeno-assert-{}.xeno", std::process::id()));
    std::fs::write(&path, "fn main() { assert false; return; }").unwrap();
    let invoke = |command: &str| {
        Command::new(env!("CARGO_BIN_EXE_xeno"))
            .arg(command)
            .arg(&path)
            .output()
            .unwrap()
    };
    let check = invoke("check");
    let run = invoke("run");
    std::fs::remove_file(path).unwrap();
    assert!(check.status.success());
    assert!(!run.status.success());
    assert!(
        String::from_utf8(run.stderr)
            .unwrap()
            .contains("assertion failed")
    );
}

#[test]
fn verify_emits_replayable_obligations_without_running_the_program() {
    let output = std::env::temp_dir().join(format!("xeno-proof-{}.smt2", std::process::id()));
    let result = Command::new(env!("CARGO_BIN_EXE_xeno"))
        .args(["verify", "examples/verified/clamp.xeno", "--emit-smt"])
        .arg(&output)
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    assert!(
        String::from_utf8(result.stdout)
            .unwrap()
            .contains("verified scalar IR")
    );
    let script = std::fs::read_to_string(&output).unwrap();
    let replay = Command::new("z3").arg(&output).output().unwrap();
    std::fs::remove_file(output).unwrap();
    assert!(replay.status.success());
    let expected: Vec<_> = script
        .lines()
        .filter_map(|s| s.split_once("expect ").map(|(_, r)| r))
        .collect();
    assert!(expected.contains(&"sat") && expected.contains(&"unsat"));
    assert_eq!(
        String::from_utf8(replay.stdout)
            .unwrap()
            .lines()
            .collect::<Vec<_>>(),
        expected
    );
}

#[test]
fn tool_failures_do_not_implicate_the_first_line_of_valid_source() {
    let result = Command::new(env!("CARGO_BIN_EXE_xeno"))
        .args(["verify", "examples/count.xeno"])
        .env("PATH", "")
        .output()
        .unwrap();
    let err = String::from_utf8(result.stderr).unwrap();
    assert!(!result.status.success());
    assert!(err.starts_with("error: cannot run z3"), "{err}");
    assert!(!err.contains("count.xeno"));
}

#[test]
fn emitted_smt_evidence_never_creates_a_project_lock_or_source_file() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["Xeno.lock", "Xeno.toml", "module.xeno"] {
        let path = dir.path().join(name);
        let result = Command::new(env!("CARGO_BIN_EXE_xeno"))
            .args(["verify", "examples/count.xeno", "--emit-smt"])
            .arg(&path)
            .output()
            .unwrap();
        assert!(!result.status.success(), "{name} {result:?}");
        assert!(!path.exists());
    }
}
