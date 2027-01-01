#![cfg(all(target_arch = "x86_64", target_os = "linux"))]

use std::{fs, process::Command};
use vela::certify;

const SOURCE: &str = include_str!("../proof/examples/remaining.vela");
const PROOF: &str = include_str!("../proof/examples/remaining.lean");

#[test]
fn returned_value_and_original_first_argument_are_both_available_to_the_caller() {
    let cert = certify(SOURCE, None).unwrap();
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("entry.o"), cert.object).unwrap();
    fs::write(
        dir.path().join("caller.c"),
        r#"
        #include <stdint.h>
        int64_t remaining(int64_t, int64_t);
        int main(void) {
            if (remaining(5, 8) != 0) return 1;
            if (remaining(12, 5) != 7) return 2;
            if (remaining(INT64_MAX, 1) != INT64_MAX - 1) return 3;
            if (remaining(0, INT64_MAX) != 0) return 4;
            return 0;
        }
        "#,
    )
    .unwrap();
    let output = Command::new("cc")
        .current_dir(dir.path())
        .args(["-std=c11", "-O2", "caller.c", "entry.o", "-o", "run"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let run = Command::new(dir.path().join("run")).status().unwrap();
    assert!(run.success(), "{run}");
}

#[test]
fn the_manual_contract_covers_the_computation_after_the_call() {
    let cert = certify(SOURCE, Some(PROOF)).unwrap();
    assert!(cert.lean.contains("Calls.Meets subject continuation"));
    assert!(
        cert.lean
            .contains("Calls.Certified subject text continuation")
    );
    let dir = tempfile::tempdir().unwrap();
    let checks = fs::read_to_string("proof/examples/remaining_scope.lean").unwrap();
    fs::write(dir.path().join("Checks.lean"), cert.lean + &checks).unwrap();
    let checked = Command::new("lean")
        .current_dir(dir.path())
        .args(["-DwarningAsError=true", "Checks.lean"])
        .output()
        .unwrap();
    let report = String::from_utf8_lossy(&checked.stdout);
    assert!(checked.status.success(), "{report}");
    for name in [
        "cannotIgnoreGrant",
        "cannotTrapAfterGrant",
        "cannotUseWeakGrant",
    ] {
        assert!(report.contains(&format!("'Vela.{name}'")), "{report}");
    }
    assert!(!report.contains("sorryAx"), "{report}");
}
