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

pub fn with_entry(driver: &str) -> String {
    let stream = include_str!("../../bootstrap/backends/wasm/stream.xeno");
    let library = include_str!("../../bootstrap/backends/wasm/library.xeno");
    let source = packed();
    assert_eq!(source.matches(stream).count(), 1);
    source.replacen(stream, &format!("{library}\n{driver}"), 1)
}
