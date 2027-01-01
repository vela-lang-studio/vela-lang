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

fn ok(dir: &Path, args: &[&str]) -> String {
    let out = vela(dir, args);
    assert!(out.status.success(), "{args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn library(dir: &Path, name: &str, version: &str, deps: &str) {
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(
        dir.join("Vela.toml"),
        format!("[package]\nname='{name}'\nversion='{version}'\n[dependencies]\n{deps}"),
    )
    .unwrap();
    fs::write(dir.join("src/lib.vela"), "pub fn answer()->i64{return 42;}").unwrap();
}

#[test]
fn adding_a_path_dependency_makes_it_callable_in_locked_mode() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    ok(root, &["init", "app"]);
    let app = root.join("app");
    library(&root.join("my lib"), "answers", "1.2.0", "");
    fs::write(
        app.join("src/main.vela"),
        "fn main()->i64{return answers::answer();}",
    )
    .unwrap();
    ok(
        &app,
        &["add", "answers", "--path", "../my lib", "--offline"],
    );
    let manifest = fs::read_to_string(app.join("Vela.toml")).unwrap();
    assert!(
        manifest.contains("answers = { path = \"../my lib\" }"),
        "{manifest}"
    );
    let lock = fs::read_to_string(app.join("Vela.lock")).unwrap();
    assert!(lock.contains("path:../my lib"), "{lock}");
    assert_eq!(ok(&app, &["run", "--locked"]), "42\n");
}
