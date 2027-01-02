use std::process::Command;

pub fn packed() -> String {
    let output = Command::new("scripts/bootstrap-native-source.py")
        .arg("--interpreter")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}
