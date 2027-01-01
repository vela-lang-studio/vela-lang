use vela::compile;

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
