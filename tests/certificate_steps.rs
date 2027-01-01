#![cfg(all(target_arch = "x86_64", target_os = "linux"))]

use std::{fs, process::Command};
use vela::certify;

const SOURCE: &str = include_str!("../proof/examples/quota_grant.vela");

fn replay(proof: Option<&str>, check: &str) {
    let cert = certify(SOURCE, proof).unwrap();
    let directory = tempfile::tempdir().unwrap();
    fs::write(directory.path().join("Steps.lean"), cert.lean + check).unwrap();
    let checked = Command::new("lean")
        .current_dir(directory.path())
        .args(["-DwarningAsError=true", "Steps.lean"])
        .output()
        .unwrap();
    assert!(
        checked.status.success(),
        "{}{}",
        String::from_utf8_lossy(&checked.stdout),
        String::from_utf8_lossy(&checked.stderr),
    );
}

#[test]
fn counting_decoded_instructions_preserves_each_observation() {
    replay(
        None,
        r#"
open Vela
example (s : CPU) (n : Nat) :
    (Loop.countObject subject text s n).1 = Loop.runObject subject text s n :=
  Loop.countCorrect subject text s n

set_option maxRecDepth 8192 in
example (s : CPU) (n : Nat) :
    (Loop.countObject subject text s n).2 ≤ 83 + 125 * n := by
  have bound := Loop.countBound subject text (Loop.compile subject) object_correct.1 s n
  have sizes : (Loop.compile subject).entry.length = 28 ∧
      (Loop.compile subject).cycle.length = 124 ∧ (Loop.compile subject).exit.length = 55 := by decide
  rw [Loop.Code.stepBound, sizes.1, sizes.2.1, sizes.2.2] at bound
  omega

-- Manual counts follow the JZ/JMP destinations in the disassembly.
def quotaCPU (request capacity : Word) : CPU where
  args
    | .rdi => request
    | .rsi => capacity
    | _ => 0
  rax := 0
  r10 := 0
  r11 := 0
  flags := flagsAfter 0 0
  stack := [42]
  skip := 0

def quotaSteps (request capacity : Word) (visits : Nat) : Nat :=
  (Loop.countObject subject text (quotaCPU request capacity) visits).2

set_option maxRecDepth 8192 in
example : [quotaSteps (-1) 0 0, quotaSteps 3 1 0, quotaSteps 0 0 1,
           quotaSteps 3 1 1, quotaSteps 1 2 2, quotaSteps 1 0 2, quotaSteps 3 1 4] =
          [12, 26, 140, 139, 266, 232, 345] := by decide
"#,
    );
}

#[test]
fn a_hand_contract_bounds_return_steps_as_a_function_of_the_request() {
    replay(
        Some(include_str!("../proof/examples/quota_grant.lean")),
        include_str!("../proof/examples/quota_steps.lean"),
    );
}
