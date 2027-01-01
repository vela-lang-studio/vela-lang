#![cfg(all(target_arch = "x86_64", target_os = "linux"))]

use std::{fs, process::Command};
use vela::{certify, check_certificate};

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

fn replay(lean: &str, checks: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("Checks.lean"), format!("{lean}\n{checks}")).unwrap();
    let replay = Command::new("lean")
        .current_dir(dir.path())
        .args(["-DwarningAsError=true", "Checks.lean"])
        .output()
        .unwrap();
    let report = String::from_utf8(replay.stdout).unwrap();
    assert!(replay.status.success(), "{report}");
    assert!(!report.contains("sorryAx"), "{report}");
    report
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
    let stale = SOURCE.replace("header + 4", "header + 3");
    let error = check_certificate(&stale, &cert.object, Some(PROOF)).unwrap_err();
    assert!(
        error.message.contains("certified object mismatch"),
        "{error:?}"
    );
    let checks = include_str!("../proof/examples/framed_size_scope.lean");
    let report = replay(&cert.lean, checks);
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

#[test]
fn direct_call_reads_two_locals_after_saving_registers_and_earlier_arguments() {
    let source = r#"
        pub extern "C" fn route(a:i64,b:i64,c:i64,d:i64,e:i64,f:i64) -> i64 {
            let mut left = f;
            let mut right = a;
            left = left ^ d;
            right = right | e;
            assert (left ^ d) == f;
            return combine(right, b, c, f, left, d ^ right);
        }
        fn combine(u:i64,v:i64,w:i64,x:i64,y:i64,z:i64) -> i64 {
            return (u & v) ^ (w | x) ^ (y & ~z);
        }
    "#;
    let cert = certify(source, None).unwrap();
    replay(
        &cert.lean,
        r#"
        namespace Vela
        set_option maxRecDepth 16384 in
        example : prologue.depth = 2 ∧ pushes (subject.before prologue) = 20 ∧
            subject.helper.stackWords = 6 ∧ pushes (subject.after continuation prologue) = 0 ∧
            objectStackWords = 20 := by decide
        end Vela
        "#,
    );
    run_c(
        &cert.object,
        r#"
        #include <stdint.h>
        int64_t route(int64_t,int64_t,int64_t,int64_t,int64_t,int64_t);
        int main(void) {
            const int64_t input[] = {INT64_MIN, -17, 0, 41, INT64_MAX};
            for (int n = 0; n < 15625; ++n) {
                int64_t a = input[n % 5], b = input[n / 5 % 5], c = input[n / 25 % 5];
                int64_t d = input[n / 125 % 5], e = input[n / 625 % 5], f = input[n / 3125];
                int64_t expected = ((a|e) & b) ^ (c|f) ^ ((f^d) & ~(d^(a|e)));
                if (route(a,b,c,d,e,f) != expected) return 1;
            }
            return 0;
        }
        "#,
    );
}

#[test]
fn resumed_branches_read_and_write_integer_and_boolean_prefix_slots() {
    let source = r#"
        fn combine(x:i64, y:i64) -> i64 ensures result == (x ^ y); { return x ^ y; }

        pub extern "C" fn select_mask(a:i64, b:i64, c:i64) -> i64
            ensures a >= b || result == (a ^ b ^ c);
            ensures a < b || result == (b ^ c);
        {
            let mut toggle = a < b;
            let mut value = a;
            let mask = c;
            value = value ^ mask;
            let reply = combine(value, b);
            if toggle { value = reply ^ mask; } else { value = value ^ reply; }
            toggle = !toggle;
            assert toggle == (a >= b);
            return value ^ mask;
        }
    "#;
    let cert = certify(source, None).unwrap();
    replay(
        &cert.lean,
        r#"
        namespace Vela
        set_option maxRecDepth 16384 in
        example : prologue.depth = 4 ∧ pushes (subject.before prologue) = 15 ∧
            subject.helper.stackWords = 3 ∧ pushes (subject.after continuation prologue) = 14 ∧
            objectStackWords = 19 := by decide
        end Vela
        "#,
    );
    run_c(
        &cert.object,
        r#"
        #include <stdint.h>
        int64_t select_mask(int64_t,int64_t,int64_t);
        int main(void) {
            const int64_t input[] = {INT64_MIN, -17, 0, 41, INT64_MAX};
            for (int n = 0; n < 125; ++n) {
                int64_t a = input[n % 5], b = input[n / 5 % 5], c = input[n / 25];
                int64_t expected = (a < b ? a : 0) ^ b ^ c;
                if (select_mask(a,b,c) != expected) return 1;
            }
            return 0;
        }
        "#,
    );
}

#[test]
fn unsupported_prefix_statements_and_additional_calls_fail_in_both_modes() {
    let entry = r#"
        fn echo(x:i64) -> i64 { return x; }
        pub extern "C" fn call(x:i64) -> i64 {
            let mut y = x;
            return echo(y);
        }
    "#;
    for (action, reason) in [
        ("if x == 0 { y = 1; }", "unsupported certified call prefix"),
        (
            "while false { y = x; }",
            "unsupported certified call prefix",
        ),
        ("let narrow = u8(5);", "unsupported certified call prefix"),
        ("y = echo(x);", "unsupported certified expression"),
        ("assert echo(x) == x;", "unsupported certified expression"),
        ("let other = echo(y);", "unsupported certified expression"),
    ] {
        let source = entry.replace("return echo(y);", &format!("{action} return echo(y);"));
        for proof in [None, Some(PROOF)] {
            let error = certify(&source, proof).unwrap_err();
            assert!(error.message.contains(reason), "{action}: {error:?}");
        }
    }
}

#[test]
fn prefix_call_and_continuation_share_the_statement_limit() {
    for (count, ending) in [
        (256, "return echo(x);"),
        (255, "let v = echo(x); return v;"),
        (254, "let v = echo(x); assert v == x; return v;"),
    ] {
        let checks = "assert true; ".repeat(count);
        let source = format!(
            r#"
            fn echo(x:i64) -> i64 {{ return x; }}
            pub extern "C" fn call(x:i64) -> i64 {{ {checks} {ending} }}
        "#
        );
        for proof in [None, Some(PROOF)] {
            let error = certify(&source, proof).unwrap_err();
            assert!(
                error.message.contains("statement depth exceeds 256"),
                "{error:?}"
            );
        }
    }
}

#[test]
fn invalid_prefixes_and_stale_values_expose_the_failing_obligation() {
    for (old, new, reason) in [
        (
            "header + 4",
            "header + 9223372036854775807",
            "integer overflow",
        ),
        ("assert header <= 1024", "assert header < 1024", "assertion"),
        (
            "packet_size(payload, header)",
            "packet_size(header, payload)",
            "precondition",
        ),
        (
            "packet_size(payload, header)",
            "packet_size(payload, options)",
            "postcondition",
        ),
        (
            "return size + header",
            "return size + options",
            "postcondition",
        ),
    ] {
        let source = SOURCE.replace(old, new);
        let error = certify(&source, None).unwrap_err();
        assert!(error.message.contains(reason), "{new}: {error:?}");
        assert!(
            error.message.contains("counterexample in framed_size("),
            "{error:?}"
        );
    }
}

#[test]
fn the_original_hand_proof_cannot_sign_a_stale_argument() {
    let stale = SOURCE.replace(
        "packet_size(payload, header)",
        "packet_size(payload, options)",
    );
    let error = certify(&stale, Some(PROOF)).unwrap_err();
    assert!(
        error.message.contains("Lean certificate rejected"),
        "{error:?}"
    );
}
