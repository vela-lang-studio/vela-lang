use vela::compile;

fn output(source: &str) -> String {
    let mut bytes = Vec::new();
    compile(source)
        .unwrap()
        .run(&mut &b""[..], &mut bytes)
        .unwrap();
    String::from_utf8(bytes).unwrap()
}

#[test]
fn main_returns_an_integer() {
    assert_eq!(output("fn main() -> i64 { return 42; }"), "42\n");
}

#[test]
fn arithmetic_obeys_precedence_and_left_associativity() {
    assert_eq!(
        output("fn main()->i64 { return (9 - 3 - 2) * 10 + 14 / 3 % 3 - -1; }"),
        "42\n"
    );
}

#[test]
fn signed_arithmetic_traps_at_the_operator_in_every_profile() {
    for (expression, op, reason) in [
        ("1 / 0", '/', "division by zero"),
        ("-9223372036854775808 % -1", '%', "integer overflow"),
        ("9223372036854775807 + 1", '+', "integer overflow"),
        ("-(-9223372036854775808)", '-', "integer overflow"),
        ("-9223372036854775808 / -1", '/', "integer overflow"),
    ] {
        let source = format!("fn main() -> i64 {{ return {expression}; }}");
        let err = compile(&source)
            .unwrap()
            .run(&mut &b""[..], &mut Vec::new())
            .unwrap_err();
        assert_eq!(err.message, reason);
        assert_eq!(
            err.offset,
            source.find(expression).unwrap() + expression.find(op).unwrap()
        );
    }
}

#[test]
fn implicit_returns_and_missing_semicolons_are_rejected() {
    for source in [
        "fn main()->i64 { 42 }",
        "fn main()->i64 { 42; }",
        "fn main()->i64 { return 42 }",
        "fn main()->i64 {}",
    ] {
        assert!(compile(source).is_err(), "accepted {source}");
    }
}

#[test]
fn conditions_are_typed_and_short_circuit() {
    assert_eq!(
        output(
            "fn main()->i64 {
        if !(false || 2 * 4 < 7) && (3 == 3 || 1 / 0 > 2) { return 42; } else { return 0; }
    }"
        ),
        "42\n"
    );
    for body in [
        "if 1 { return 1; } else { return 0; }",
        "return 1 + true;",
        "return true;",
        "if false == 1 { return 1; } return 0;",
        "if true { return 1; }",
        "return 1; return 2;",
    ] {
        assert!(
            compile(&format!("fn main()->i64 {{ {body} }}")).is_err(),
            "{body}"
        );
    }
}
