use super::{Command, Path, copy_project, executable, fs, run, success, tools};
use std::os::unix::fs::PermissionsExt;

fn wrapper(dir: &Path, body: &str) {
    let cc = dir.join("host cc");
    fs::write(
        &cc,
        format!("#!/bin/sh\nset -eu\nprintf '%s\\n' \"$*\" >> calls\n{body}\n"),
    )
    .unwrap();
    fs::set_permissions(cc, fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn optimized_builds_verify_then_compile_and_link_the_same_snapshot() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let tool = tools(dir);
    copy_project(Path::new("examples/offline"), &dir.join("demo"));
    let cc = executable(&std::env::var("CC").unwrap_or_else(|_| "cc".into()));
    let solver = executable("z3");
    wrapper(
        dir,
        &format!(
            r#"
test -d "$TMPDIR"
printf '%s\n' 'fn main()->i64 {{return 8;}}' > demo/src/main.xeno
exec "{}" "$@""#,
            cc.display()
        ),
    );
    let host = dir.join("host cc");
    let args = [
        "build",
        "demo",
        "--locked",
        "--offline",
        "--release",
        "--cc",
        host.to_str().unwrap(),
        "--total",
        "--solver",
        solver.to_str().unwrap(),
    ];
    let report = success(run(dir, &tool, &args));
    assert!(String::from_utf8_lossy(&report).contains("total correctness"));
    let binary = dir.join("demo/.xeno/answer");
    assert_eq!(success(run(dir, &binary, &[])), b"42\n");
    let calls = fs::read_to_string(dir.join("calls")).unwrap();
    let calls = calls.lines().collect::<Vec<_>>();
    assert_eq!(calls.len(), 2);
    assert!(calls[0].contains("-O3") && calls[0].contains(" -c "));
    assert!(calls[1].contains("/proc/self/fd/0") && !calls[1].contains(" -c "));
    fs::remove_file(dir.join("calls")).unwrap();
    fs::write(
        dir.join("demo/src/main.xeno"),
        "fn main()->i64 ensures result==0;{return 1;}",
    )
    .unwrap();
    let bad = run(dir, &tool, &args);
    assert!(
        !bad.status.success() && String::from_utf8_lossy(&bad.stdout).contains("counterexample")
    );
    assert!(!dir.join("calls").exists());
    assert_eq!(success(run(dir, &binary, &[])), b"42\n");
    fs::write(dir.join("app.xeno"), "fn main()->i64{return 17;}").unwrap();
    success(run(
        dir,
        &tool,
        &["build", "app.xeno", "--release", "-o", "explicit"],
    ));
    assert_eq!(success(run(dir, &dir.join("explicit"), &[])), b"17\n");
    let minimal = dir.join("stage2");
    assert!(
        !run(
            dir,
            &minimal,
            &["build", "app.xeno", "--release", "-o", "bad"]
        )
        .status
        .success()
    );
    assert!(!dir.join("bad").exists());
}
