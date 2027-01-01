use vela::compile;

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
