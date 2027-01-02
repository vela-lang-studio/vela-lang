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

fn ok(dir: &Path, args: &[&str]) -> Output {
    let out = xeno(dir, args);
    assert!(out.status.success(), "{args:?}: {out:?}");
    out
}

fn report_text(out: &Output) -> String {
    // A displayed path can mix host separators with slashes from the manifest.
    String::from_utf8_lossy(&out.stderr).replace('\\', "/")
}

fn rejected(dir: &Path, args: &[&str], reason: &str) -> Output {
    let out = xeno(dir, args);
    assert_eq!(out.status.code(), Some(1), "{args:?}: {out:?}");
    let report = report_text(&out);
    assert!(
        report.contains(reason) && !report.contains(" passed"),
        "{report}"
    );
    out
}

fn library_with_tests(root: &Path) -> std::path::PathBuf {
    ok(root, &["init", "--lib", "calc"]);
    let calc = root.join("calc");
    fs::create_dir(calc.join("tests")).unwrap();
    calc
}

#[test]
fn a_library_test_calls_the_public_package_through_its_existing_lock() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let calc = library_with_tests(root);
    let before = fs::read(calc.join("Xeno.lock")).unwrap();
    fs::write(
        calc.join("tests/answer.xeno"),
        "fn main() { assert calc::answer() == 42; io::println(calc::answer()); return; }",
    )
    .unwrap();
    let out = ok(root, &["test", "calc", "--locked", "--offline"]);
    assert_eq!(out.stdout, b"42\n");
    let report = report_text(&out);
    assert!(
        report.contains("tests/answer.xeno") && report.contains("1 passed"),
        "{report}"
    );
    assert_eq!(before, fs::read(calc.join("Xeno.lock")).unwrap());
    assert!(!calc.join(".xeno").exists());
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
        app.join("src/main.xeno"),
        "pub fn hidden() -> i64 { return 9; } fn main() { assert false; return; }",
    )
    .unwrap();
    fs::create_dir(app.join("tests")).unwrap();
    let path = app.join("tests/check.xeno");
    fs::write(&path, "fn main() { assert app::hidden() == 9; return; }").unwrap();
    rejected(
        &app,
        &["test", "--locked"],
        "'app' is not a direct dependency",
    );
    fs::write(&path, "fn main() { io::println(units::answer()); return; }").unwrap();
    let out = ok(root, &["test", "app/Xeno.toml", "--locked"]);
    assert_eq!(out.stdout, b"42\n");
}

#[test]
fn a_dual_project_tests_its_library_without_leaking_private_symbols() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    ok(root, &["init", "dual"]);
    let dual = root.join("dual");
    fs::write(
        dual.join("src/main.xeno"),
        "fn main() { assert false; return; }",
    )
    .unwrap();
    fs::write(
        dual.join("src/lib.xeno"),
        "fn hidden() -> i64 { return 9; } pub fn get() -> i64 { return hidden(); }",
    )
    .unwrap();
    fs::create_dir(dual.join("tests")).unwrap();
    let path = dual.join("tests/public.xeno");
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
        "tests/public.xeno:2:17: error: function 'dual::hidden' is private",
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
    fs::write(calc.join("tests/nested/skip.xeno"), "fn main() { return; }").unwrap();
    rejected(&calc, &["test", "--locked"], reason);
}

#[test]
fn each_sorted_test_has_an_independent_main_and_all_compile_before_execution() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    ok(root, &["init", "app"]);
    let app = root.join("app");
    fs::create_dir(app.join("tests")).unwrap();
    let last = app.join("tests/z-last.xeno");
    fs::write(&last, "fn helper() { return; }").unwrap();
    fs::write(
        app.join("tests/a-first.xeno"),
        "fn helper() { io::println(11); return; } fn main() { helper(); return; }",
    )
    .unwrap();
    let out = rejected(
        &app,
        &["test"],
        "tests/z-last.xeno:1:1: error: missing main function",
    );
    assert!(out.stdout.is_empty(), "{out:?}");
    fs::write(
        &last,
        "fn helper() { io::println(22); return; } fn main() { helper(); return; }",
    )
    .unwrap();
    let out = ok(&app, &["test", "--locked"]);
    assert_eq!(out.stdout, b"11\n22\n");
    assert!(report_text(&out).contains("2 passed"));
}

#[test]
fn verified_tests_check_even_uncalled_helpers_before_running_any_test() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let calc = library_with_tests(root);
    fs::write(
        calc.join("tests/a.xeno"),
        "fn main() -> i64 { assert calc::answer() == 42; return 7; }",
    )
    .unwrap();
    let last = calc.join("tests/b.xeno");
    fs::write(
        &last,
        "fn main() { return; }\nfn unused() { assert false; return; }",
    )
    .unwrap();
    assert_eq!(ok(&calc, &["test"]).stdout, b"7\n");
    let args = ["test", "--verified", "--locked"];
    let out = rejected(
        &calc,
        &args,
        "tests/b.xeno:2:22: error: assertion obligation counterexample",
    );
    assert!(out.stdout.is_empty(), "{out:?}");
    assert!(!report_text(&out).contains("ok "));
    fs::write(&last, "fn main() { assert true; return; }").unwrap();
    let out = ok(&calc, &args);
    assert_eq!(out.stdout, b"7\n");
    let report = report_text(&out);
    assert!(
        report.contains("partial correctness") && report.contains("2 passed"),
        "{report}"
    );
}

#[test]
fn total_tests_require_termination_in_dependencies_and_report_the_selected_scope() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    ok(root, &["init", "--lib", "dep"]);
    let calc = library_with_tests(root);
    ok(&calc, &["add", "dep", "--path", "../dep"]);
    fs::write(
        calc.join("src/main.xeno"),
        "fn main() { assert false; return; }",
    )
    .unwrap();
    fs::write(
        calc.join("tests/math.xeno"),
        "fn main() -> i64 { return calc::answer(); }",
    )
    .unwrap();
    let dep = root.join("dep/src/lib.xeno");
    fs::write(
        &dep,
        r#"pub extern "C" fn unused() { while false {} return; }"#,
    )
    .unwrap();
    assert_eq!(ok(&calc, &["test", "--verified"]).stdout, b"42\n");
    let args = ["test", "--locked", "--total"];
    let out = rejected(&calc, &args, "missing loop decreases");
    let report = report_text(&out);
    assert!(
        out.stdout.is_empty()
            && report.contains("dep/src/lib.xeno")
            && report.contains("tests/math.xeno"),
        "{out:?}"
    );
    fs::write(
        &dep,
        r#"pub extern "C" fn unused() { while false decreases 0; {} return; }"#,
    )
    .unwrap();
    let out = ok(&calc, &args);
    assert_eq!(out.stdout, b"42\n");
    let report = report_text(&out);
    assert!(
        report.contains("total correctness")
            && report.contains("calc/src/lib.xeno")
            && !report.contains("main.xeno"),
        "{report}"
    );
}

#[test]
fn the_interpreter_and_jit_stop_at_the_first_trap_with_the_same_source_location() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let calc = library_with_tests(root);
    fs::write(
        calc.join("src/lib.xeno"),
        "pub fn checked() {\n    assert false;\n    return;\n}",
    )
    .unwrap();
    fs::write(
        calc.join("tests/a.xeno"),
        "fn main() { io::println(17); checked(); return; } fn checked() { calc::checked(); return; }",
    )
    .unwrap();
    fs::write(
        calc.join("tests/b.xeno"),
        "fn main() { io::println(23); return; }",
    )
    .unwrap();
    for args in [&["test"][..], &["test", "--jit", "--locked"]] {
        let out = rejected(
            &calc,
            args,
            "calc/src/lib.xeno:2:12: error: assertion failed",
        );
        let report = report_text(&out);
        assert!(
            report.contains("tests/a.xeno") && !report.contains("tests/b.xeno"),
            "{report}"
        );
        assert_eq!(out.stdout, b"17\n");
    }
    let out = Command::new(env!("CARGO_BIN_EXE_xeno"))
        .current_dir(&calc)
        .env("PATH", "")
        .args(["test", "--jit"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(
        out.stdout.is_empty() && report_text(&out).contains("Node.js Wasm JIT"),
        "{out:?}"
    );
}

const COMPILED_ENGINES: &[&str] = &[
    "--jit",
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    "--native",
];

#[test]
fn all_test_engines_call_verified_library_definitions_exported_to_c() {
    let tmp = tempfile::tempdir().unwrap();
    let calc = library_with_tests(tmp.path());
    fs::write(
        calc.join("src/lib.xeno"),
        r#"pub extern "C" fn value() -> i64 ensures result == 17; { return 17; }"#,
    )
    .unwrap();
    fs::write(
        calc.join("tests/check.xeno"),
        "fn main() -> i64 { assert calc::value() == 17; return calc::value(); }",
    )
    .unwrap();
    fs::write(
        calc.join("src/main.xeno"),
        "fn main(){assert false;return;}",
    )
    .unwrap();
    for args in [
        &["test", "--locked", "--total"][..],
        &["test", "--locked", "--total", "--jit"],
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        &["test", "--locked", "--total", "--native"],
    ] {
        let out = ok(&calc, args);
        assert_eq!(out.stdout, b"17\n");
        assert!(report_text(&out).contains("total correctness"));
    }
    fs::write(
        calc.join("tests/check.xeno"),
        r#"pub extern "C" fn probe() { return; } fn main() { return; }"#,
    )
    .unwrap();
    for &engine in COMPILED_ENGINES {
        let out = rejected(
            &calc,
            &["test", "--locked", "--total", engine],
            "C ABI exports",
        );
        let report = report_text(&out);
        assert!(
            report.contains("tests/check.xeno:1:19")
                && report.contains("interpreter")
                && report.contains("xeno build --emit obj")
                && out.stdout.is_empty(),
            "{report}"
        );
    }
}

#[test]
fn an_unused_c_import_in_the_last_test_prevents_the_first_test_from_running() {
    let tmp = tempfile::tempdir().unwrap();
    let calc = library_with_tests(tmp.path());
    fs::write(
        calc.join("src/lib.xeno"),
        r#"pub extern "C" fn answer() -> i64 { return 42; }"#,
    )
    .unwrap();
    fs::write(
        calc.join("tests/a.xeno"),
        "fn main() -> i64 { return calc::answer(); }",
    )
    .unwrap();
    fs::write(
        calc.join("tests/z.xeno"),
        r#"extern "C" fn unused(); fn main() { return; }"#,
    )
    .unwrap();
    for args in [
        &["test", "--locked"][..],
        &["test", "--locked", "--jit"],
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        &["test", "--locked", "--native"],
    ] {
        let out = rejected(&calc, args, "tests/z.xeno:1:15");
        let report = report_text(&out);
        assert!(out.stdout.is_empty() && !report.contains("ok "), "{out:?}");
    }
}

#[test]
fn c_imports_require_external_linkage_even_when_a_library_also_exports_functions() {
    let tmp = tempfile::tempdir().unwrap();
    let calc = library_with_tests(tmp.path());
    fs::write(
        calc.join("src/lib.xeno"),
        r#"pub extern "C" fn value() -> i64 { return external(); }
extern "C" fn external() -> i64;"#,
    )
    .unwrap();
    fs::write(
        calc.join("tests/check.xeno"),
        "fn main() -> i64 { return calc::value(); }",
    )
    .unwrap();
    rejected(
        &calc,
        &["test", "--locked"],
        "interpreter cannot execute programs with C imports",
    );
    rejected(
        &calc,
        &["test", "--locked", "--total"],
        "unsupported C import in verification",
    );
    for &engine in COMPILED_ENGINES {
        let out = rejected(&calc, &["test", "--locked", engine], "C ABI imports");
        let report = report_text(&out);
        assert!(
            report.contains("src/lib.xeno:2:15")
                && report.contains("xeno build --release --allow-ffi")
                && !report.contains("interpreter")
                && out.stdout.is_empty(),
            "{report}"
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn failed_output_points_to_the_test_entry_or_explicit_write() {
    let tmp = tempfile::tempdir().unwrap();
    let calc = library_with_tests(tmp.path());
    let test = calc.join("tests").join("aa.xeno");
    for (source, location) in [
        ("fn main() -> i64 { return 17; }", "1:4"),
        ("fn main() {\n    io::println(17);\n    return;\n}", "2:5"),
    ] {
        fs::write(&test, source).unwrap();
        for args in [
            &["test", "--locked"][..],
            &["test", "--jit", "--locked"],
            #[cfg(target_arch = "x86_64")]
            &["test", "--native", "--locked"],
        ] {
            let full = fs::OpenOptions::new()
                .write(true)
                .open("/dev/full")
                .unwrap();
            let out = Command::new(env!("CARGO_BIN_EXE_xeno"))
                .current_dir(&calc)
                .stdout(full)
                .args(args)
                .output()
                .unwrap();
            assert_eq!(out.status.code(), Some(1), "{args:?}: {out:?}");
            let report = report_text(&out);
            assert!(
                report.contains(&format!("{}:{location}: error:", test.display()))
                    && !report.contains(" passed"),
                "{args:?}: {report}"
            );
        }
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_tests_run_temporary_elf_files_and_translate_traps_to_source_locations() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let calc = library_with_tests(root);
    let scratch = root.join("scratch");
    fs::create_dir(&scratch).unwrap();
    let path = calc.join("tests/probe.xeno");
    fs::write(
        &path,
        "fn main() -> i64 { assert calc::answer() == 42; return 42; }",
    )
    .unwrap();
    let args = ["test", "--native", "--locked"];
    let out = Command::new(env!("CARGO_BIN_EXE_xeno"))
        .current_dir(&calc)
        .env("TMPDIR", &scratch)
        .env("PATH", "")
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"42\n");
    assert!(fs::read_dir(&scratch).unwrap().next().is_none());
    assert!(!calc.join(".xeno").exists());
    let out = ok(&calc, &["test", "--native", "--total"]);
    assert_eq!(out.stdout, b"42\n");
    fs::write(&path, "fn main() {\n    assert false;\n    return;\n}").unwrap();
    rejected(
        &calc,
        &args,
        "tests/probe.xeno:2:12: error: assertion failed",
    );
}

#[test]
fn test_only_accepts_project_inputs_and_rejects_invalid_modes_before_resolving() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    xeno::project::init(root, "app").unwrap();
    fs::write(root.join("invalid.xeno"), [0xff]).unwrap();
    for file in ["src/main.xeno", "invalid.xeno", "absent.xeno"] {
        rejected(
            root,
            &["test", file],
            "test requires a project directory or Xeno.toml",
        );
    }
    for options in [
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        ["--jit", "--native"],
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        ["--native", "--jit"],
        ["--jit", "--jit"],
        ["--total", "--total"],
        ["--verified", "--verified"],
        ["--lib", "--offline"],
        ["--release", "--offline"],
        ["--allow-ffi", "--offline"],
    ] {
        rejected(root, &["test", options[0], options[1]], "test option");
    }
    assert!(!root.join("Xeno.lock").exists());
}
