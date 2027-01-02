#![cfg(all(target_arch = "x86_64", target_os = "linux"))]

mod certificate_support;

use certificate_support::{replay, run_c};
use xeno::certify;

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

const BE16: &str = include_str!("../proof/examples/be16.xeno");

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

#[test]
fn big_endian_hand_proof_covers_all_raw_register_inputs() {
    let cert = certify(BE16, Some(include_str!("../proof/examples/be16.lean"))).unwrap();
    replay(
        &cert.lean,
        include_str!("../proof/examples/be16_scope.lean"),
        &[
            "Xeno.object_correct",
            "Xeno.be16Packed",
            "Xeno.cannotReadMoreThanAByte",
            "Xeno.cannotUseByteShiftLimit",
        ],
    );
}

const OCTET: &str = include_str!("../proof/examples/checked_octet.xeno");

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
            "Xeno.object_correct",
            "Xeno.checkedOctetRejectsOverflow",
            "Xeno.cannotIgnoreUpperByte",
        ],
    );
}

const SUM: &str = include_str!("../proof/examples/field_sum.xeno");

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
        &["Xeno.object_correct", "Xeno.cannotSignExtendOneMoreByte"],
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

#[test]
fn narrow_division_checks_the_quotient_even_for_remainder_and_restores_rdx() {
    for op in ["/", "%"] {
        for (ty, min) in [("i8", "-128"), ("i16", "-32768"), ("i32", "-2147483648")] {
            let source = format!(
                r#"pub extern "C" fn overflow()->i64 {{ return i64({ty}({min}) {op} {ty}(-1)); }}"#
            );
            let error = certify(&source, None).unwrap_err();
            assert!(
                error
                    .message
                    .contains("integer overflow obligation counterexample"),
                "{source}: {error:?}"
            );
        }
        let source = format!(r#"pub extern "C" fn bad(x:u16)->u16 {{ return u16(1) {op} x; }}"#);
        let error = certify(&source, None).unwrap_err();
        assert!(
            error.message.contains("division by zero") && error.message.contains("x=0"),
            "{source}: {error:?}"
        );
    }
    let source = r#"
        pub extern "C" fn split(x:i8, y:i8, tag:u16, a:u32, b:u32)->i64
            requires y != i8(0);
            requires x != i8(-128) || y != i8(-1);
            requires b != u32(0);
        {
            let r = x % y;
            let q = x / y;
            let ur = a % b;
            let uq = a / b;
            if tag == u16(0) { return i64(q); }
            if tag == u16(1) { return i64(r); }
            if tag == u16(2) { return i64(uq); }
            return i64(ur);
        }
    "#;
    let certificate = certify(source, None).unwrap();
    replay(
        &certificate.lean,
        r#"
        namespace Xeno
        theorem minRemainderTraps (k : Narrow) (signed : k.signed = true)
            (s : CPU) (ready : s.skip = 0)
            (arg : s.rax.toInt = (Format.narrow k).min) (divisor : s.r11.toInt = -1) :
            run (Op.code (.nrem k)) s = .error .trap := by
          have trap := narrowRemainder k s ready
          have bad : k.remainder (Format.narrow k).min (-1) = none := by
            cases k <;> first | decide | contradiction
          simpa only [Op.eval, arg, divisor, bad, Computed] using trap
        #print axioms minRemainderTraps
        end Xeno
        "#,
        &["Xeno.object_correct", "Xeno.minRemainderTraps"],
    );
    run_c(
        &certificate.object,
        r#"
        #include <stdint.h>
        int64_t split(int8_t, int8_t, uint16_t, uint32_t, uint32_t);
        int main(void) {
            for (int x = -128; x <= 127; ++x)
                for (int y = -128; y <= 127; ++y) {
                    if (!y || (x == -128 && y == -1)) continue;
                    uint32_t a = UINT32_MAX - (uint32_t)(x + 128);
                    uint32_t b = (uint32_t)y;
                    if (split(x,y,0,a,b) != x/y) return 1;
                    if (split(x,y,1,a,b) != x%y) return 2;
                    if (split(x,y,2,a,b) != a/b) return 3;
                    if (split(x,y,3,a,b) != a%b) return 4;
                }
            return 0;
        }
        "#,
    );
}

#[test]
fn all_integer_signatures_replay_one_hand_proof_and_preserve_c_boundary_values() {
    let proof = r#"by
  have twice (k : Narrow) (x : Word) : k.low (k.low x) = k.low x :=
    (k.inRange _).mpr (k.range x)
  have zero (p : Prop) [Decidable p] :
      (if p then 1#64 else 0#64).toInt = 0 ↔ ¬ p := by
    split <;> simp_all
  constructor
  · exact ⟨fun _ => 0, rfl⟩
  · intro a old
    simp [subject, conditions, eval, Unary.eval, Format.castTest, Format.low, Op.eval, CC.eval, twice, zero]
    intro v
    split <;> simp"#;
    let mut checked = Vec::new();
    for ty in ["u8", "i8", "u16", "i16", "u32", "i32", "u64", "i64"] {
        let source = format!(
            r#"pub extern "C" fn pass(x:{ty})->{ty} ensures result == x; {{ return {ty}(x); }}"#
        );
        let hand = certify(&source, Some(proof)).unwrap();
        let auto = certify(&source, None).unwrap();
        assert_eq!(hand.object, auto.object, "{ty}");
        let width = &ty[1..];
        let (prefix, edges) = if ty.starts_with('i') {
            ("", format!("INT{width}_MIN, -1, INT{width}_MAX"))
        } else {
            (
                "u",
                format!("UINT{width}_MAX, (uint{width}_t)INT{width}_MAX + 1u"),
            )
        };
        run_c(
            &hand.object,
            &format!(
                r#"
                #include <stdint.h>
                typedef {prefix}int{width}_t number;
                number pass(number);
                uint64_t dirty(uint64_t);
                __asm__(".text\n dirty: jmp pass\n");
                int main(void) {{
                    const number cases[] = {{0, 1, {edges}}};
                    const uint64_t mask = UINT{width}_MAX;
                    for (unsigned i = 0; i < sizeof cases / sizeof cases[0]; ++i) {{
                        uint64_t want = (uint64_t)cases[i];
                        if (pass(cases[i]) != cases[i]) return 1;
                        if (dirty(want & mask) != want) return 2;
                        if (dirty(want | ~mask) != want) return 3;
                    }}
                    return 0;
                }}
                "#,
            ),
        );
        checked.push((source, hand.object));
    }
    for (source, _) in &checked {
        for (other, object) in &checked {
            if source == other {
                continue;
            }
            for mode in [None, Some(proof)] {
                let error = xeno::check_certificate(source, object, mode).unwrap_err();
                assert!(
                    error.message.contains("certified object mismatch"),
                    "{error:?}"
                );
            }
        }
    }
}

#[test]
fn nested_casts_check_each_intermediate_format_and_the_whole_source_number() {
    for (from, value, inner) in [
        ("u64", "18446744073709551615", "i64(x)"),
        ("u64", "4294967296", "u32(x)"),
        ("i64", "-1", "u64(x)"),
        ("i64", "4294967297", "u16(x)"),
        ("u16", "65535", "i16(x)"),
        ("i16", "-1", "u8(x)"),
        ("u8", "255", "i8(x)"),
        ("i32", "32768", "i16(x)"),
        ("u32", "2147483648", "i32(x)"),
    ] {
        let source = format!(
            r#"pub extern "C" fn echo(x:{from})->{from}
                 requires x == {from}({value});
               {{ return {from}({inner}); }}"#
        );
        let error = certify(&source, None).unwrap_err();
        assert_eq!(error.offset, source.find(inner), "{source}: {error:?}");
        assert!(
            error.message.contains("integer overflow")
                && error.message.contains(&format!("x={value}")),
            "{source}: {error:?}"
        );
    }
}

#[test]
fn shifts_use_narrow_bit_patterns_and_the_full_signed_count() {
    for n in ["8", "-1", "4294967296"] {
        let src = format!(r#"pub extern "C" fn shift(x:i8)->i8 {{ return x << {n}; }}"#);
        let error = certify(&src, None).unwrap_err();
        assert!(
            error.message.contains("shift count out of range"),
            "{error:?}"
        );
    }
    let source = r#"
        pub extern "C" fn shift(x:i8, n:i64, y:u16, m:i64)->i64
            requires 0 <= n && n < 8;
            requires 0 <= m && m < 16;
        {
            let a = i64(x << n) + 128;
            let b = i64(~x >> n) + 128;
            let c = i64(~y << m);
            let d = i64(y >> m);
            return (a << 40) | (b << 32) | (c << 16) | d;
        }
    "#;
    run_c(
        &certify(source, None).unwrap().object,
        r#"
        #include <stdint.h>
        int64_t shift(int8_t,int64_t,uint16_t,int64_t);
        int main(void) {
            for (int x = -128; x < 128; x++)
                for (unsigned n = 0; n < 8; n++)
                    for (unsigned m = 0; m < 16; m++) {
                        uint16_t y = (uint16_t)((x + 128) * 257);
                        int v = -1 - x;
                        int rounded = v < 0 ? -((-v + (1 << n) - 1) >> n) : (v >> n);
                        int64_t a = (uint8_t)(((uint8_t)x << n) + 128);
                        int64_t b = rounded + 128;
                        int64_t c = (uint16_t)((uint32_t)(uint16_t)~y << m);
                        int64_t want = (a << 40) | (b << 32) | (c << 16) | (y >> m);
                        if (shift(x,n,y,m) != want) return 1;
                    }
            return 0;
        }
        "#,
    );
}

#[test]
fn a_local_call_retains_signed_adjustments_and_returns_the_full_product() {
    let source = r#"
        fn scaled(x:i16, gain:u8)->i32
            requires gain > u8(0);
            ensures result == i32(x) * i32(gain);
        { return i32(x) * i32(gain); }

        pub extern "C" fn calibrate(sample:i16, bias:i8, gain:u8, offset:u8)->i32
            requires gain > u8(0);
            ensures result == i32(sample) * i32(gain) + i32(bias) + i32(offset);
        {
            let adjust = i16(bias) + i16(offset);
            let measurement = scaled(sample, gain);
            return measurement + i32(adjust);
        }
    "#;
    run_c(
        &certify(source, None).unwrap().object,
        r#"
        #include <stdint.h>
        int32_t calibrate(int16_t,int8_t,uint8_t,uint8_t);
        uint64_t dirty(uint64_t,uint64_t,uint64_t,uint64_t);
        __asm__(".text\n dirty: jmp calibrate\n");
        int main(void) {
            const uint64_t top = UINT64_C(0xff0080ff00ff0000);
            for (int code = 0; code <= UINT16_MAX; code++) {
                int sample = code - 32768;
                int bias = (code & 255) - 128;
                int gain = code % 255 + 1;
                int offset = code >> 8;
                int32_t expected = sample * gain + bias + offset;
                if (calibrate(sample,bias,gain,offset) != expected) return 1;
                if (dirty(top | (uint16_t)sample, top | (uint8_t)bias,
                          top | gain, top | offset) != (uint64_t)expected) return 2;
            }
            return 0;
        }
        "#,
    );
}

#[test]
fn a_counted_loop_keeps_signed_state_and_an_unsigned_remaining_count() {
    let source = r#"
        pub extern "C" fn discard(x:i8, n:u8) -> i8
            requires n < u8(8);
            ensures result == x >> i64(n);
        {
            let mut remaining = n;
            let mut bits = x;
            while remaining > u8(0)
                invariant remaining <= n;
                invariant bits == x >> (i64(n) - i64(remaining));
                decreases i64(remaining);
            {
                bits = bits >> 1;
                remaining = remaining - u8(1);
            }
            return bits;
        }
    "#;
    run_c(
        &certify(source, None).unwrap().object,
        r#"
        #include <stdint.h>
        int8_t discard(int8_t,uint8_t);
        int main(void) {
            for (int x = -128; x < 128; ++x)
                for (unsigned n = 0; n < 8; ++n) {
                    int want = x < 0 ? -((-x + (1 << n) - 1) >> n) : (x >> n);
                    if (discard(x,n) != want) return 1;
                }
            return 0;
        }
        "#,
    );
}

const ECHO: &str = include_str!("../proof/examples/wide_echo.xeno");
const ECHO_PROOF: &str = include_str!("../proof/examples/wide_echo.lean");

#[test]
fn narrow_abi_return_is_extended_when_received_by_a_continuation() {
    for ty in ["u8", "i8"] {
        let source = ECHO.replace("u8", ty);
        let hand = certify(&source, Some(ECHO_PROOF)).unwrap();
        if ty == "u8" {
            replay(
                &hand.lean,
                include_str!("../proof/examples/wide_echo_scope.lean"),
                &[
                    "Xeno.object_correct",
                    "Xeno.receiveAnyByte",
                    "Xeno.cannotOmitExtension",
                    "Xeno.cannotReceiveExtraByte",
                ],
            );
        }
        let auto = certify(&source, None).unwrap();
        assert_eq!(hand.object, auto.object);
        let prefix = if ty == "u8" { "u" } else { "" };
        run_c(
            &hand.object,
            &format!(
                r#"
                #include <stdint.h>
                typedef {prefix}int8_t byte;
                int64_t wide_echo(byte);
                int64_t dirty(uint64_t);
                __asm__(".text\n dirty: jmp wide_echo\n");
                int main(void) {{
                    for (int n = 0; n <= 255; n++) {{
                        byte x = (byte)n;
                        if (wide_echo(x) != x) return 1;
                        if (dirty(UINT64_C(0x8100700fff00ff00) | n) != x) return 2;
                    }}
                    return 0;
                }}
                "#,
            ),
        );
    }
}
