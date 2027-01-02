use std::process::Command;

pub fn packed() -> String {
    let out = Command::new("scripts/bootstrap-native-source.py")
        .arg("--wasm")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}
