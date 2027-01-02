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
    let mut source =
        String::from_utf8(packed)
            .unwrap()
            .replacen("\nfn main()", "\nfn unused_driver()", 1);
    source.push_str(
        r#"
fn main() {
    let mode = driver_arg(0);
    if driver_is(&mode, "full") {
        let output = native_object(driver_arg(1), true, false, false);
        return;
    }
    let mut session = vec::new();
    let mut i = 0;
    let reject = driver_is(&mode, "reject");
    if reject { i = 1; }
    while i < env::count() {
        let actual = native_session_object(driver_arg(i), &mut session);
        if reject && i == 2 { return; }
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

#[test]
fn vector_runtime_calls_and_host_state_move_with_the_caller() {
    let app = r#"
        fn main() -> i64 {
            let mut small = vec::new(u8);
            vec::push(&mut small, u8(leaf::value()));
            let mut wide = vec::new();
            vec::push(&mut wide, i64(vec::get(&small, 0)));
            if vec::len(&wide) > 0 {
                let item = vec::pop(&mut wide);
                vec::set(&mut small, 0, u8(item + 1));
                vec::push(&mut wide, item);
            }
            let arg = env::arg(0);
            io::print("value ");
            return math::abs(scale(vec::get(&wide, 0))) + descend(3) / 5;
        }
        fn descend(i: i64) -> i64 {
            if i == 0 { return 0; }
            return 1 + descend(i - 1);
        }
        pub extern "C" fn scale(n: i64) -> i64 { return n * 2; }
    "#;
    let initial = frame("pub fn value() -> i64 { return math::min(4, 2); }", app);
    let short = frame("pub fn value() -> i64 { return 21; }", app);
    let long = frame(
        "// 变长\nfn delta() -> i64 { return 1; } pub fn value() -> i64 { return 20 + delta(); }",
        app,
    );
    assert_eq!(checked(invoke(&[initial, short, long])), b"0\n3\n3\n");
}

#[test]
fn changing_a_record_layout_rechecks_all_consumers() {
    let record = "pub struct Pair { a: i64, b: i64 } pub fn pair() -> Pair { return Pair { a: 21, b: 13 }; }";
    let app = "fn main() -> i64 { let pair = leaf::pair(); return pair.a + 21; }";
    let original = frame(record, app);
    let shifted = frame(&format!("// shift\n{record}"), app);
    let edited = frame(&record.replace("a: i64, b:", "b: i64, a:"), app);
    assert_eq!(
        checked(invoke(&[original.clone(), shifted, edited, original])),
        b"0\n1\n0\n2\n"
    );
}

fn rejects_revision(initial: &str, edit: String, reason: &str) {
    let full = invoke(&["full".to_owned(), edit.clone()]);
    assert_eq!(full.status.code(), Some(1), "{full:?}");
    assert!(
        String::from_utf8_lossy(&full.stdout).contains(reason),
        "{full:?}"
    );
    let revised = invoke(&["reject".to_owned(), initial.to_owned(), edit]);
    assert_eq!(revised.status.code(), Some(1), "{revised:?}");
    assert_eq!(revised.stdout, [b"0\n".as_slice(), &full.stdout].concat());
}

#[test]
fn a_changed_dependency_cannot_bypass_visibility_or_argument_checks() {
    let leaf = "pub fn value(x: i64) -> i64 { return x; }";
    let app = "fn main() -> i64 { return leaf::value(42); }";
    let initial = frame(leaf, app);
    rejects_revision(&initial, frame(&leaf[4..], app), "private function");
    rejects_revision(
        &initial,
        frame("pub fn value() -> i64 { return 42; }", app),
        "wrong argument count",
    );
    rejects_revision(
        &initial,
        frame("pub fn value(x: bool) -> i64 { return 42; }", app),
        "expected bool",
    );
    rejects_revision(
        &initial,
        frame("pub fn value(x: i64) -> bool { return false; }", app),
        "expected i64",
    );
}

#[test]
fn fully_checked_bodies_and_the_global_entry_are_required_on_every_revision() {
    let leaf = "pub fn value() -> i64 { return 21; }";
    let app = "fn main() -> i64 { return leaf::value() * 2; }";
    let original = frame(leaf, app);
    let moved = "fn bad() -> i64 { let v = vec::new(); let w = v; return vec::len(&v); }";
    rejects_revision(
        &original,
        frame(&format!("{leaf} {moved}"), app),
        "use of moved vector",
    );
    rejects_revision(
        &original,
        frame(leaf, "fn other() { return; }"),
        "missing main",
    );
    let import = r#"extern "C" fn external(x: i64) -> i64;"#;
    rejects_revision(
        &original,
        frame(&format!("{leaf} {import}"), app),
        "C imports require --allow-ffi",
    );
    let export = r#"pub extern "C" fn exported() -> i64 { return 0; }"#;
    let app = format!("{app} {export}");
    rejects_revision(
        &frame(leaf, &app),
        frame(&format!("{leaf} {export}"), &app),
        "duplicate C symbol",
    );
}

#[test]
fn identical_text_and_signature_offsets_do_not_mask_a_different_dependency() {
    let leaf = "pub fn value() -> i64 { return 21; }";
    let app = "fn main() -> i64 { return left::value() * 2; }";
    let original = format!(
        "#!xeno-project-v1\n3\nleft {} 0\n{leaf}\npeer {} 0\n{leaf}\napp {} 1 0\n{app}\n",
        leaf.len(),
        leaf.len(),
        app.len(),
    );
    rejects_revision(
        &original,
        original.replace(" 1 0\n", " 1 1\n"),
        "not a direct dependency",
    );
    rejects_revision(
        &original,
        original.replace("\nleft ", "\nmisc "),
        "not a direct dependency",
    );
}
