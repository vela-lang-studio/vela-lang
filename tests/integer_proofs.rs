use xeno::compile;

#[test]
fn scalar_function_summaries_keep_each_width_without_losing_the_sign_bit() {
    for ty in ["i8", "u8", "i16", "u16", "i32", "u32", "i64", "u64"] {
        let source = format!(
            "fn identity(x: {ty}) -> {ty} ensures result == x; {{ return x; }}
            fn second(x: {ty}) -> {ty} ensures result == x; {{ return identity(x); }}"
        );
        compile(&source).unwrap().verify_total().unwrap();
    }
}

#[test]
fn model_values_preserve_unsigned_maxima_and_signed_minima() {
    for (ty, value) in [
        ("i8", "-128"),
        ("u8", "255"),
        ("i16", "-32768"),
        ("u16", "65535"),
        ("i32", "-2147483648"),
        ("u32", "4294967295"),
        ("i64", "-9223372036854775808"),
        ("u64", "18446744073709551615"),
    ] {
        let source = format!("fn exclude(x:{ty}) {{ assert x != {ty}({value}); return; }}");
        let err = compile(&source).unwrap().verify().unwrap_err();
        assert!(
            err.message.contains(&format!("exclude(x={value})")),
            "{err:?}"
        );
        assert!(err.message.contains("assertion"), "{err:?}");
    }
}

const TYPES: [(&str, i128, i128); 8] = [
    ("i8", i8::MIN as i128, i8::MAX as i128),
    ("u8", 0, u8::MAX as i128),
    ("i16", i16::MIN as i128, i16::MAX as i128),
    ("u16", 0, u16::MAX as i128),
    ("i32", i32::MIN as i128, i32::MAX as i128),
    ("u32", 0, u32::MAX as i128),
    ("i64", i64::MIN as i128, i64::MAX as i128),
    ("u64", 0, u64::MAX as i128),
];

#[test]
fn every_value_preserving_conversion_round_trips_on_the_intersection_of_ranges() {
    let mut source = String::new();
    for (a, min, max) in TYPES {
        for (b, other_min, other_max) in TYPES {
            let low = min.max(other_min);
            let high = max.min(other_max);
            source += &format!(
                "fn round_{a}_{b}(x:{a}) -> {b}
                requires {a}({low}) <= x && x <= {a}({high});
                ensures {b}({low}) <= result && result <= {b}({high});
                ensures {a}(result) == x;
                {{ return {b}(x); }}\n"
            );
        }
    }
    compile(&source).unwrap().verify_total().unwrap();
}

fn rejected(expression: &str, expected: &str) {
    let source = format!("fn main() {{ let x = {expression}; return; }}");
    let program = compile(&source).unwrap();
    let reason = program.run(&mut &b""[..], &mut Vec::new()).unwrap_err();
    assert_eq!(reason.message, expected, "{expression}");
    let proof = program.verify().unwrap_err();
    assert!(
        proof
            .message
            .contains(&format!("{expected} obligation counterexample")),
        "{expression} => {proof:?}"
    );
    assert_eq!(proof.offset, reason.offset, "{expression}");
}

#[test]
fn conversions_never_reinterpret_high_bits_or_discard_them() {
    for expr in [
        "i8(u64(255))",
        "u8(i8(-1))",
        "i8(u8(128))",
        "i16(32768)",
        "u32(4294967296)",
        "u64(i32(-1))",
        "i64(u64(9223372036854775808))",
    ] {
        rejected(expr, "integer overflow");
    }
}

#[test]
fn negation_checks_the_minimum_signed_value_and_every_unsigned_nonzero_input() {
    for (ty, min, _) in TYPES {
        let domain = if min < 0 {
            format!("x != {ty}({min})")
        } else {
            format!("x == {ty}(0)")
        };
        let src = format!(
            "fn negate(x:{ty}) -> {ty} requires {domain}; ensures result == -x; {{ return -x; }}"
        );
        compile(&src).unwrap().verify_total().unwrap();
        rejected(
            &format!("-{ty}({})", if min < 0 { min } else { 1 }),
            "integer overflow",
        );
    }
}

#[test]
fn arithmetic_checks_the_result_in_the_operands_width_before_widening() {
    for (ty, min, max) in TYPES {
        let src = format!(
            "fn inside(a:{ty}) -> {ty}
            requires a <= {ty}({});
            ensures result == a;
            {{ return (a + {ty}(1)) - {ty}(1); }}
        fn mul(a:{ty}) -> {ty} requires a <= {ty}(40) && a >= {ty}(0);
            ensures result == a + a;
            {{ return a * {ty}(2); }}",
            max - 1
        );
        compile(&src).unwrap().verify_total().unwrap();
        for expr in [
            format!("{ty}({max}) + {ty}(1)"),
            format!("{ty}({min}) - {ty}(1)"),
            format!("{ty}({max}) * {ty}(2)"),
        ] {
            rejected(&expr, "integer overflow");
        }
    }
}

#[test]
fn shifts_check_all_count_bits_and_extend_the_right_sign() {
    compile(include_str!("../examples/integers.xeno"))
        .unwrap()
        .verify_total()
        .unwrap();
    let src = "fn main() {
        assert i8(-3) >> 1 == i8(-2);
        assert u8(255) >> 1 == u8(127);
        assert i16(1) << 15 == i16(-32768);
        assert u16(65535) << 1 == u16(65534);
        assert u32(4294967295) >> 31 == u32(1);
        assert (i32(-1) << 31) >> 31 == i32(-1);
        assert u64(0x8000_0000_0000_0000) >> 63 == u64(1);
        return;
    }";
    compile(src).unwrap().verify().unwrap();
    for expr in [
        "i8(42) >> -1",
        "i8(42) << 256",
        "i16(1) >> 16",
        "u32(1) << 4294967296",
        "u64(1) >> 64",
    ] {
        rejected(expr, "shift count out of range");
    }
}

#[test]
fn division_and_remainder_differentiate_unsigned_maxima_and_signed_traps() {
    let src = "fn main() {
        assert i8(-7) / i8(2) == i8(-3);
        assert i16(-7) % i16(2) == i16(-1);
        assert u8(255) / u8(2) == u8(127);
        assert u16(65535) % u16(4) == u16(3);
        assert u32(4294967295) / u32(2) == u32(2147483647);
        assert u64(18446744073709551615) / u64(2) == u64(9223372036854775807);
        assert u64(18446744073709551615) % u64(256) == u64(255);
        return;
    }";
    compile(src).unwrap().verify_total().unwrap();
    for (ty, min, _) in TYPES {
        for op in ["/", "%"] {
            rejected(&format!("{ty}(0) {op} {ty}(0)"), "division by zero");
            if min < 0 {
                rejected(&format!("{ty}({min}) {op} {ty}(-1)"), "integer overflow");
            }
        }
    }
}

#[test]
fn same_value_division_keeps_the_zero_guard_without_a_symbolic_divider() {
    for ty in ["i8", "u32", "i64", "u64"] {
        let src = format!(
            "fn both(x:{ty}) {{
            if x != {ty}(0) {{
                assert x / x == {ty}(1);
                assert x % x == {ty}(0);
            }}
            return;
        }}"
        );
        let proof = compile(&src).unwrap().verify_total().unwrap();
        assert_eq!(proof.smt2.matches("division by zero").count(), 2);
        for op in ["bvsdiv", "bvudiv", "bvsrem", "bvurem"] {
            assert!(!proof.smt2.contains(op), "unneeded {op} for {ty}");
        }
        let bad = src.replace("!=", "==");
        let error = compile(&bad).unwrap().verify().unwrap_err();
        assert!(
            error.message.contains("division by zero") && error.message.contains("x=0"),
            "{error:?}"
        );
    }
}

#[test]
fn a_counterexample_with_a_sequence_and_integer_parameters_decodes_each_own_sort() {
    let src = "fn fetch(data:&Vec<i64>, index:u8, mask:u64) -> u8
        requires vec::len(data) == 1;
        requires vec::get(data,0) == 42;
        requires index == u8(255);
        requires mask == ~u64(0);
    { return u8(vec::get(data, i64(index))); }";
    let err = compile(src).unwrap().verify_total().unwrap_err();
    assert_eq!(err.offset, src.rfind("vec::get"), "{err:?}");
    for field in [
        "vector index out of bounds",
        "len(data)=1",
        "data[0]=42",
        "index=255",
        "mask=18446744073709551615",
    ] {
        assert!(err.message.contains(field), "{err:?}");
    }
}

#[test]
fn casts_preserve_calls_for_termination_and_library_linking() {
    let recur = compile("fn cycle() -> u8 { return u8(i64(cycle())); }").unwrap();
    for error in [
        recur.verify().unwrap_err(),
        recur.verify_total().unwrap_err(),
    ] {
        assert!(error.message.contains("recurs"), "{error:?}");
    }
    let program = compile(
        "fn main() -> i64 ensures result == 42; {
        let base = u8(mem::align_down(47,8));
        return i64(base + u8(2));
    }",
    )
    .unwrap();
    program.verify_total().unwrap();
    let mut out = Vec::new();
    program.run(&mut &b""[..], &mut out).unwrap();
    assert_eq!(out, b"42\n");
}
