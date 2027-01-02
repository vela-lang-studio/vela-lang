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
fn byte_input_ignores_all_unused_register_bits() {
    let src = r#"pub extern "C" fn echo_byte(x:u8) -> u8
        ensures result == x;
    { return x; }"#;
    run_c(
        &certify(src, None).unwrap().object,
        r#"
        #include <stdint.h>
        uint8_t echo_byte(uint8_t);
        uint64_t dirty(uint64_t);
        __asm__(".text\n dirty: jmp echo_byte\n");
        int main(void) {
            for (uint64_t x = 0; x < 256; x++) {
                if (echo_byte(x) != x) return 1;
                if (dirty(x | UINT64_C(0xffffffffffffff00)) != x) return 2;
                if (dirty(x | UINT64_C(0x8080808080808000)) != x) return 3;
            }
            return 0;
        }
        "#,
    );
}

const BE16: &str = include_str!("../proof/examples/be16.vela");

#[test]
fn big_endian_fields_match_all_byte_pairs_with_dirty_high_bits() {
    run_c(
        &certify(BE16, None).unwrap().object,
        r#"
        #include <stdint.h>
        uint16_t be16(uint8_t, uint8_t);
        uint64_t dirty(uint64_t, uint64_t);
        __asm__(".text\n dirty: jmp be16\n");
        int main(void) {
            for (uint64_t n = 0; n <= UINT16_MAX; n++) {
                uint64_t hi = n / 256, lo = n % 256;
                if (be16(hi, lo) != n) return 1;
                if (dirty(hi | UINT64_C(0x800000000000ff00),
                          lo | UINT64_C(0xffffffffffffff00)) != n) return 2;
            }
            return 0;
        }
        "#,
    );
}

#[path = "support/axioms.rs"]
mod axioms;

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
fn big_endian_hand_proof_covers_all_raw_register_inputs() {
    let cert = certify(BE16, Some(include_str!("../proof/examples/be16.lean"))).unwrap();
    replay(
        &cert.lean,
        include_str!("../proof/examples/be16_scope.lean"),
        &[
            "Vela.object_correct",
            "Vela.be16Packed",
            "Vela.cannotReadMoreThanAByte",
            "Vela.cannotUseByteShiftLimit",
        ],
    );
}

const OCTET: &str = include_str!("../proof/examples/checked_octet.vela");

#[test]
fn narrowing_requires_a_proven_range_and_traps_outside_it() {
    let cert = certify(OCTET, None).unwrap();
    run_c(
        &cert.object,
        r#"
        #include <stdint.h>
        #include <signal.h>
        #include <stdlib.h>
        uint8_t checked_octet(uint16_t);
        static void caught(int n) { _Exit(n == SIGILL ? 0 : 2); }
        int main(void) {
            for (unsigned n = 0; n <= UINT8_MAX; ++n)
                if (checked_octet(n) != n) return 1;
            if (signal(SIGILL, caught) == SIG_ERR) return 3;
            checked_octet(256);
            return 4;
        }
        "#,
    );
    let invalid = OCTET.replace("requires value <= u16(255);", "requires value == u16(256);");
    let error = certify(&invalid, None).unwrap_err();
    assert!(
        error.message.contains("integer overflow") && error.message.contains("value=256"),
        "{error:?}"
    );
}

#[test]
fn checked_narrowing_has_a_manual_proof_and_an_independent_counterexample() {
    let proof = include_str!("../proof/examples/checked_octet.lean");
    let cert = certify(OCTET, Some(proof)).unwrap();
    replay(
        &cert.lean,
        include_str!("../proof/examples/checked_octet_scope.lean"),
        &[
            "Vela.object_correct",
            "Vela.checkedOctetRejectsOverflow",
            "Vela.cannotIgnoreUpperByte",
        ],
    );
}

const SUM: &str = include_str!("../proof/examples/field_sum.vela");

#[test]
fn six_narrow_registers_ignore_dirty_padding_and_extend_by_signedness() {
    run_c(
        &certify(SUM, None).unwrap().object,
        r#"
        #include <stdint.h>
        int64_t field_sum(int8_t,uint8_t,int16_t,uint16_t,int32_t,uint32_t);
        int64_t dirty(uint64_t,uint64_t,uint64_t,uint64_t,uint64_t,uint64_t);
        __asm__(".text\n dirty: jmp field_sum\n");
        int main(void) {
            if (field_sum(INT8_MIN,0,INT16_MIN,0,INT32_MIN,0) != -2147516544LL) return 1;
            if (field_sum(INT8_MAX,UINT8_MAX,INT16_MAX,UINT16_MAX,INT32_MAX,UINT32_MAX)
                != 6442549626LL) return 2;
            uint64_t top = UINT64_C(0x8080808000000000);
            for (int64_t x = -128; x < 128; ++x) {
                int64_t w = x * 256, z = x * 16777216;
                int64_t ans = x + (x + 128) + w + (w + 32768) + z + (z + 2147483648LL);
                if (field_sum(x,x+128,w,w+32768,z,z+2147483648LL) != ans) return 3;
                if (dirty(top | (uint8_t)x, top | (x+128), top | (uint16_t)w,
                          top | (w+32768), top | (uint32_t)z, top | (z+2147483648LL)) != ans) return 4;
            }
            return 0;
        }
        "#,
    );
}

#[test]
fn mixed_width_hand_proof_establishes_the_complete_sum_range() {
    let proof = include_str!("../proof/examples/field_sum.lean");
    let cert = certify(SUM, Some(proof)).unwrap();
    replay(
        &cert.lean,
        include_str!("../proof/examples/field_sum_scope.lean"),
        &["Vela.object_correct", "Vela.cannotSignExtendOneMoreByte"],
    );
}

#[test]
fn arithmetic_checks_the_inner_width_before_widening_the_result() {
    for expression in [
        "u8(255) + u8(1)",
        "u16(0) - u16(1)",
        "u32(65536) * u32(65536)",
        "i8(-128) - i8(1)",
        "i16(32767) + i16(1)",
        "i32(-2147483648) * i32(-1)",
        "-i8(-128)",
        "-u8(1)",
    ] {
        let src = format!(r#"pub extern "C" fn inner()->i64 {{ return i64({expression}); }}"#);
        let error = certify(&src, None).unwrap_err();
        assert!(
            error
                .message
                .contains("integer overflow obligation counterexample"),
            "{expression}: {error:?}"
        );
    }
    let source = r#"
        pub extern "C" fn adjust(x:i8, y:u8) -> i16
            requires x != i8(-128);
            requires y <= u8(127);
            ensures i64(result) == 2 * i64(y) + i64(x);
        {
            let magnitude = -x;
            let doubled = y * u8(2);
            let base = i16(doubled) + i16(1);
            return base - i16(magnitude) - i16(1);
        }
    "#;
    run_c(
        &certify(source, None).unwrap().object,
        r#"
        #include <stdint.h>
        int16_t adjust(int8_t, uint8_t);
        int main(void) {
            for (int x = -127; x <= 127; ++x)
                for (int y = 0; y < 128; ++y)
                    if (adjust(x, y) != 2*y+x) return 1;
            return 0;
        }
        "#,
    );
}
