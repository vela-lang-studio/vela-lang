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
            err.offset.unwrap(),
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

#[test]
fn calls_resolve_forward_references_and_use_distinct_stack_frames() {
    assert_eq!(
        output(
            "
        fn main() -> i64 { return choose(fib(10) == 55, 42); }
        fn choose(ok: bool, n: i64) -> i64 { if ok { return n; } return 0; }
        fn fib(n: i64) -> i64 {
            if n <= 1 { return n; }
            return fib(n - 1) + fib(n - 2);
        }
    "
        ),
        "42\n"
    );
    for source in [
        "fn main()->i64 { return missing(1); }",
        "fn main()->i64 { return f(false); } fn f(x:i64)->i64 { return x; }",
        "fn main()->i64 { return f(); } fn f(x:i64)->i64 { return x; }",
        "fn main()->i64 { return 0; } fn main()->i64 { return 1; }",
        "fn read(x:i64,x:i64)->i64 { return x; }",
        "fn main()->i64 { return 0; } fn wrong()->bool { return 42; }",
    ] {
        assert!(compile(source).is_err(), "accepted {source}");
    }
}

#[test]
fn mutable_locals_are_scoped_and_loops_propagate_returns() {
    assert_eq!(
        output(
            "fn main()->i64 {
        // The inner binding ends at the closing brace.
        let mut count: i64 = 0;
        let mut total = 0;
        while count < 7 {
            let step = 6;
            total = total + step;
            count = count + 1;
            if total > 40 { return total; }
        }
        return -1;
    }"
        ),
        "42\n"
    );
    for body in [
        "let x = 1; x = 2; return x;",
        "let mut x = 1; x = true; return x;",
        "let x: bool = 1; return 0;",
        "if true { let x = 1; } return x;",
        "let x = 1 return x;",
        "while 1 { return 2; } return 0;",
        "let x = 1; let x = 2; return x;",
        "let x = x; return x;",
    ] {
        assert!(
            compile(&format!("fn main()->i64 {{ {body} }}")).is_err(),
            "{body}"
        );
    }
}

#[test]
fn unit_functions_require_return_and_calls_end_in_semicolons() {
    assert_eq!(
        output("fn noop() { return; } fn main() { noop(); return; }"),
        ""
    );
    for source in [
        "fn main() {}",
        "fn main() { return 0; }",
        "fn main()->i64 { return; }",
        "fn f(){ return; } fn main(){ f() return; }",
        "fn main(){ let x = main(); return; }",
        "fn f(){ return; } fn main(){ return f(); }",
    ] {
        assert!(compile(source).is_err(), "accepted {source}");
    }
}

#[test]
fn contracts_and_invariants_follow_actual_control_flow() {
    let source = "fn count(n: i64) -> i64
        requires n >= 0;
        ensures result == n;
    {
        let mut i = 0;
        while i < n
            invariant i >= 0 && i <= n;
        { i = i + 1; }
        assert i == n;
        return i;
    }
    fn main() -> i64 { return count(42); }";
    assert_eq!(output(source), "42\n");
    for (before, after, message) in [
        ("n >= 0", "n < 0", "precondition"),
        ("result == n", "result < n", "postcondition"),
        ("i <= n", "i < n", "invariant"),
        ("assert i == n", "assert i != n", "assertion"),
    ] {
        let err = compile(&source.replace(before, after))
            .unwrap()
            .run(&mut &b""[..], &mut Vec::new())
            .unwrap_err();
        assert!(err.message.contains(message), "{err:?}");
    }
}

#[test]
fn excessive_nesting_is_diagnosed_before_host_stack_exhaustion() {
    let deeply_nested = format!(
        "fn main()->i64 {{ return {}0{}; }}",
        "(".repeat(180),
        ")".repeat(180)
    );
    let deeply_chained = format!("fn main()->i64 {{ return {}0; }}", "1+".repeat(350));
    for source in [deeply_nested, deeply_chained] {
        let err = compile(&source).expect_err("expected a nesting limit");
        assert!(err.message.contains("limit"), "{err:?}");
    }
}

#[test]
fn nested_expressions_and_calls_share_an_interpreter_stack_limit() {
    let program = format!(
        "
        fn repeat(n: i64) -> i64 {{
            if n == 0 {{ return 42; }}
            return repeat(n - 1){};
        }}
        fn main() -> i64 {{ return repeat(100); }}
    ",
        "+0".repeat(20)
    );
    let err = compile(&program)
        .unwrap()
        .run(&mut &b""[..], &mut Vec::new())
        .unwrap_err();
    assert!(err.message.contains("interpreter stack limit"), "{err:?}");
}

#[test]
fn decimal_literals_allow_leading_zeroes_across_the_signed_range() {
    assert_eq!(
        output("fn main()->i64 { return -09223372036854775808; }"),
        "-9223372036854775808\n"
    );
    assert!(compile("fn main()->i64 { return 09223372036854775808; }").is_err());
}

#[test]
fn sibling_blocks_can_reuse_names_without_losing_outer_bindings() {
    assert_eq!(
        output(
            "fn main() -> i64 {
        let n = 20;
        let mut sum = 0;
        if true { let extra = 1; sum = n + extra; }
        if true { let extra = 2; sum = sum + n + extra - 1; }
        return sum;
    }"
        ),
        "42\n"
    );
}

#[test]
fn contracts_are_checked_on_early_and_zero_iteration_paths() {
    for (source, kind) in [
        (
            "fn main()->i64 ensures result == 1; { if true { return 2; } return 1; }",
            "postcondition",
        ),
        (
            "fn main(){ while false invariant false; {} return; }",
            "invariant",
        ),
    ] {
        let err = compile(source)
            .unwrap()
            .run(&mut &b""[..], &mut Vec::new())
            .unwrap_err();
        assert!(err.message.contains(kind));
    }
    for source in [
        "fn main() requires result == 0; { return; }",
        "fn main() ensures result == 0; { return; }",
        "fn f()->bool {return true;} fn main() requires f(); { return; }",
        "fn main()->i64 { return result; }",
    ] {
        assert!(compile(source).is_err(), "{source}");
    }
}

#[test]
fn builtins_nested_across_calls_reach_the_interpreter_limit_before_the_host_stack() {
    let body = format!("{}repeat(xs){}", "vec::get(xs,".repeat(50), ")".repeat(50));
    let src = format!(
        "fn repeat(xs:&Vec<i64>)->i64 {{ return {body}; }}
        fn main()->i64 {{let v=vec::new(); return repeat(&v);}}"
    );
    let err = compile(&src)
        .unwrap()
        .run(&mut &b""[..], &mut vec![])
        .unwrap_err();
    assert_eq!(err.message, "interpreter stack limit exceeded");
}
