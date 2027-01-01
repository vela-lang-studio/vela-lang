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
        checked.status.success() && checked.stderr.is_empty(),
        "{}{}",
        String::from_utf8_lossy(&checked.stdout),
        String::from_utf8_lossy(&checked.stderr),
    );
    let report = String::from_utf8(checked.stdout).unwrap();
    let mut lines = report.lines();
    let mut names = vec![
        "Vela.object_correct",
        "Vela.Loop.countCorrect",
        "Vela.Loop.countBound",
        "Vela.Loop.returnWithCount",
        "Vela.Loop.countStable",
    ];
    if proof.is_some() {
        names.push("quotaBound");
    }
    for name in names {
        let line = lines.next().expect("missing theorem dependencies");
        let suffix = line
            .strip_prefix(&format!("'{name}' "))
            .unwrap_or_else(|| panic!("expected {name}: {line}"));
        if suffix != "does not depend on any axioms" {
            let list = suffix
                .strip_prefix("depends on axioms: [")
                .unwrap()
                .strip_suffix(']')
                .unwrap();
            for axiom in list.split(',') {
                assert!(
                    matches!(axiom.trim(), "propext" | "Classical.choice" | "Quot.sound"),
                    "{line}"
                );
            }
        }
    }
    assert!(lines.next().is_none(), "{report}");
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

example (s : CPU) (n k : Nat)
    (done : (Loop.countObject subject text s n).1 ≠ none) :
    Loop.countObject subject text s (n + k) = Loop.countObject subject text s n :=
  Loop.countStable subject text n k s done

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

#[test]
fn counted_loops_reject_incomplete_duplicate_and_untrusted_axiom_reports() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path();
    fs::write(path.join("src.vela"), SOURCE).unwrap();
    fs::write(
        path.join("proof.lean"),
        include_str!("../proof/examples/quota_grant.lean"),
    )
    .unwrap();
    let lean = path.join("lean");
    let reports = [
        "Vela.object_correct",
        "Vela.Loop.countCorrect",
        "Vela.Loop.countBound",
        "Vela.Loop.returnWithCount",
        "Vela.Loop.countStable",
    ]
    .map(|name| format!("echo \"'{name}' depends on axioms: [propext]\""));
    let all = reports.join("\n");
    for invalid in [
        reports[0].clone(),
        all.replace("countCorrect", "countBound"),
        all.replace(
            "countBound' depends on axioms: [propext]",
            "countBound' depends on axioms: [reviewAssumption]",
        ),
        format!("{all}\n{}", reports[4]),
    ] {
        fs::write(&lean, format!("#!/bin/sh\n{invalid}\n")).unwrap();
        fs::set_permissions(&lean, fs::Permissions::from_mode(0o755)).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_vela"))
            .current_dir(path)
            .env("PATH", path)
            .args([
                "build",
                "src.vela",
                "--emit",
                "certified-obj",
                "--proof",
                "proof.lean",
                "-o",
                "quota.o",
            ])
            .output()
            .unwrap();
        assert!(!out.status.success(), "{out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("Lean certificate rejected"),
            "{out:?}"
        );
        assert!(!path.join("quota.o").exists());
    }
}
