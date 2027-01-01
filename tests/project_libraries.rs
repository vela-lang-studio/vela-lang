use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn vela(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vela"))
        .args(args)
        .current_dir(dir)
        .env("VELA_CACHE_DIR", dir.join(".test-cache"))
        .output()
        .unwrap()
}

fn ok(dir: &Path, args: &[&str]) -> Output {
    let out = vela(dir, args);
    assert!(out.status.success(), "{args:?}: {out:?}");
    out
}

#[test]
fn a_new_locked_library_is_ready_to_use_as_a_path_dependency() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    ok(root, &["init", "--lib", "my-lib"]);
    assert!(!root.join("my-lib/src/main.vela").exists());
    assert_eq!(
        ok(root, &["tree", "my-lib", "--locked"]).stdout,
        b"my_lib 0.1.0\n"
    );

    ok(root, &["init", "app"]);
    let app = root.join("app");
    ok(&app, &["add", "my_lib", "--path", "../my-lib"]);
    fs::write(
        app.join("src/main.vela"),
        "fn main() -> i64 { return my_lib::answer(); }",
    )
    .unwrap();
    assert_eq!(ok(&app, &["run", "--locked", "--offline"]).stdout, b"42\n");
}

#[test]
fn an_existing_library_can_manage_and_verify_its_own_locked_graph() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let lib = root.join("calc");
    fs::create_dir_all(lib.join("src")).unwrap();
    fs::write(
        lib.join("Vela.toml"),
        "[package]\nname='calc'\nversion='1.2.0'\n",
    )
    .unwrap();
    fs::write(
        lib.join("src/lib.vela"),
        "pub fn total() -> i64 ensures result == 43; { return units::answer() + 1; }",
    )
    .unwrap();
    ok(root, &["init", "base", "--lib", "--name", "units"]);
    ok(&lib, &["lock"]);
    let original = fs::read(lib.join("Vela.lock")).unwrap();
    ok(&lib, &["add", "units", "--path", "../base", "--offline"]);
    assert_eq!(
        ok(&lib, &["tree", "--locked"]).stdout,
        b"units 0.1.0\ncalc 1.2.0 -> units\n"
    );
    ok(&lib, &["check", "--locked"]);
    let proof = ok(root, &["verify", "calc/Vela.toml", "--total", "--locked"]);
    assert!(String::from_utf8_lossy(&proof.stdout).contains("total correctness"));
    ok(&lib, &["remove", "units"]);
    assert_eq!(fs::read(lib.join("Vela.lock")).unwrap(), original);
}

fn rejected(dir: &Path, args: &[&str], reason: &str) {
    let out = vela(dir, args);
    assert_eq!(out.status.code(), Some(1), "{args:?}: {out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains(reason),
        "{args:?}: {out:?}"
    );
}

#[test]
fn changing_an_application_to_a_library_never_reuses_its_cached_entry() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    ok(root, &["init", "demo"]);
    let build = ["build", "demo", "--locked", "--emit", "wasm"];
    ok(root, &build);
    fs::rename(
        root.join("demo/src/main.vela"),
        root.join("demo/src/lib.vela"),
    )
    .unwrap();
    rejected(
        root,
        &build,
        "src/lib.vela:1:4: error: a library cannot define main",
    );
}
