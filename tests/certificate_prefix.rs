#![cfg(all(target_arch = "x86_64", target_os = "linux"))]

use std::{fs, process::Command};
use vela::certify;

const SOURCE: &str = include_str!("../proof/examples/framed_size.vela");
const PROOF: &str = include_str!("../proof/examples/framed_size.lean");

fn run_c(object: &[u8], caller: &str) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("entry.o"), object).unwrap();
    fs::write(dir.path().join("caller.c"), caller).unwrap();
    let output = Command::new("cc")
        .current_dir(dir.path())
        .args(["-std=c11", "-O2", "caller.c", "entry.o", "-o", "run"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let status = Command::new(dir.path().join("run")).status().unwrap();
    assert!(status.success(), "{status}");
}

#[test]
fn a_checked_prefix_passes_its_updated_local_and_retains_it_across_the_call() {
    let cert = certify(SOURCE, None).unwrap();
    run_c(
        &cert.object,
        r#"
        #include <stdint.h>
        int64_t framed_size(int64_t, int64_t);
        int main(void) {
            if (framed_size(0, 0) != 8) return 1;
            if (framed_size(32, 6) != 52) return 2;
            if (framed_size(65535, 1020) != 67583) return 3;
            return 0;
        }
        "#,
    );
}

#[test]
fn manual_proof_covers_the_prefix_actuals_and_live_local_on_return() {
    let cert = certify(SOURCE, Some(PROOF)).unwrap();
    assert!(
        cert.lean
            .contains("Calls.Meets subject continuation prologue")
    );
    assert!(
        cert.lean
            .contains("Calls.Certified subject text continuation prologue")
    );
    assert!(
        cert.lean
            .contains("def objectStackWords : Nat := subject.stackWords continuation prologue")
    );
    let checks = include_str!("../proof/examples/framed_size_scope.lean");
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("Checks.lean"),
        format!("{}\n{checks}", cert.lean),
    )
    .unwrap();
    let replay = Command::new("lean")
        .current_dir(dir.path())
        .args(["-DwarningAsError=true", "Checks.lean"])
        .output()
        .unwrap();
    let report = String::from_utf8(replay.stdout).unwrap();
    assert!(replay.status.success(), "{report}");
    assert!(!report.contains("sorryAx"), "{report}");
    for name in [
        "cannotSkipAssertion",
        "cannotOverflowPrefix",
        "cannotPassStaleValue",
        "cannotForgetLocal",
    ] {
        let expected = format!("'Vela.{name}' depends on axioms: [propext]");
        assert!(report.lines().any(|line| line == expected), "{report}");
    }
}
