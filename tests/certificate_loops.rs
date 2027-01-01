#![cfg(all(target_arch = "x86_64", target_os = "linux"))]

use std::{fs, process::Command};
use vela::{certify, check_certificate};

const REMAINDER: &str = r#"pub extern "C" fn batch_remainder(n: i64, size: i64) -> i64
    requires n >= 0;
    requires size > 0;
    ensures result >= 0;
    ensures result < size;
{
    let mut left = n;
    while left >= size
        invariant left >= 0;
        decreases left;
    {
        left = left - size;
    }
    return left;
}
"#;

#[test]
fn a_certified_loop_executes_zero_or_many_rounds_and_returns_to_c() {
    let cert = certify(REMAINDER, None).unwrap();
    check_certificate(REMAINDER, &cert.object, None).unwrap();
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("batch.o"), cert.object).unwrap();
    fs::write(
        dir.path().join("caller.c"),
        r#"
        #include <stdint.h>
        int64_t batch_remainder(int64_t, int64_t);
        int main(void) {
            if (batch_remainder(0, 1) != 0) return 1;
            if (batch_remainder(1, INT64_MAX) != 1) return 2;
            if (batch_remainder(INT64_MAX, INT64_MAX) != 0) return 3;
            if (batch_remainder(INT64_MAX, INT64_MAX - 3) != 3) return 4;
            if (batch_remainder(1000003, 2) != 1) return 5;
            for (int64_t n = 0; n < 512; ++n)
                for (int64_t size = 1; size <= 32; ++size)
                    if (batch_remainder(n, size) != n % size) return 6;
            return 0;
        }
    "#,
    )
    .unwrap();
    let link = Command::new("cc")
        .current_dir(dir.path())
        .args(["-std=c11", "-O2", "caller.c", "batch.o", "-o", "run"])
        .output()
        .unwrap();
    assert!(
        link.status.success(),
        "{}",
        String::from_utf8_lossy(&link.stderr)
    );
    let status = Command::new("./run")
        .current_dir(dir.path())
        .status()
        .unwrap();
    assert!(status.success(), "{status}");
}

#[test]
fn a_handwritten_proof_establishes_exact_remainders_and_termination() {
    let source = include_str!("../proof/examples/remainder.vela");
    let proof = include_str!("../proof/examples/remainder.lean");
    let cert = certify(source, Some(proof)).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let replay = cert.lean
        + r#"
open Vela
example : Loop.StackBound subject text := object_correct.1.2.1
example : text.length ≤ subject.codeBound := object_correct.1.2.2.1
set_option maxRecDepth 8192 in
example : subject.stackWords = 16 := by decide
example (a : Inputs) (s : CPU) (ra : Word) (stack : List Word)
    (pre : conditions a s.r10 subject.pre = some true) :
    ∃ n v, Loop.runObject subject text {s with args := a, stack := ra :: stack, skip := 0} n =
        some (.returned v ra stack) ∧ conditions a v subject.post = some true :=
  object_correct.2.2 a s ra stack pre
"#;
    fs::write(directory.path().join("Replay.lean"), replay).unwrap();
    let checked = Command::new("lean")
        .current_dir(directory.path())
        .args(["-DwarningAsError=true", "Replay.lean"])
        .output()
        .unwrap();
    assert!(
        checked.status.success(),
        "{}",
        String::from_utf8_lossy(&checked.stdout)
    );
}
