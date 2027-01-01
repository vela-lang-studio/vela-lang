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
