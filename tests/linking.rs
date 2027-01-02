#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};

fn xeno(dir: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xeno"));
    cmd.current_dir(dir)
        .env("XENO_CACHE_DIR", dir.join(".cache"));
    cmd
}

fn ok(cmd: &mut Command) -> Output {
    let output = cmd.output().unwrap();
    assert!(
        output.status.success(),
        "{cmd:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

#[test]
fn release_compiles_then_links_and_never_sends_sources_to_the_linker() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(
        dir.join("app.xeno"),
        r#"
        extern "C" fn plus(a:i64,b:i64)->i64;
        fn main()->i64 { return plus(20,22); }
    "#,
    )
    .unwrap();
    fs::write(
        dir.join("impl.c"),
        "int64_t plus(int64_t a, int64_t b) { return a+b; }",
    )
    .unwrap();
    let driver = dir.join("checked-cc");
    fs::write(
        &driver,
        r#"#!/bin/sh
case " $* " in
  *" -c "*) echo compile >> steps ;;
  *".c "*) echo "unexpected source at link time" >&2; exit 13 ;;
  *".o "*) echo link >> steps ;;
  *) exit 14 ;;
esac
exec cc "$@"
"#,
    )
    .unwrap();
    fs::set_permissions(&driver, fs::Permissions::from_mode(0o755)).unwrap();
    ok(xeno(dir).env("CC", &driver).args([
        "build",
        "app.xeno",
        "--release",
        "--allow-ffi",
        "--link",
        "impl.c",
        "-o",
        "app",
    ]));
    assert_eq!(ok(&mut Command::new(dir.join("app"))).stdout, b"42\n");
    let steps = fs::read_to_string(dir.join("steps")).unwrap();
    assert!(
        steps.starts_with("compile\n") && steps.ends_with("link\n"),
        "{steps}"
    );
}
