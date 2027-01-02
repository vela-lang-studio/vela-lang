#![cfg(all(target_arch = "x86_64", target_os = "linux"))]

use std::{fs, process::Command};
use vela::certify;

fn run_c(object: &[u8], source: &str) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("entry.o"), object).unwrap();
    fs::write(dir.path().join("caller.c"), source).unwrap();
    let output = Command::new("cc")
        .current_dir(dir.path())
        .args([
            "-std=c11", "-O2", "-Wall", "-Werror", "caller.c", "entry.o", "-o", "run",
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let status = Command::new(dir.path().join("run")).status().unwrap();
    assert!(status.success(), "{status}");
}

#[test]
fn full_width_unsigned_literals_and_logic_keep_the_high_bit_across_c() {
    let source = r#"
        pub extern "C" fn toggle(data:u64, mask:u64) -> u64
            ensures result == (((~data & mask) | (data & ~mask)) ^ u64(0x8000_0000_0000_0000));
        {
            let parity = data ^ mask;
            return parity ^ u64(0x8000_0000_0000_0000);
        }
    "#;
    let cert = certify(source, None).unwrap();
    run_c(
        &cert.object,
        r#"
        #include <stdint.h>
        uint64_t toggle(uint64_t, uint64_t);
        int main(void) {
            const uint64_t top = UINT64_C(1) << 63;
            if (toggle(0, 0) != top) return 1;
            if (toggle(top, UINT64_MAX) != UINT64_MAX) return 2;
            if (toggle(UINT64_MAX, 0) != INT64_MAX) return 3;
            if (toggle(UINT64_MAX, INT64_MAX) != 0) return 4;
            return 0;
        }
        "#,
    );
}

#[test]
fn both_modes_reject_aggregate_signatures_and_unmodeled_values_in_dead_branches() {
    for (source, reason) in [
        (
            r#"pub struct Tag { x:u8 } pub extern "C" fn f(x:Tag)->u64 {return u64(0);}"#,
            "certified parameters must be",
        ),
        (
            r#"pub struct Tag { x:u8 } pub extern "C" fn f(x:u8)->Tag {return Tag { x:x };}"#,
            "unsupported certified function",
        ),
        (
            r#"pub struct Tag { x:u8 } pub extern "C" fn f(x:u8)->i64 {if false && Tag {x:x}.x < u8(2) {return 1;} return 0;}"#,
            "unsupported certified expression",
        ),
        (
            r#"pub extern "C" fn f(x:u64)->u64 {if false && [u8(1),u8(2)][0] < u8(2) {return u64(0);} return x;}"#,
            "unsupported certified expression",
        ),
    ] {
        for proof in [None, Some("by decide")] {
            let error = certify(source, proof).unwrap_err();
            assert!(error.message.contains(reason), "{error:?}");
        }
    }
}

#[test]
fn a_nested_conversion_checks_the_inner_range_even_if_the_outer_type_matches() {
    let source = r#"pub extern "C" fn f(x:u64)->u64 {return u64(i64(x));}"#;
    let error = certify(source, None).unwrap_err();
    assert_eq!(error.offset, source.find("i64(x)"));
    assert!(
        error
            .message
            .contains("integer overflow obligation counterexample"),
        "{error:?}"
    );
    let error = certify(source, Some("by decide")).unwrap_err();
    assert!(
        error.message.contains("Lean certificate rejected"),
        "{error:?}"
    );
}

const CAP: &str = include_str!("../proof/examples/cap_size.vela");

#[test]
fn unsigned_comparisons_order_both_halves_of_the_word_as_c_does() {
    let cert = certify(CAP, None).unwrap();
    run_c(
        &cert.object,
        r#"
        #include <stdint.h>
        uint64_t cap_size(uint64_t, uint64_t);
        int main(void) {
            const uint64_t values[] = {0, 1, INT64_MAX, UINT64_C(1)<<63, UINT64_MAX-1, UINT64_MAX};
            for (unsigned i = 0; i < 6; ++i)
                for (unsigned j = 0; j < 6; ++j)
                    if (cap_size(values[i], values[j]) != values[i < j ? i : j]) return 1;
            return 0;
        }
        "#,
    );
}

#[path = "support/axioms.rs"]
mod axioms;

const PROOF: &str = include_str!("../proof/examples/cap_size.lean");

fn replay(lean: &str, checks: &str, names: &[&str]) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("Checks.lean"), format!("{lean}\n{checks}")).unwrap();
    let checked = Command::new("lean")
        .current_dir(dir.path())
        .args(["-DwarningAsError=true", "Checks.lean"])
        .output()
        .unwrap();
    axioms::check(checked, names);
}

#[test]
fn hand_proof_covers_all_unsigned_values_and_rejects_signed_substitutions() {
    let cert = certify(CAP, Some(PROOF)).unwrap();
    let checks = include_str!("../proof/examples/cap_size_scope.lean");
    replay(
        &cert.lean,
        checks,
        &[
            "Vela.object_correct",
            "Vela.cannotCompareSigned",
            "Vela.cannotAssertSignedBound",
        ],
    );
}

#[test]
fn unsigned_shifts_zero_fill_and_check_the_entire_signed_count() {
    let source = r#"
        pub extern "C" fn fold_bits(x:u64, n:i64, y:u64, mask:u64) -> u64
            requires 0 <= n;
            requires n < 64;
            ensures result == (((x >> n) | (y << n)) ^ mask);
        { return ((x >> n) | (y << n)) ^ mask; }
    "#;
    let cert = certify(source, None).unwrap();
    run_c(
        &cert.object,
        r#"
        #include <stdint.h>
        uint64_t fold_bits(uint64_t, int64_t, uint64_t, uint64_t);
        int main(void) {
            uint64_t mask = UINT64_C(0x5566778899aabbcc);
            for (int64_t n = 0; n < 64; ++n) {
                uint64_t x = UINT64_MAX, y = UINT64_C(0x8000000000000001);
                if (fold_bits(x,n,y,mask) != (((x >> n) | (y << n)) ^ mask)) return 1;
            }
            if (fold_bits(UINT64_MAX,63,0,0) != 1) return 2;
            if (fold_bits(0,63,UINT64_MAX,0) != (UINT64_C(1) << 63)) return 3;
            return 0;
        }
        "#,
    );
    for weakened in ["requires n < 64;", "requires 0 <= n;"] {
        let invalid = source.replace(weakened, "");
        let error = certify(&invalid, None).unwrap_err();
        assert!(
            error.message.contains("shift count out of range"),
            "{error:?}"
        );
    }
}

const WINDOW: &str = include_str!("../proof/examples/window_end.vela");

#[test]
fn checked_unsigned_arithmetic_crosses_the_sign_bit_and_restores_rdx() {
    let cert = certify(WINDOW, None).unwrap();
    run_c(
        &cert.object,
        r#"
        #include <stdint.h>
        uint64_t window_end(uint64_t, uint64_t, uint64_t);
        int main(void) {
            const uint64_t top = UINT64_C(1)<<63;
            if (window_end(1, INT64_MAX, 1) != UINT64_MAX-1) return 1;
            if (window_end(top, 0, 1) != INT64_MAX) return 2;
            if (window_end(UINT64_MAX, 0, top) != INT64_MAX) return 3;
            if (window_end(0, top / 2, 0) != top) return 4;
            if (window_end(top-1, 1, 1) != top) return 5;
            return 0;
        }
        "#,
    );
}

#[test]
fn unsigned_add_subtract_multiply_and_negate_are_checked_instead_of_wrapping() {
    for expression in ["x + u64(1)", "x - u64(1)", "x * u64(2)", "-x"] {
        let source = format!(r#"pub extern "C" fn op(x:u64)->u64 {{ return {expression}; }}"#);
        let error = certify(&source, None).unwrap_err();
        assert!(
            error
                .message
                .contains("integer overflow obligation counterexample in op("),
            "{expression}: {error:?}"
        );
    }
    let zero = r#"pub extern "C" fn neg(x:u64)->u64 requires x == u64(0); { return -x; }"#;
    run_c(
        &certify(zero, None).unwrap().object,
        "#include <stdint.h>\nuint64_t neg(uint64_t); int main(void){ return neg(0) != 0; }",
    );
}

#[test]
fn manual_window_proof_cross_checks_multiplication_and_shift_without_wrapping() {
    let proof = include_str!("../proof/examples/window_end.lean");
    let cert = certify(WINDOW, Some(proof)).unwrap();
    replay(
        &cert.lean,
        include_str!("../proof/examples/window_end_scope.lean"),
        &[
            "Vela.object_correct",
            "Vela.cannotUseSignedOverflow",
            "Vela.cannotUseSignedSubtract",
            "Vela.cannotOmitProductBound",
            "Vela.cannotOmitOffsetBound",
            "Vela.cannotOmitTrimBound",
        ],
    );
}

#[test]
fn unsigned_division_uses_a_zero_high_word_and_restores_the_third_argument() {
    let source = r#"
        pub extern "C" fn divide(x:u64, d:u64, tag:u64) -> u64
            requires d != u64(0);
        {
            let quotient = x / d;
            let remainder = x % d;
            if tag == u64(0) { return quotient; }
            return remainder ^ tag;
        }
    "#;
    let cert = certify(source, None).unwrap();
    run_c(
        &cert.object,
        r#"
        #include <stdint.h>
        uint64_t divide(uint64_t, uint64_t, uint64_t);
        int main(void) {
            const uint64_t values[] = {0, 1, 2, 3, INT64_MAX, UINT64_C(1)<<63, UINT64_MAX-1, UINT64_MAX};
            uint64_t tag = UINT64_C(0xdeadbeefface7700);
            for (unsigned i = 0; i < 8; ++i)
                for (unsigned j = 1; j < 8; ++j) {
                    uint64_t x = values[i], d = values[j];
                    if (divide(x, d, 0) != x / d) return 1;
                    if (divide(x, d, tag) != ((x % d) ^ tag)) return 2;
                }
            return 0;
        }
        "#,
    );
    for op in ["/", "%"] {
        let bad = format!(r#"pub extern "C" fn bad(x:u64, d:u64)->u64 {{ return x {op} d; }}"#);
        let error = certify(&bad, None).unwrap_err();
        assert!(
            error.message.contains("division by zero") && error.message.contains("d=0"),
            "{error:?}"
        );
    }
}

#[test]
fn local_call_preserves_a_high_bit_prefix_slot_across_mixed_arguments() {
    let source = r#"
        fn shift_right(n:i64, value:u64) -> u64
            requires 0 <= n && n < 64;
            ensures result == (value >> n);
        { return value >> n; }

        pub extern "C" fn fold(x:u64, mask:u64, n:i64) -> u64
            requires 0 <= n && n < 64;
            ensures result == (((x ^ mask) >> n) ^ (x ^ mask));
        {
            let mut bits = x;
            bits = bits ^ mask;
            assert (bits ^ mask) == x;
            let shifted = shift_right(n, bits);
            return shifted ^ bits;
        }
    "#;
    run_c(
        &certify(source, None).unwrap().object,
        r#"
        #include <stdint.h>
        uint64_t fold(uint64_t, uint64_t, int64_t);
        int main(void) {
            const uint64_t top = UINT64_C(1)<<63;
            for (int64_t n = 0; n < 64; ++n) {
                if (fold(0,top,n) != (top ^ (top >> n))) return 1;
                if (fold(INT64_MAX,top,n) != ~(UINT64_MAX >> n)) return 2;
            }
            return 0;
        }
        "#,
    );
}

#[test]
fn counted_loop_shifts_unsigned_state_with_a_signed_decreasing_measure() {
    let source = r#"
        pub extern "C" fn discard(x:u64, n:i64) -> u64
            requires 0 <= n && n < 64;
            ensures result == (x >> n);
        {
            let mut remaining = n;
            let mut bits = x;
            while remaining > 0
                invariant 0 <= remaining && remaining <= n;
                invariant bits == (x >> (n - remaining));
                decreases remaining;
            {
                bits = bits >> 1;
                remaining = remaining - 1;
            }
            return bits;
        }
    "#;
    let cert = certify(source, None).unwrap();
    replay(
        &cert.lean,
        "",
        &[
            "Vela.object_correct",
            "Vela.Loop.countCorrect",
            "Vela.Loop.countBound",
            "Vela.Loop.returnWithCount",
            "Vela.Loop.countStable",
        ],
    );
    run_c(
        &cert.object,
        r#"
        #include <stdint.h>
        uint64_t discard(uint64_t, int64_t);
        int main(void) {
            const uint64_t word = UINT64_C(0x8111223344556677);
            for (int64_t n = 0; n < 64; ++n) {
                if (discard(word, n) != word >> n) return 1;
                if (discard(UINT64_MAX, n) != UINT64_MAX >> n) return 2;
            }
            return 0;
        }
        "#,
    );
}

#[test]
fn signed_status_uses_each_operands_declared_order_in_a_mixed_abi() {
    let source = r#"
        pub extern "C" fn compare_status(size:u64, cap:u64, bias:i64) -> i64
            ensures bias >= 0 || result == -1;
            ensures bias < 0 || size <= cap || result == 1;
            ensures bias < 0 || size > cap || result == 0;
        {
            if bias < 0 { return -1; }
            if size > cap { return 1; }
            return 0;
        }
    "#;
    run_c(
        &certify(source, None).unwrap().object,
        r#"
        #include <stdint.h>
        int64_t compare_status(uint64_t, uint64_t, int64_t);
        int main(void) {
            if (compare_status(UINT64_MAX, 0, 0) != 1) return 1;
            if (compare_status(1, UINT64_MAX, 0) != 0) return 2;
            if (compare_status(UINT64_MAX, 0, INT64_MIN) != -1) return 3;
            return 0;
        }
        "#,
    );
}
