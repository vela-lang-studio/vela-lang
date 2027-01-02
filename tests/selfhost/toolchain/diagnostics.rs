use super::{Path, copy_project, fs, run, tools};

#[test]
fn run_reports_the_checked_file_without_changing_the_byte_diagnostic() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let tool = tools(root);
    let name = "路径\\\t test.xeno";
    let source = "fn main()->i64{\r\n\tlet text=\"层🌱\"; return absent;\r\n}";
    fs::write(root.join(name), source).unwrap();
    let pos = source.find("absent").unwrap();
    let out = run(root, &tool, &["run", name]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert_eq!(
        out.stdout,
        format!("\n#error byte {pos} unknown local\n").as_bytes()
    );
    assert!(
        out.stderr
            .starts_with("路径\\x5c\\x09 test.xeno:2:24\n".as_bytes()),
        "{out:?}"
    );
}

#[test]
fn run_locates_the_failed_dependency_before_execution() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let tool = tools(root);
    let app = root.join("app");
    copy_project(Path::new("examples/offline"), &app);
    let lock = fs::read(app.join("Xeno.lock")).unwrap();
    let dependency = "pub fn twice()->i64 {\r\n  return absent;\r\n}";
    fs::write(app.join("scale/src/lib.xeno"), dependency).unwrap();
    let units = fs::read(app.join("vendor/units/1.2.0/src/lib.xeno")).unwrap();
    let pos = units.len() + 1 + dependency.find("absent").unwrap();
    let out = run(
        root,
        &tool,
        &["run", "app/Xeno.toml", "--locked", "--offline"],
    );
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert_eq!(
        out.stdout,
        format!("\n#error byte {pos} unknown local\n").as_bytes()
    );
    assert!(
        out.stderr.starts_with(b"app/scale/src/lib.xeno:2:10\n"),
        "{out:?}"
    );
    assert_eq!(fs::read(app.join("Xeno.lock")).unwrap(), lock);
}
