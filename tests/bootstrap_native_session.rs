#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    process::{Command, Output},
    sync::OnceLock,
};

#[path = "support/child.rs"]
mod child;

fn checked(output: Output) -> Vec<u8> {
    assert!(output.status.success(), "{output:?}");
    output.stdout
}

fn session_tool() -> Vec<u8> {
    let temp = tempfile::tempdir().unwrap();
    let packed = checked(child::output(
        Command::new("scripts/bootstrap-native-source.py").arg("--driver"),
    ));
    let mut source = String::from_utf8(packed).unwrap();
    let entry = source.rfind("\nfn main()").unwrap();
    source.replace_range(entry + 4..entry + 8, "unused_driver");
    source.push_str(
        r#"
fn main() {
    let mut session = vec::new();
    let mut i = 0;
    while i < env::count() {
        let actual = native_session_object(driver_arg(i), &mut session);
        let expected = native_object(driver_arg(i), true, false, false);
        assert vec::len(&expected) == vec::len(&actual);
        let mut j = 0;
        while j < vec::len(&actual) {
            assert vec::get(&actual, j) == vec::get(&expected, j);
            j = j + 1;
        }
        io::println(native_session_reused(&session));
        i = i + 1;
    }
    return;
}
"#,
    );
    fs::write(temp.path().join("session.xeno"), source).unwrap();
    checked(child::output(
        Command::new(env!("CARGO_BIN_EXE_xeno"))
            .current_dir(temp.path())
            .env("XENO_CACHE_DIR", temp.path().join("cache"))
            .args(["build", "session.xeno", "-o", "session"]),
    ));
    fs::read(temp.path().join("session")).unwrap()
}

fn invoke(frames: &[String]) -> Output {
    static TOOL: OnceLock<Vec<u8>> = OnceLock::new();
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("session");
    fs::write(&path, TOOL.get_or_init(session_tool)).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    child::output(Command::new(path).args(frames))
}

fn frame(dep: &str, app: &str) -> String {
    format!(
        "#!xeno-project-v1\n2\nleaf {} 0\n{dep}\napp {} 1 0\n{app}\n",
        dep.len(),
        app.len()
    )
}

#[test]
fn a_new_private_function_moves_call_targets_and_diagnostics() {
    let app = "fn main() -> i64 { return leaf::value() * 2; }";
    let initial = frame("pub fn value() -> i64 { return 17; }", app);
    let edit = frame(
        "fn extra() -> i64 { return 1; } pub fn value() -> i64 { return 20 + extra(); }",
        app,
    );
    assert_eq!(
        checked(invoke(&[initial.clone(), edit, initial])),
        b"0\n1\n2\n"
    );
}
