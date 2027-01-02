#![cfg(all(target_arch = "x86_64", target_os = "linux"))]

use std::{fs, process::Command};
use xeno::{certify, check_certificate};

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
    run_caller(
        &cert.object,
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
    );
}

#[test]
fn an_increasing_loop_can_use_a_computed_distance_and_a_transformed_return() {
    let source = r#"pub extern "C" fn advance(low:i64,high:i64,tag:i64) -> i64
        requires 0 <= low;
        requires low <= high;
        ensures result == (high ^ tag);
    {
        let mut cursor = low;
        while cursor < high
            invariant low <= cursor && cursor <= high;
            decreases high - cursor;
        {
            cursor = cursor + 1;
        }
        return cursor ^ tag;
    }"#;
    let cert = certify(source, None).unwrap();
    run_caller(
        &cert.object,
        r#"
        #include <stdint.h>
        int64_t advance(int64_t, int64_t, int64_t);
        int main(void) {
            if (advance(0, 0, 91) != 91) return 1;
            if (advance(INT64_MAX - 2, INT64_MAX, INT64_MIN) != -1) return 2;
            if (advance(17, 12345, 37) != (12345 ^ 37)) return 3;
            return 0;
        }
    "#,
    );
    let changed = source.replace("decreases high - cursor;", "decreases (high - cursor) + 0;");
    let err = check_certificate(&changed, &cert.object, None).unwrap_err();
    assert!(err.message.contains("certified object mismatch"), "{err:?}");
}

fn run_caller(object: &[u8], caller: &str) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("cert.o"), object).unwrap();
    fs::write(dir.path().join("caller.c"), caller).unwrap();
    let link = Command::new("cc")
        .current_dir(dir.path())
        .args(["-std=c11", "-O2", "caller.c", "cert.o", "-o", "run"])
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
    let source = include_str!("../proof/examples/batch_remainder.xeno");
    let proof = include_str!("../proof/examples/batch_remainder.lean");
    let cert = certify(source, Some(proof)).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let replay = cert.lean
        + r#"
open Xeno
example : Loop.decodeAt [72,133,192,233,248,255,255,255,195] 0 3 =
    some ⟨[], [.test], [.ret]⟩ := by rfl
example : Loop.decodeAt [72,133,192,233,504,254,255,255,195] 0 3 = none := by rfl
example : Loop.decodeAt [72,133,192,233,249,255,255,255,195] 0 3 = none := by rfl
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

#[test]
fn the_automatic_certificate_requires_total_verification() {
    let stuck = REMAINDER.replace("left - size", "left");
    xeno::compile(&stuck).unwrap().verify().unwrap();
    let reason = certify(&stuck, None).unwrap_err();
    assert!(reason.message.contains("loop decrease"), "{reason:?}");
    assert_eq!(reason.offset, stuck.find("left;\n    {"));

    for (clause, replacement, diagnostic) in [
        ("invariant left >= 0;", "", "missing loop invariant"),
        ("decreases left;", "", "missing loop decreases"),
        ("decreases left;", "decreases -1;", "nonnegative measure"),
        ("decreases left;", "decreases 1 / left;", "division by zero"),
        (
            "invariant left >= 0;",
            "invariant left > 0;",
            "loop invariant initialization",
        ),
    ] {
        let source = REMAINDER.replace(clause, replacement);
        let err = certify(&source, None).unwrap_err();
        assert!(err.message.contains(diagnostic), "{source}\n{err:?}");
    }
}

#[test]
fn a_second_loop_is_rejected_before_any_partial_model_can_be_certified() {
    let source = REMAINDER.replace(
        "return left;",
        "while left > 0 invariant left >= 0; decreases left; { left = left - 1; } return left;",
    );
    for proof in [None, Some("by constructor")] {
        let error = certify(&source, proof).unwrap_err();
        assert!(
            error
                .message
                .contains("unsupported certified loop placement"),
            "{error:?}"
        );
        assert_eq!(error.offset, source.find("> 0 invariant"));
    }
}

#[test]
fn a_hand_proof_cannot_drop_the_ghost_decrease_or_repeat_the_same_state() {
    let source = include_str!("../proof/examples/batch_remainder.xeno");
    let proof = include_str!("../proof/examples/batch_remainder.lean");
    for changed in [
        source.replace("decreases left;", "decreases 0;"),
        source.replace("left = left - size;", "left = left;"),
    ] {
        let error = certify(&changed, Some(proof)).unwrap_err();
        assert!(
            error.message.contains("Lean certificate rejected"),
            "{error:?}"
        );
    }
}

#[test]
fn later_initializers_and_assignments_read_the_current_value_of_earlier_slots() {
    let source = include_str!("../proof/examples/advance_by.xeno");
    let cert = certify(source, None).unwrap();
    run_caller(
        &cert.object,
        r#"
        #include <stdint.h>
        int64_t advance_by(int64_t, int64_t);
        int main(void) {
            if (advance_by(INT64_MAX, 0) != INT64_MAX) return 1;
            if (advance_by(INT64_MAX - 1, 1) != INT64_MAX) return 2;
            if (advance_by(INT64_MIN, 13) != INT64_MIN + 13) return 3;
            if (advance_by(-90001, 100003) != 10002) return 4;
            for (int64_t start = -10; start <= 10; ++start)
                for (int64_t count = 0; count < 64; ++count)
                    if (advance_by(start, count) != start + count) return 5;
            return 0;
        }
    "#,
    );
}

#[test]
fn repeated_writes_use_current_values_and_keep_read_only_slots_intact() {
    let source = r#"pub extern "C" fn select_tag(n:i64, seed:i64, key:i64) -> i64
        requires n >= 0;
        ensures (n == 0 && result == seed) || (n > 0 && result == key);
    {
        let mask = key;
        let mut left = n;
        let mut tag = seed;
        let mut saved = tag;
        while left > 0
            invariant 0 <= left && left <= n;
            invariant (left == n && tag == seed) || (left < n && tag == mask);
            invariant saved == tag;
            decreases left;
        {
            tag = tag ^ mask;
            saved = saved ^ tag;
            tag = saved;
            left = left - 1;
        }
        return tag;
    }"#;
    let cert = certify(source, None).unwrap();
    run_caller(
        &cert.object,
        r#"
        #include <stdint.h>
        int64_t select_tag(int64_t, int64_t, int64_t);
        int main(void) {
            const int64_t tags[] = {INT64_MIN, -1, 0, 17, INT64_MAX};
            for (int64_t n = 0; n < 16; ++n)
                for (unsigned i = 0; i < 5; ++i)
                    for (unsigned j = 0; j < 5; ++j)
                        if (select_tag(n, tags[i], tags[j]) != (n ? tags[j] : tags[i])) return 1;
            return 0;
        }
    "#,
    );
}

#[test]
fn branches_reuse_the_current_slots_and_carry_writes_into_the_next_iteration() {
    let source = include_str!("../proof/examples/quota_grant.xeno");
    let cert = certify(source, None).unwrap();
    run_caller(
        &cert.object,
        r#"
        #include <stdint.h>
        int64_t quota_grant(int64_t, int64_t);
        int main(void) {
            if (quota_grant(INT64_MAX, 0) != 0) return 1;
            if (quota_grant(INT64_MAX, 23) != 23) return 2;
            if (quota_grant(100001, INT64_MAX) != 100001) return 3;
            for (int64_t request = 0; request < 64; ++request)
                for (int64_t cap = 0; cap < 64; ++cap)
                    if (quota_grant(request, cap) != (request < cap ? request : cap)) return 4;
            return 0;
        }
    "#,
    );
}

#[test]
fn nested_arms_and_an_omitted_else_share_the_following_updates() {
    let source = r#"pub extern "C" fn toggle(n: i64, seed: i64) -> i64
        requires n >= 0;
    {
        let mut left = n;
        let mut bits = seed;
        let mut mask = 0;
        while left > 0
            invariant left >= 0;
            decreases left;
        {
            if left == 1 {
                mask = 1;
            } else {
                mask = 2;
                if left > 2 { mask = 4; }
            }
            bits = bits ^ mask;
            left = left - 1;
        }
        return bits;
    }"#;
    let cert = certify(source, None).unwrap();
    run_caller(
        &cert.object,
        r#"
        #include <stdint.h>
        int64_t toggle(int64_t, int64_t);
        int main(void) {
            const int64_t seeds[] = {INT64_MIN, -1, 0, 27, INT64_MAX};
            for (int64_t n = 0; n < 256; ++n) {
                int64_t toggled = n == 0 ? 0 : n == 1 ? 1 : n % 2 ? 7 : 3;
                for (unsigned i = 0; i < sizeof(seeds) / sizeof(*seeds); ++i)
                    if (toggle(n, seeds[i]) != (seeds[i] ^ toggled)) return 1;
            }
            return 0;
        }
    "#,
    );
}
