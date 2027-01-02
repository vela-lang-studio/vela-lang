#![cfg(all(target_arch = "x86_64", target_os = "linux"))]

use std::{fs, process::Command};
use vela::certify;

const SOURCE: &str = include_str!("../proof/examples/advance_by.vela");
const PROOF: &str = include_str!("../proof/examples/advance_by.lean");

#[test]
fn a_hand_proof_covers_the_actual_two_word_frame_and_a_finite_return() {
    let cert = certify(SOURCE, Some(PROOF)).unwrap();
    let replay = cert.lean
        + r#"
open Vela
example : Distinct subject.locals.slots := subject.locals.distinct

example (x y : Loop.State subject) (id : Nat) (v : Word)
    (written : subject.locals.write id v x = some y) :
    subject.locals.view y = update (subject.locals.view x) id v :=
  subject.locals.writeView x y id v written

example (code : Loop.Code)
    (decoded : Loop.decodeAt text (span (Loop.compile subject).entry)
      (span (Loop.compile subject).cycle) = some code)
    (s t : CPU) (ra : Word) (stack : List Word)
    (ready : s.skip = 0) (frame : s.stack = ra :: stack)
    (reachable : Loop.Reaches code s t) :
    t.args = s.args ∧ t.r10 = s.r10 ∧ t.skip = 0 ∧
    ∃ consumed remaining : Word, t.stack = remaining :: consumed :: ra :: stack := by
  obtain ⟨args, saved, clear, x, placed⟩ :=
    Loop.actualHeaderRegisters subject text object_correct.1 code decoded s t ra stack
      ready frame reachable
  exact ⟨args, saved, clear, x.1, x.2, placed⟩

example (code : Loop.Code)
    (decoded : Loop.decodeAt text (span (Loop.compile subject).entry)
      (span (Loop.compile subject).cycle) = some code)
    (s t : CPU) (ra : Word) (stack : List Word)
    (ready : s.skip = 0) (frame : s.stack = ra :: stack)
    (entry : conditions s.args s.r10 subject.pre = some true)
    (reachable : Loop.Reaches code s t) :
    ∃ consumed remaining : Word, t.stack = remaining :: consumed :: ra :: stack ∧
      Loop.Visit subject s.args s.r10 (consumed, remaining) remaining.toInt.toNat := by
  obtain ⟨x, rank, placed, valid⟩ :=
    Loop.actualHeaderVisit object_correct decoded ready frame entry reachable
  obtain ⟨used, left⟩ := x
  have measure := valid.2
  simp [subject, Loop.single, update, eval] at measure
  exact ⟨used, left, placed, by simpa [measure] using valid⟩

example (a : Inputs) (s : CPU) (ra : Word) (stack : List Word)
    (pre : conditions a s.r10 subject.pre = some true) :
    ∃ v, Loop.runObject subject text {s with args := a, stack := ra :: stack, skip := 0}
       ((a .rsi).toInt.toNat + 1) = some (.returned v ra stack) ∧
       conditions a v subject.post = some true := by
  obtain ⟨x, rank, v, init, visit, returned⟩ :=
    Loop.returnWithin object_correct.1 object_correct.2.1 a s ra stack pre
  obtain ⟨used, remaining⟩ := x
  have bound : -2^63 ≤ (a .rsi).toInt ∧ (a .rsi).toInt < 2^63 :=
    ⟨BitVec.le_toInt (a .rsi), BitVec.toInt_lt⟩
  have same : checked (a .rsi).toInt = some (a .rsi) := by
    rw [checked, if_pos bound, BitVec.ofInt_toInt]
  simp [subject, Loop.single, update, eval, Op.eval, Bin.math, same] at init
  obtain ⟨_, rest⟩ := init
  obtain ⟨_, measure⟩ := visit
  simp [subject, Loop.single, update, eval] at measure
  have steps : (a .rsi).toInt.toNat = rank := by simp [rest, measure]
  rw [steps]
  exact ⟨v, returned⟩

set_option maxRecDepth 8192 in
example : subject.stackWords = 16 := by decide
"#;
    check_replay(replay);
}

const QUOTA: &str = include_str!("../proof/examples/quota_grant.vela");
const QUOTA_PROOF: &str = include_str!("../proof/examples/quota_grant.lean");

#[test]
fn a_conditional_contract_implies_the_exact_minimum_and_machine_return_bound() {
    let cert = certify(QUOTA, Some(QUOTA_PROOF)).unwrap();
    let replay = cert.lean
        + r#"
open Vela
example (a : Inputs) (s : CPU) (ra : Word) (stack : List Word)
    (pre : conditions a s.r10 subject.pre = some true) :
    ∃ v, Loop.runObject subject text {s with args := a, stack := ra :: stack, skip := 0}
        ((a .rdi).toInt.toNat + 1) = some (.returned v ra stack) ∧
      v.toInt = min (a .rdi).toInt (a .rsi).toInt := by
  obtain ⟨x, rank, v, init, visit, returned, post⟩ :=
    Loop.returnWithin object_correct.1 object_correct.2.1 a s ra stack pre
  obtain ⟨granted, pending⟩ := x
  simp [subject, eval] at init
  obtain ⟨_, rest⟩ := init
  have measure := visit.2
  simp [subject, Loop.single, update, eval] at measure
  have steps : (a .rdi).toInt.toNat = rank := by simp [rest, measure]
  rw [steps]
  refine ⟨v, returned, ?_⟩
  have zero (p : Prop) [Decidable p] :
      (if p then 1#64 else 0#64).toInt = 0 ↔ ¬ p := by
    split <;> rename_i h <;> simp [h]
  simp [subject, conditions, eval, Op.eval, CC.eval, zero] at post
  split at post
  · simp at post
  split at post
  · simp at post
  by_cases eq : v.toInt = (a .rdi).toInt
  · omega
  · simp [eq, zero] at post
    omega

set_option maxRecDepth 8192 in
example : subject.stackWords = 19 := by decide
"#;
    check_replay(replay);
}

fn check_replay(replay: String) {
    let directory = tempfile::tempdir().unwrap();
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

#[test]
fn a_stale_proof_cannot_justify_reversing_sequential_writes() {
    let changed = SOURCE.replace(
        "consumed = consumed + 1;\n        remaining = count - consumed;",
        "remaining = count - consumed;\n        consumed = consumed + 1;",
    );
    assert_ne!(changed, SOURCE);
    for (proof, reason) in [
        (None, "loop invariant preservation"),
        (Some(PROOF), "Lean certificate rejected"),
    ] {
        let error = certify(&changed, proof).unwrap_err();
        assert!(error.message.contains(reason), "{error:?}");
    }
}

#[test]
fn unsupported_loop_locals_are_reported_at_their_initializer_in_both_modes() {
    let source = SOURCE.replace("while remaining", "let flag = true; while remaining");
    for proof in [None, Some(PROOF)] {
        let error = certify(&source, proof).unwrap_err();
        assert!(
            error
                .message
                .contains("certified loop locals must be integers"),
            "{error:?}"
        );
        assert_eq!(error.offset, source.find("true"));
    }
}

#[test]
fn an_unsupported_statement_or_oversized_sequence_cannot_be_silently_dropped() {
    let update = "consumed = consumed + 1;";
    for (prefix, reason) in [
        (
            "assert remaining > 0;".into(),
            "unsupported certified loop body",
        ),
        (
            "consumed = consumed;".repeat(251),
            "certificate statement depth exceeds 256",
        ),
    ] {
        let source = SOURCE.replace(update, &format!("{prefix} {update}"));
        for proof in [None, Some(PROOF)] {
            let error = certify(&source, proof).unwrap_err();
            assert!(error.message.contains(reason), "{error:?}");
        }
    }
}

#[test]
fn conditional_failures_cannot_be_hidden_by_an_unchanged_other_arm() {
    for (source, reason) in [
        (
            QUOTA.replace("pending = 0;", "pending = pending;"),
            "loop decrease",
        ),
        (
            QUOTA.replace("granted + 1", "granted + 2"),
            "integer overflow",
        ),
    ] {
        let automatic = certify(&source, None).unwrap_err();
        assert!(automatic.message.contains(reason), "{automatic:?}");
        let manual = certify(&source, Some(QUOTA_PROOF)).unwrap_err();
        assert!(
            manual.message.contains("Lean certificate rejected"),
            "{manual:?}"
        );
    }
}

#[test]
fn both_arms_share_the_statement_limit_and_reject_unmodeled_control_flow() {
    let too_large = QUOTA
        .replace("granted = granted + 1;", &"granted = granted;".repeat(126))
        .replace("pending = 0;", &"pending = pending;".repeat(125));
    for (source, reason) in [
        (too_large, "certificate statement depth exceeds 256"),
        (
            QUOTA.replace("pending = 0;", "return granted;"),
            "unsupported certified loop body",
        ),
        (
            QUOTA.replace("pending = 0;", "let zero = 0; pending = zero;"),
            "unsupported certified loop body",
        ),
    ] {
        for proof in [None, Some(QUOTA_PROOF)] {
            let error = certify(&source, proof).unwrap_err();
            assert!(error.message.contains(reason), "{error:?}");
        }
    }
}

#[test]
fn both_branches_can_reach_the_shared_statement_limit() {
    let source = format!(
        r#"pub extern "C" fn consume(n: i64) -> i64
        requires n>=0;
        ensures result==0;
    {{
        let mut left=n;
        while left>0 invariant left>=0; decreases left; {{
            if left<10 {{ {} }} else {{ {} }}
            left=left-1;
        }}
        return left;
    }}"#,
        "left=left;".repeat(125),
        "left=left;".repeat(126)
    );
    certify(&source, None).unwrap();
}
