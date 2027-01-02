use std::{fs, process::Command};

#[test]
fn the_installed_command_scaffolds_and_builds_a_project_using_the_advertised_names() {
    let dir = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        let result = Command::new(env!("CARGO_BIN_EXE_xeno"))
            .current_dir(dir.path())
            .env("XENO_CACHE_DIR", dir.path().join("cache"))
            .args(args)
            .output()
            .unwrap();
        assert!(result.status.success(), "{args:?}: {result:?}");
        String::from_utf8(result.stdout).unwrap()
    };
    let help = run(&["--help"]);
    for marker in ["xeno init", "xeno build", "file.xeno", "Xeno.toml"] {
        assert!(help.contains(marker), "{help}");
    }
    run(&["init", "counter"]);
    let project = dir.path().join("counter");
    for file in ["Xeno.toml", "Xeno.lock", "src/main.xeno"] {
        assert!(project.join(file).is_file(), "{file}");
    }
    let lock = fs::read(project.join("Xeno.lock")).unwrap();
    assert_eq!(
        run(&["run", "counter/Xeno.toml", "--locked", "--offline"]),
        "42\n"
    );
    run(&[
        "build",
        "counter",
        "--locked",
        "--offline",
        "--emit",
        "wasm",
    ]);
    assert!(project.join(".xeno/counter.wasm").is_file());
    assert_eq!(fs::read(project.join("Xeno.lock")).unwrap(), lock);
}
