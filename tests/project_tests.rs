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

fn ok(dir: &Path, args: &[&str]) -> Output {
    let out = vela(dir, args);
    assert!(out.status.success(), "{args:?}: {out:?}");
    out
}

#[test]
fn a_library_test_calls_the_public_package_through_its_existing_lock() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    ok(root, &["init", "--lib", "calc"]);
    let calc = root.join("calc");
    let before = fs::read(calc.join("Vela.lock")).unwrap();
    fs::create_dir(calc.join("tests")).unwrap();
    fs::write(
        calc.join("tests/answer.vela"),
        "fn main() { assert calc::answer() == 42; io::println(calc::answer()); return; }",
    )
    .unwrap();
    let out = ok(root, &["test", "calc", "--locked", "--offline"]);
    assert_eq!(out.stdout, b"42\n");
    let report = String::from_utf8_lossy(&out.stderr);
    assert!(
        report.contains("tests/answer.vela") && report.contains("1 passed"),
        "{report}"
    );
    assert_eq!(before, fs::read(calc.join("Vela.lock")).unwrap());
    assert!(!calc.join(".vela").exists());
}

fn rejected(dir: &Path, args: &[&str], reason: &str) -> Output {
    let out = vela(dir, args);
    assert_eq!(out.status.code(), Some(1), "{args:?}: {out:?}");
    let report = String::from_utf8_lossy(&out.stderr);
    assert!(
        report.contains(reason) && !report.contains(" passed"),
        "{report}"
    );
    out
}

#[test]
fn application_tests_import_direct_dependencies_but_not_the_application_entry() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    ok(root, &["init", "app"]);
    ok(root, &["init", "--lib", "units"]);
    let app = root.join("app");
    ok(&app, &["add", "units", "--path", "../units"]);
    fs::write(
        app.join("src/main.vela"),
        "pub fn hidden() -> i64 { return 9; } fn main() { assert false; return; }",
    )
    .unwrap();
    fs::create_dir(app.join("tests")).unwrap();
    let path = app.join("tests/check.vela");
    fs::write(&path, "fn main() { assert app::hidden() == 9; return; }").unwrap();
    rejected(
        &app,
        &["test", "--locked"],
        "'app' is not a direct dependency",
    );
    fs::write(&path, "fn main() { io::println(units::answer()); return; }").unwrap();
    let out = ok(root, &["test", "app/Vela.toml", "--locked"]);
    assert_eq!(out.stdout, b"42\n");
}

#[test]
fn a_dual_project_tests_its_library_without_leaking_private_symbols() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    ok(root, &["init", "dual"]);
    let dual = root.join("dual");
    fs::write(
        dual.join("src/main.vela"),
        "fn main() { assert false; return; }",
    )
    .unwrap();
    fs::write(
        dual.join("src/lib.vela"),
        "fn hidden() -> i64 { return 9; } pub fn get() -> i64 { return hidden(); }",
    )
    .unwrap();
    fs::create_dir(dual.join("tests")).unwrap();
    let path = dual.join("tests/public.vela");
    fs::write(&path, "fn main() { io::println(dual::get()); return; }").unwrap();
    assert_eq!(ok(&dual, &["test", "--locked"]).stdout, b"9\n");
    fs::write(
        &path,
        "fn main() {\n    io::println(dual::hidden());\n    return;\n}",
    )
    .unwrap();
    rejected(
        &dual,
        &["test", "--locked"],
        "tests/public.vela:2:17: error: function 'dual::hidden' is private",
    );
}

#[test]
fn missing_and_empty_test_directories_never_report_success() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    ok(root, &["init", "--lib", "calc"]);
    let calc = root.join("calc");
    let reason = "no tests found";
    rejected(&calc, &["test"], reason);
    fs::create_dir_all(calc.join("tests/nested")).unwrap();
    fs::write(calc.join("tests/notes.txt"), "info").unwrap();
    fs::write(calc.join("tests/nested/skip.vela"), "fn main() { return; }").unwrap();
    rejected(&calc, &["test", "--locked"], reason);
}
