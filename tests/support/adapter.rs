use super::child;
use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

pub fn success(cmd: &mut Command) -> Vec<u8> {
    let out = child::output(cmd);
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    out.stdout
}

pub fn build_caller(dir: &Path, mode: &str) {
    let packed = success(Command::new("scripts/bootstrap-native-source.py").arg("--driver"));
    let driver = xeno::compile(std::str::from_utf8(&packed).unwrap()).unwrap();
    fs::write(dir.join("driver"), driver.emit_elf().unwrap()).unwrap();
    fs::set_permissions(dir.join("driver"), fs::Permissions::from_mode(0o700)).unwrap();
    success(
        Command::new("python3")
            .arg("tests/support/adapter_replay.py")
            .arg(mode)
            .arg(dir),
    );
}
