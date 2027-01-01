use std::process::Command;

#[test]
fn check_does_not_run_programs_and_run_interprets_main() {
    let vela = env!("CARGO_BIN_EXE_vela");
    let path = "examples/count.vela";
    let checked = Command::new(vela).args(["check", path]).output().unwrap();
    assert!(checked.status.success(), "{checked:?}");
    assert!(checked.stdout.is_empty());
    let run = Command::new(vela).args(["run", path]).output().unwrap();
    assert!(run.status.success(), "{run:?}");
    assert_eq!(run.stdout, b"42\n");
}

#[test]
fn malformed_programs_report_source_location_and_context() {
    let path = std::env::temp_dir().join(format!("vela-bad-{}.vela", std::process::id()));
    std::fs::write(&path, "fn main()->i64 {\n    return 42\n}\n").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_vela"))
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
    let path = std::env::temp_dir().join(format!("vela-assert-{}.vela", std::process::id()));
    std::fs::write(&path, "fn main() { assert false; return; }").unwrap();
    let invoke = |command: &str| {
        Command::new(env!("CARGO_BIN_EXE_vela"))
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
