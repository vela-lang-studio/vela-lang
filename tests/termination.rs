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

#[test]
fn only_total_verification_requires_a_measure_for_every_loop() {
    let source = "fn spin() { while true {} return; }";
    let program = compile(source).unwrap();
    program.verify().unwrap();
    let error = program.verify_total().unwrap_err();
    assert_eq!(error.offset, source.find("true"));
    assert!(
        error.message.contains("missing loop decreases"),
        "{error:?}"
    );
}

#[test]
fn a_function_measure_is_defined_and_nonnegative_under_its_preconditions() {
    let source = "fn f(n: i64) requires n >= 0; decreases n; { return; }";
    compile(source).unwrap().verify_total().unwrap();
    for (measure, reason) in [
        ("n - 1", "nonnegative measure"),
        ("n + 1", "integer overflow"),
        ("1 / n", "division by zero"),
        ("1 << n", "shift count out of range"),
    ] {
        let bad = source.replace("decreases n;", &format!("decreases {measure};"));
        let error = compile(&bad).unwrap().verify_total().unwrap_err();
        assert!(error.message.contains(reason), "{bad} => {error:?}");
        assert!(error.message.contains("n="), "{error:?}");
    }
}

#[test]
fn loop_measures_are_defined_and_nonnegative_even_on_the_final_test() {
    for (initial, next, measure, reason) in [
        ("-1", "0", "i", "nonnegative measure"),
        ("0", "0", "1 / i", "division by zero"),
        ("1", "-1", "i", "nonnegative measure"),
        ("1", "0", "1 / i", "division by zero"),
        ("1", "9223372036854775807", "i + 1", "integer overflow"),
    ] {
        let source = format!(
            "fn f() {{
            let mut i = {initial};
            while i == 1 decreases {measure}; {{ i = {next}; }}
            return;
        }}"
        );
        let error = compile(&source).unwrap().verify_total().unwrap_err();
        assert!(error.message.contains(reason), "{source} => {error:?}");
    }
}

#[test]
fn every_back_edge_must_descend_from_its_own_loop_head() {
    let source = "fn count(stall: bool) -> i64 ensures result == 0; {
        let mut i = 3;
        while i > 0 decreases i; {
            if i > 1 || !stall { i = i - 1; }
        }
        return i;
    }";
    let error = compile(source).unwrap().verify_total().unwrap_err();
    assert_eq!(error.offset, source.find("i; {"));
    assert!(error.message.contains("loop decrease"), "{error:?}");
    assert!(error.message.contains("stall=true"), "{error:?}");
    let fixed = source.replace("i > 1", "i > 0");
    compile(&fixed).unwrap().verify_total().unwrap();
}

#[test]
fn a_recursive_summary_can_only_be_used_for_smaller_arguments() {
    let source = "fn down(n: i64) -> i64
        requires n >= 0;
        ensures result == 0;
        decreases n;
    {
        if n == 0 { return 0; }
        return down(n - 1);
    }";
    let program = compile(source).unwrap();
    program.verify_total().unwrap();
    let error = program.verify().unwrap_err();
    assert!(error.message.contains("unsupported recursion"), "{error:?}");

    let bad = source.replace("down(n - 1)", "down(n)");
    let error = compile(&bad).unwrap().verify_total().unwrap_err();
    assert_eq!(error.offset, bad.rfind("down"));
    assert!(
        error.message.contains("recursive call decrease"),
        "{error:?}"
    );
}

#[test]
fn mutually_recursive_calls_use_the_callees_measure_and_actual_argument_order() {
    let source = "fn left(n: i64, base: i64) -> i64
        requires 0 <= base && base <= n && n <= 100;
        ensures result == base;
        decreases n - base;
    {
        if n == base { return base; }
        return right(base, n - 1 - base);
    }
    fn right(origin: i64, distance: i64) -> i64
        requires origin >= 0 && distance >= 0;
        requires origin <= 100 && distance <= 100;
        requires origin + distance <= 100;
        ensures result == origin;
        decreases distance;
    {
        if distance == 0 { return origin; }
        return left(origin + distance - 1, origin);
    }
    fn helper() -> i64 decreases 0; { return left(6, 2); }";
    compile(source).unwrap().verify_total().unwrap();
    for (before, after) in [
        ("n - 1 - base", "n - base"),
        ("origin + distance - 1", "origin + distance"),
    ] {
        let bad = source.replace(before, after);
        let error = compile(&bad).unwrap().verify_total().unwrap_err();
        assert!(
            error.message.contains("recursive call decrease"),
            "{error:?}"
        );
    }
}

#[test]
fn the_termination_example_proves_both_subcalls_and_an_early_loop_return() {
    let source = include_str!("../examples/verified/termination.vela");
    let program = compile(source).unwrap();
    program.verify_total().unwrap();
    let mut output = Vec::new();
    program.run(&mut &b""[..], &mut output).unwrap();
    assert_eq!(output, b"42\n");

    for call in ["leaves(left)", "leaves(n - left)"] {
        let bad = source.replace(call, "leaves(n)");
        let error = compile(&bad).unwrap().verify_total().unwrap_err();
        assert!(
            error.message.contains("recursive call decrease"),
            "{error:?}"
        );
    }
}

#[test]
fn a_total_proof_replays_the_decrease_only_on_the_taken_short_circuit_path() {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };

    let source = "fn reaches_zero(n: i64) -> bool
        requires n >= 0;
        ensures result;
        decreases n;
    {
        return n == 0 || reaches_zero(n - 1);
    }";
    let proof = compile(source).unwrap().verify_total().unwrap();
    assert!(proof.smt2.contains("; total correctness of scalar IR"));
    let mut solver = Command::new("z3")
        .args(["-in", "-smt2"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    solver
        .stdin
        .take()
        .unwrap()
        .write_all(proof.smt2.as_bytes())
        .unwrap();
    let replay = solver.wait_with_output().unwrap();
    assert!(replay.status.success());
    assert_eq!(proof.obligations, 7);
    assert_eq!(
        replay.stdout,
        b"sat\nunsat\nunsat\nunsat\nunsat\nunsat\nunsat\n"
    );

    let bad = source.replace("n == 0 ||", "n != 0 ||");
    let error = compile(&bad).unwrap().verify_total().unwrap_err();
    assert!(error.message.contains("call precondition"), "{error:?}");
    assert!(error.message.contains("n=0"), "{error:?}");
}

#[test]
fn a_failed_callee_measure_identifies_both_the_clause_and_the_calling_inputs() {
    let source = "fn caller(k: i64) requires k == 1; decreases k; {
        callee(k - 1);
        return;
    }
    fn callee(n: i64) requires n >= 0; decreases 1 / n; {
        if n > 1 { caller(1); }
        return;
    }";
    let error = compile(source).unwrap().verify_total().unwrap_err();
    assert_eq!(error.offset, source.find('/'));
    assert!(error.message.contains("division by zero"), "{error:?}");
    assert!(error.message.contains("caller(k=1)"), "{error:?}");
    assert!(error.message.contains("callee"), "{error:?}");
}

#[test]
fn either_nested_back_edge_can_stall_independently() {
    let source = "fn count() {
        let mut outer = 2;
        while outer > 0 decreases outer; {
            let mut inner = 2;
            while inner > 0 decreases inner; { inner = inner - 1; }
            outer = outer - 1;
        }
        return;
    }";
    compile(source).unwrap().verify_total().unwrap();
    for binding in ["inner", "outer"] {
        let bad = source.replace(&format!("{binding} = {binding} - 1;"), "");
        let error = compile(&bad).unwrap().verify_total().unwrap_err();
        assert_eq!(error.offset, bad.find(&format!("{binding}; {{")));
        assert!(error.message.contains("loop decrease"), "{error:?}");
    }
}

#[test]
fn a_single_missing_measure_invalidates_an_entire_recursive_cycle() {
    let source = "fn first(n: i64) decreases n; { second(n); return; }
        fn second(n: i64) { if n > 0 { first(n - 1); } return; }";
    let error = compile(source).unwrap().verify_total().unwrap_err();
    assert!(error.message.contains("missing decreases"), "{error:?}");
    assert!(error.message.contains("second"), "{error:?}");
}
