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
    let result = vela(dir, args);
    assert!(result.status.success(), "{args:?}: {result:?}");
    result
}

#[test]
fn init_creates_a_locked_project_without_overwriting_existing_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    ok(root, &["init", "test-app"]);
    let project = root.join("test-app");
    let name = fs::read_to_string(project.join("Vela.toml")).unwrap();
    assert!(name.contains("name = \"test_app\""), "{name}");
    assert!(project.join("Vela.lock").is_file());
    let entry = project.join("src/main.vela");
    assert!(fs::read_to_string(&entry).unwrap().contains("return 42;"));
    fs::write(&entry, "preserve").unwrap();
    assert!(!vela(root, &["init", "test-app"]).status.success());
    assert_eq!(fs::read_to_string(entry).unwrap(), "preserve");
    ok(root, &["init", "--name", "custom", "folder"]);
    assert!(
        fs::read_to_string(root.join("folder/Vela.toml"))
            .unwrap()
            .contains("name = \"custom\"")
    );
}
#[test]
fn commands_resolve_a_project_from_the_current_directory_directory_or_manifest() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    ok(root, &["init", "demo"]);
    let project = root.join("demo");
    ok(root, &["check", "demo", "--locked"]);
    assert_eq!(ok(&project, &["run"]).stdout, b"42\n");
    ok(
        root,
        &[
            "verify",
            "--locked",
            "demo/Vela.toml",
            "--emit-smt",
            "demo.smt2",
        ],
    );
    assert!(root.join("demo.smt2").is_file());
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"));
    assert_eq!(
        ok(repo, &["run", "examples/offline", "--offline", "--locked"]).stdout,
        b"42\n"
    );
    fs::write(project.join("src/main.vela"), "fn main(){ return }").unwrap();
    let out = vela(&project, &["check", "--locked"]);
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("src/main.vela:1:"),
        "{out:?}"
    );
    assert!(
        !vela(&project, &["check", "src/main.vela", "--locked"])
            .status
            .success()
    );
}
