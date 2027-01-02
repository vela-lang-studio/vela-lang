use std::{fs, process::Command};

#[test]
fn the_command_reports_its_package_version_without_opening_a_project() {
    for option in ["-V", "--version"] {
        let result = Command::new(env!("CARGO_BIN_EXE_xeno"))
            .arg(option)
            .current_dir(tempfile::tempdir().unwrap().path())
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        assert_eq!(
            result.stdout,
            concat!("xeno ", env!("CARGO_PKG_VERSION"), "\n").as_bytes()
        );
        assert!(result.stderr.is_empty());
    }
}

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

#[test]
fn building_during_migration_preserves_legacy_sources_and_manifests() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("sample.xeno"), "fn main() {return;}").unwrap();
    for name in ["Vela.lock", "Vela.toml", "module.vela"] {
        let file = dir.path().join(name);
        fs::write(&file, b"keep me").unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_xeno"))
            .current_dir(dir.path())
            .args(["build", "sample.xeno", "--emit", "wasm", "-o", name])
            .output()
            .unwrap();
        assert!(!result.status.success(), "{name}");
        assert!(
            String::from_utf8_lossy(&result.stderr).contains("refusing to overwrite"),
            "{result:?}"
        );
        assert_eq!(fs::read(file).unwrap(), b"keep me");
    }
}
