use super::{compile_driver, run};
use std::fs;

#[test]
fn check_reports_the_source_coordinate_without_changing_the_byte_diagnostic() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let driver = compile_driver(root);
    let file = "诊断 test.xeno";
    let text = "fn main() {\r\n    io::print(\"层🌱\"); return }";
    fs::write(root.join(file), text).unwrap();
    let out = run(root, &driver, &["check", file]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let pos = text.find('}').unwrap();
    assert_eq!(
        out.stdout,
        format!("\n#error byte {pos} expected ;\n").as_bytes(),
        "{out:?}"
    );
    assert!(
        out.stderr.starts_with(format!("{file}:2:29\n").as_bytes()),
        "{out:?}"
    );
}

#[test]
fn check_resolves_the_exact_locked_library_even_with_three_matching_basenames() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let driver = compile_driver(root);
    let low = "pub fn amount() -> i64 { return 40; }";
    let mid = "pub fn value() -> i64 {\r\n    return low::amount() }";
    let top = "pub fn bill() -> i64 { return mid::value() + 2; }";
    for (dir, name, deps, text) in [
        ("app", "bill", "mid={path='tax'}", top),
        ("app/tax", "mid", "low={path='base'}", mid),
        ("app/tax/base", "low", "", low),
    ] {
        let path = root.join(dir);
        fs::create_dir_all(path.join("src")).unwrap();
        fs::write(
            path.join("Xeno.toml"),
            format!("[package]\nname='{name}'\nversion='1.0.0'\n[dependencies]\n{deps}\n"),
        )
        .unwrap();
        fs::write(path.join("src/lib.xeno"), text).unwrap();
    }
    fs::write(root.join("app/src/main.xeno"), "fn main(){return;}").unwrap();
    super::success(run(root, &driver, &["lock", "app"]));
    let lock = fs::read(root.join("app/Xeno.lock")).unwrap();
    let out = run(
        root,
        &driver,
        &["check", "app/Xeno.toml", "--lib", "--locked"],
    );
    let pos = low.len() + 1 + mid.find('}').unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert_eq!(
        out.stdout,
        format!("\n#error byte {pos} expected ;\n").as_bytes()
    );
    assert!(
        out.stderr.starts_with(b"app/tax/src/lib.xeno:2:26\n"),
        "{out:?}"
    );
    assert_eq!(fs::read(root.join("app/Xeno.lock")).unwrap(), lock);

    fs::rename(root.join("app/tax"), root.join("app/税\n\t#\\")).unwrap();
    let manifest = root.join("app/Xeno.toml");
    let text = fs::read_to_string(&manifest).unwrap();
    fs::write(&manifest, text.replace("'tax'", r#""\u7a0e\n\t#\\""#)).unwrap();
    fs::remove_file(root.join("app/Xeno.lock")).unwrap();
    super::success(run(root, &driver, &["lock", "app"]));
    let escaped = run(root, &driver, &["check", "app", "--lib", "--locked"]);
    assert_eq!(escaped.status.code(), Some(1), "{escaped:?}");
    assert_eq!(escaped.stdout, out.stdout);
    assert!(
        escaped
            .stderr
            .starts_with("app/税\\x0a\\x09#\\x5c/src/lib.xeno:2:26\n".as_bytes()),
        "{escaped:?}"
    );
}

#[test]
fn check_names_the_offending_source_for_frontend_errors_and_escapes_controls() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let driver = compile_driver(root);
    let file = "x\n\t\\.xeno";
    for (body, token, reason) in [
        (
            "return true;",
            "true",
            "return type mismatch (expected i64, found bool)",
        ),
        ("return missing;", "missing", "unknown local"),
        (
            "let a = vec::new(); let b = a; return vec::len(&a);",
            "&a);",
            "use of moved vector",
        ),
        ("return 13x;", "13x", "invalid integer literal"),
    ] {
        let text = format!("fn main() -> i64 {{\n\t{body}\n}}");
        fs::write(root.join(file), &text).unwrap();
        let out = run(root, &driver, &["check", file]);
        let pos = text.find(token).unwrap();
        let column = body.find(token).unwrap() + 2;
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert_eq!(
            out.stdout,
            format!("\n#error byte {pos} {reason}\n").as_bytes(),
            "{out:?}"
        );
        let expected = format!("x\\x0a\\x09\\x5c.xeno:2:{column}\n");
        assert!(out.stderr.starts_with(expected.as_bytes()), "{out:?}");
    }
}

#[test]
fn truncated_utf8_uses_the_precise_missing_byte_without_guessing_a_column() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let driver = compile_driver(root);
    fs::write(root.join("end.xeno"), b"//\r\n//\xe6\x96").unwrap();
    let out = run(root, &driver, &["check", "end.xeno"]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert_eq!(out.stdout, b"\n#error byte 8 invalid UTF-8\n");
    assert!(out.stderr.starts_with(b"end.xeno:byte 8\n"), "{out:?}");
}

#[test]
fn check_preserves_end_of_file_positions_and_reports_limits_in_the_current_entry() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let driver = compile_driver(root);
    let app = root.join("app");
    super::copy_project(std::path::Path::new("examples/offline"), &app);
    let selected = app.join("src/main.xeno");
    let library = app.join("scale/src/lib.xeno");
    let command = ["check", "app", "--locked"];
    let bad = "pub fn twice()->i64 {return units::base();\r\n";
    fs::write(&library, bad).unwrap();
    let out = run(root, &driver, &command);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(out.stdout.ends_with(b" expected }\n"), "{out:?}");
    assert!(
        out.stderr.starts_with(b"app/scale/src/lib.xeno:2:1\n"),
        "{out:?}"
    );
    fs::write(&library, format!("{bad}}}")).unwrap();
    for (text, reason, position) in [
        (String::new(), "missing main", "1:1"),
        (
            format!(
                "fn main(){{{}return;{}",
                "if true {".repeat(65),
                "}".repeat(66)
            ),
            "block nesting limit exceeded",
            "1:586",
        ),
        (
            "fn main()->i64{return mem::align_up(1,2)+missing;}".into(),
            "unknown local",
            "1:42",
        ),
    ] {
        fs::write(&selected, text).unwrap();
        let out = run(root, &driver, &command);
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert!(
            out.stdout.ends_with(format!(" {reason}\n").as_bytes()),
            "{out:?}"
        );
        assert!(
            out.stderr
                .starts_with(format!("app/src/main.xeno:{position}\n").as_bytes()),
            "{out:?}"
        );
    }
    let vendor = app.join("vendor/units/1.2.0/src/lib.xeno");
    fs::write(vendor, "pub fn base()->i64{return 24;}").unwrap();
    let out = run(root, &driver, &command);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(
        out.stdout
            .starts_with(b"#error project vendor checksum mismatch"),
        "{out:?}"
    );
    assert!(
        !String::from_utf8_lossy(&out.stderr).contains(".xeno:"),
        "{out:?}"
    );
}

#[test]
fn a_skipped_standard_module_keeps_its_span_without_misattributing_a_library_error() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let driver = compile_driver(dir);
    for folder in ["bootstrap", "std"] {
        super::copy_project(std::path::Path::new(folder), &dir.join(folder));
    }
    super::copy_compiler_resources(dir);
    fs::write(dir.join("std/mem.xeno"), "?").unwrap();
    super::success(run(
        dir,
        &driver,
        &["pack", "--driver", "-o", "broken.xeno"],
    ));
    super::success(run(dir, &driver, &["build", "broken.xeno", "-o", "broken"]));
    let user = "fn main()->i64{return mem::align_up(1,2);}";
    let start = user.len() + 2 + include_bytes!("../../std/math.xeno").len();
    fs::write(dir.join("user.xeno"), user).unwrap();
    let broken = dir.join("broken");
    let out = run(dir, &broken, &["check", "user.xeno"]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert_eq!(
        out.stdout,
        format!("\n#error byte {start} expected fn\n").as_bytes()
    );
    assert!(
        !String::from_utf8_lossy(&out.stderr).contains("user.xeno:"),
        "{out:?}"
    );
    let streamed = std::process::Command::new(&broken)
        .current_dir(dir)
        .stdin(fs::File::open(dir.join("user.xeno")).unwrap())
        .output()
        .unwrap();
    assert_eq!(streamed.status.code(), Some(1), "{streamed:?}");
    assert_eq!(streamed.stdout, out.stdout);
    assert_eq!(streamed.stderr, out.stderr);
}
