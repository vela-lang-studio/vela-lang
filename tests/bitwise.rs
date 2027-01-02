use xeno::compile;

fn output(expression: &str) -> String {
    let source = format!("fn main()->i64 {{ return {expression}; }}");
    let mut bytes = Vec::new();
    compile(&source)
        .unwrap()
        .run(&mut &b""[..], &mut bytes)
        .unwrap();
    String::from_utf8(bytes).unwrap()
}

#[test]
fn integer_literals_allow_binary_and_hex_digits_with_internal_separators() {
    assert_eq!(output("0b10_1010 + 0x2_A - 4_2"), "42\n");
    assert_eq!(output("0x7fff_FFFF_ffff_FFFF"), "9223372036854775807\n");
    assert_eq!(output("-0x08000_0000_0000_0000"), "-9223372036854775808\n");
    assert_eq!(
        output("-9_223_372_036_854_775_808"),
        "-9223372036854775808\n"
    );
}

#[test]
fn malformed_or_out_of_range_literals_are_rejected_at_the_digits() {
    for literal in [
        "0x",
        "0b",
        "0x_FF",
        "0b_1",
        "1__2",
        "1_",
        "0xF_",
        "0b1__0",
        "0xZ",
        "0b102",
        "1_foo",
        "12a",
        "-0x1_",
        "0x8000_0000_0000_0000",
        "0xffff_ffff_ffff_ffff",
        "-0x8000_0000_0000_0001",
        "9_223_372_036_854_775_808",
        "0b1000000000000000000000000000000000000000000000000000000000000000",
    ] {
        let source = format!("fn main()->i64 {{ return {literal}; }}");
        let err = compile(&source).expect_err(literal);
        assert!(
            err.message.contains("integer literal"),
            "{literal}: {err:?}"
        );
        assert_eq!(err.offset, source.find(literal.trim_start_matches('-')));
    }
    assert!(compile("fn main()->i64 { return _42; }").is_err());
}

#[test]
fn bit_masks_use_full_width_and_bind_before_comparison() {
    assert_eq!(output("1 | 3 ^ 1"), "3\n");
    assert_eq!(output("10 ^ 7 & 3"), "9\n");
    assert_eq!(output("2 & 1 + 1"), "2\n");
    assert_eq!(
        output("-0x8000_0000_0000_0000 | 1"),
        "-9223372036854775807\n"
    );
    assert_eq!(
        output("-1 ^ 0x7FFF_FFFF_FFFF_FFFF"),
        "-9223372036854775808\n"
    );
    let program = compile(
        "fn main() -> i64 {
        let mut bytes = vec::new();
        vec::push(&mut bytes, 0xAA);
        if vec::get(&bytes, 0) & 0x7f == 42 && true { return 42; }
        return 0;
    }",
    )
    .unwrap();
    let mut bytes = Vec::new();
    program.run(&mut &b""[..], &mut bytes).unwrap();
    assert_eq!(bytes, b"42\n");
    for expr in ["true & false", "true | 0", "0 ^ true", "1 && 2"] {
        let err = compile(&format!("fn main() {{ let x = {expr}; return; }}")).unwrap_err();
        assert!(err.message.contains("expected"), "{expr}: {err:?}");
    }
}

#[test]
fn complement_inverts_every_integer_bit_before_arithmetic() {
    assert_eq!(output("~0"), "-1\n");
    assert_eq!(output("~1 + 1"), "-1\n");
    assert_eq!(output("~-0x8000_0000_0000_0000"), "9223372036854775807\n");
    assert_eq!(output("~~42"), "42\n");
    let err = compile("fn main() { let x = ~true; return; }").unwrap_err();
    assert_eq!(err.message, "expected i64, found bool");
}

#[test]
fn shifts_check_the_full_count_before_operating_on_signed_bits() {
    for (expression, expected) in [
        ("1 << 63", i64::MIN),
        ("-1 << 1", -2),
        ("-0x8000_0000_0000_0000 << 1", 0),
        ("-3 >> 1", -2),
        ("-0x8000_0000_0000_0000 >> 63", -1),
        ("-0x8000_0000_0000_0000 >> 0", i64::MIN),
        ("0x7fff_ffff_ffff_ffff << 0", i64::MAX),
        ("16 >> 1 << 1", 16),
        ("0xF0 & 1 << 2 + 2", 16),
    ] {
        assert_eq!(output(expression), format!("{expected}\n"), "{expression}");
    }
    for op in ["<<", ">>"] {
        for n in [-1, 64, 1 << 32, i64::MIN, i64::MAX] {
            let source = format!("fn main()->i64 {{ return 1 {op} {n}; }}");
            let err = compile(&source)
                .unwrap()
                .run(&mut &b""[..], &mut Vec::new())
                .unwrap_err();
            assert_eq!(err.message, "shift count out of range", "{source}");
            assert_eq!(err.offset, source.find(op));
        }
        for expr in [format!("1 {op} true"), format!("false {op} 1")] {
            let err = compile(&format!("fn main()->i64 {{ return {expr}; }}")).unwrap_err();
            assert_eq!(err.message, "expected i64, found bool");
        }
    }
}

#[test]
fn verification_demands_a_valid_shift_count_on_each_reachable_path() {
    let guarded = "fn shift(x:i64, n:i64) -> i64
        requires 0 <= n && n < 64;
        ensures result == x << n;
    {
        assert ~x == (-1 ^ x);
        assert (x | ~x) == -1 && (x & ~x) == 0;
        assert (x >> 63 == -1) == (x < 0);
        assert 1 << 63 == -0x8000_0000_0000_0000;
        assert x == 0 || (x & 1) == 0 || x << 63 < 0;
        return x << n;
    }
    fn safe(n:i64) -> bool { return n < 0 || n >= 64 || -1 >> n == -1; }";
    compile(guarded).unwrap().verify().unwrap();
    for op in ["<<", ">>"] {
        for n in [-1, 64, 1 << 32, i64::MIN, i64::MAX] {
            let source = format!("fn f(n:i64)->i64 requires n == {n}; {{ return -1 {op} n; }}");
            let err = compile(&source).unwrap().verify().unwrap_err();
            assert_eq!(err.offset, source.find(op));
            assert!(err.message.contains("shift count out of range"), "{err:?}");
            assert!(err.message.contains(&format!("n={n}")), "{err:?}");
        }
    }
}

#[test]
fn replacing_a_byte_proves_the_other_bits_unchanged_and_runs() {
    let program = compile(include_str!("../examples/verified/bitfield.xeno")).unwrap();
    program.verify().unwrap();
    let mut bytes = Vec::new();
    program.run(&mut &b""[..], &mut bytes).unwrap();
    assert_eq!(bytes, b"42\n");
}
