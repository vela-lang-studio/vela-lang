#![cfg(all(target_arch = "x86_64", target_os = "linux"))]

use std::{fs, process::Command};
use xeno::certify;

const SOURCE: &str = include_str!("../proof/examples/remaining.xeno");
const PROOF: &str = include_str!("../proof/examples/remaining.lean");

#[test]
fn returned_value_and_original_first_argument_are_both_available_to_the_caller() {
    let cert = certify(SOURCE, None).unwrap();
    run_c(
        &cert.object,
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
    );
}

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
    let run = Command::new(dir.path().join("run")).status().unwrap();
    assert!(run.success(), "{run}");
}

fn replay(proof: &str, checks: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("Checks.lean"), format!("{proof}\n{checks}")).unwrap();
    let checked = Command::new("lean")
        .current_dir(dir.path())
        .args(["-DwarningAsError=true", "Checks.lean"])
        .output()
        .unwrap();
    let report = String::from_utf8(checked.stdout).unwrap();
    assert!(checked.status.success(), "{report}");
    assert!(!report.contains("sorryAx"), "{report}");
    report
}

#[test]
fn the_manual_contract_covers_the_computation_after_the_call() {
    let cert = certify(SOURCE, Some(PROOF)).unwrap();
    assert!(cert.lean.contains("Calls.Meets subject continuation"));
    assert!(
        cert.lean
            .contains("Calls.Certified subject text continuation")
    );
    let checks = include_str!("../proof/examples/remaining_scope.lean");
    let report = replay(&cert.lean, checks);
    for name in [
        "cannotIgnoreGrant",
        "cannotTrapAfterGrant",
        "cannotUseWeakGrant",
    ] {
        let expected = format!("'Xeno.{name}' depends on axioms: [propext]");
        assert!(report.lines().any(|line| line == expected), "{report}");
    }
}

#[test]
fn updated_call_result_survives_conditional_writes_and_a_shared_return() {
    let source = r#"
        fn combine(x:i64,y:i64) -> i64
            ensures result == (x ^ y);
        { return x ^ y; }

        pub extern "C" fn route(a:i64,b:i64,c:i64,d:i64,e:i64,f:i64) -> i64 {
            let mut value = combine(b, a);
            let previous = value;
            if a < b { value = value ^ c; } else { value = value ^ d; }
            assert a >= b || (value ^ previous) == c;
            assert a < b || (value ^ previous) == d;
            return value ^ e ^ f;
        }
    "#;
    let cert = certify(source, None).unwrap();
    // The resumed caller dominates the bound, including both arms of the branch.
    replay(
        &cert.lean,
        r#"
        namespace Xeno
        set_option maxRecDepth 16384 in
        example : pushes subject.before = 9 ∧ subject.helper.stackWords = 3 ∧
            pushes (subject.after continuation) = 13 ∧ subject.stackWords continuation = 14 ∧
            objectStackWords = 14 ∧ subject.stackWords < objectStackWords :=
          by decide

        set_option maxRecDepth 16384 in
        theorem cannotOmitContinuation : ¬ Calls.Valid subject text := by
          intro valid
          have delta := congrArg Calls.Image.offset (Prod.mk.inj valid).2
          have bad : (Calls.read subject.layout text).offset ≠ (Calls.expected subject).offset := by decide
          exact bad delta
        end Xeno
        "#,
    );
    run_c(
        &cert.object,
        r#"
        #include <stdint.h>
        int64_t route(int64_t, int64_t, int64_t, int64_t, int64_t, int64_t);
        int main(void) {
            const int64_t cases[] = {INT64_MIN, -1, 0, 1, INT64_MAX};
            for (int i = 0; i < 5; ++i) {
                for (int j = 0; j < 5; ++j) {
                    int64_t a = cases[i], b = cases[j];
                    int64_t expected = a ^ b ^ (a < b ? 4 : 8) ^ 16 ^ 32;
                    if (route(a, b, 4, 8, 16, 32) != expected) return 1;
                }
            }
            return 0;
        }
        "#,
    );
}

#[test]
fn unsafe_or_incorrect_resumed_computations_produce_counterexamples() {
    for (calculation, reason) in [
        ("available / taken", "division by zero"),
        ("available + taken", "integer overflow"),
        ("request - taken", "postcondition"),
    ] {
        let changed = SOURCE.replace("available - taken", calculation);
        let err = certify(&changed, None).unwrap_err();
        assert!(err.message.contains(reason), "{err:?}");
        assert!(
            err.message.contains("counterexample in remaining("),
            "{err:?}"
        );
    }
    let changed = SOURCE.replace("available - taken", "request - taken");
    let err = certify(&changed, Some(PROOF)).unwrap_err();
    assert!(err.message.contains("Lean certificate rejected"), "{err:?}");
}

#[test]
fn a_binding_does_not_grant_another_call_or_an_unmodeled_loop() {
    let source = r#"
        fn first(x:i64) -> i64 { return x; }
        pub extern "C" fn outer(x:i64) -> i64 {
            let v = first(x);
            return v;
        }
    "#;
    for (body, reason) in [
        ("return first(v);", "unsupported certified expression"),
        (
            "while false { return x; } return v;",
            "unsupported certified function body",
        ),
        ("return math::abs(v);", "unsupported certified expression"),
    ] {
        let changed = source.replace("return v;", body);
        for term in [None, Some(PROOF)] {
            let err = certify(&changed, term).unwrap_err();
            assert!(err.message.contains(reason), "{err:?}");
        }
    }
    let imported = source.replace(
        "fn first(x:i64) -> i64 { return x; }",
        r#"extern "C" fn first(x:i64) -> i64;"#,
    );
    let err = certify(&imported, Some(PROOF)).unwrap_err();
    assert!(err.message.contains("function set"), "{err:?}");
    let deep = source.replace(
        "return v;",
        &format!("{} return v;", "assert true; ".repeat(255)),
    );
    let err = certify(&deep, Some(PROOF)).unwrap_err();
    assert!(
        err.message.contains("statement depth exceeds 256"),
        "{err:?}"
    );
}

#[test]
fn direct_call_replays_without_having_to_supply_a_continuation_or_an_expected_type() {
    let source = r#"
        fn forward(value:i64) -> i64 { return value; }
        pub extern "C" fn entry(x:i64) -> i64 { return forward(x); }
    "#;
    let cert = certify(source, None).unwrap();
    replay(
        &cert.lean,
        r#"
        namespace Xeno
        set_option maxRecDepth 16384 in
        #check Calls.translation subject text (by rfl)
        end Xeno
        "#,
    );
}
