#![cfg(all(target_arch = "x86_64", target_os = "linux"))]

use std::{fs, process::Command};
use vela::certify;

const SOURCE: &str = include_str!("../proof/examples/tail_room.vela");
const PROOF: &str = include_str!("../proof/examples/tail_room.lean");

#[test]
fn automatic_call_passes_transformed_arguments_and_resumes_in_the_caller() {
    let cert = certify(SOURCE, None).unwrap();
    assert_eq!(cert.symbol, "tail_room");
    assert!(cert.lean.contains("Calls.Preserves subject text"));
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("room.o"), cert.object).unwrap();
    fs::write(
        dir.path().join("caller.c"),
        r#"
        #include <stdint.h>
        int64_t tail_room(int64_t, int64_t);
        int main(void) {
            if (tail_room(0, 1) != 0) return 1;
            if (tail_room(3, 29) != 25) return 2;
            if (tail_room(0, INT64_MAX) != INT64_MAX - 1) return 3;
            if (tail_room(INT64_MAX - 1, INT64_MAX) != 0) return 4;
            return 0;
        }
        "#,
    )
    .unwrap();
    let linked = Command::new("cc")
        .current_dir(dir.path())
        .args(["-std=c11", "-O2", "caller.c", "room.o", "-o", "run"])
        .output()
        .unwrap();
    assert!(linked.status.success(), "{linked:?}");
    let run = Command::new(dir.path().join("run")).status().unwrap();
    assert!(run.success(), "{run}");
}

#[test]
fn manual_call_links_the_leaf_contract_to_the_original_inputs() {
    let cert = certify(SOURCE, Some(PROOF)).unwrap();
    assert!(cert.lean.contains("Calls.Certified subject text"));
    assert!(cert.lean.contains("Calls.Meets subject"));
}

#[test]
fn changed_call_or_helper_cannot_reuse_the_same_contract() {
    let wrong_order = SOURCE.replace(
        "distance(capacity, used + 1)",
        "distance(used + 1, capacity)",
    );
    let err = certify(&wrong_order, None).unwrap_err();
    assert!(err.message.contains("precondition"), "{err:?}");

    let overflowing = SOURCE.replace(
        "distance(capacity, used + 1)",
        "distance(capacity, used + 2)",
    );
    let err = certify(&overflowing, None).unwrap_err();
    assert!(err.message.contains("integer overflow"), "{err:?}");

    for changed in [
        SOURCE.replace("return end - start;", "return end;"),
        SOURCE.replace("ensures result == end - start;", "ensures result >= 0;"),
    ] {
        let err = certify(&changed, Some(PROOF)).unwrap_err();
        assert!(err.message.contains("Lean certificate rejected"), "{err:?}");
    }
}
