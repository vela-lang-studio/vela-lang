use vela::compile;

#[test]
fn decreases_is_ghost_code_even_when_its_arithmetic_would_trap() {
    let source = "fn main() -> i64 decreases 1 / 0; {
        let mut i = 0;
        while i < 2 decreases 1 / i; { i = i + 1; }
        return i;
    }";
    let program = compile(source).unwrap();
    let mut output = Vec::new();
    program.run(&mut &b""[..], &mut output).unwrap();
    assert_eq!(output, b"2\n");
    program.verify().unwrap();
}

#[test]
fn a_measure_is_a_single_pure_integer_clause_before_the_body() {
    for (clause, reason) in [
        ("decreases 0; decreases 1;", "duplicate decreases"),
        ("decreases true;", "expected i64"),
        ("decreases f();", "calls are not allowed"),
        ("decreases io::read();", "calls are not allowed"),
        ("decreases result;", "expected identifier"),
        ("decreases x;", "unknown binding"),
        ("decreases 0", "expected ';'"),
    ] {
        for source in [
            format!("fn f() -> i64 {clause} {{ let x = 0; return x; }}"),
            format!("fn f() -> i64 {{ while false {clause} {{ let x = 0; }} return 0; }}"),
        ] {
            let error = compile(&source).unwrap_err();
            assert!(error.message.contains(reason), "{source} => {error:?}");
        }
    }
}
