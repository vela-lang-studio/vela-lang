use xeno::compile;

#[test]
fn unchecked_parameters_expose_overflow_even_in_an_uncalled_function() {
    let source = "fn main() { return; } fn next(x: i64) -> i64 { return x + 1; }";
    let error = compile(source).unwrap().verify().unwrap_err();
    assert_eq!(error.offset.unwrap(), source.find('+').unwrap());
    assert!(error.message.contains("overflow"), "{error:?}");
    assert!(error.message.contains("x=9223372036854775807"), "{error:?}");
}

#[test]
fn contract_proof_replays_in_an_independent_solver_process() {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let source = "fn next(x: i64) -> i64
        requires x < 9223372036854775807;
        ensures result > x;
    { return x + 1; }";
    let proof = compile(source).unwrap().verify().unwrap();
    let mut replay = Command::new("z3")
        .args(["-in", "-smt2"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    replay
        .stdin
        .take()
        .unwrap()
        .write_all(proof.smt2.as_bytes())
        .unwrap();
    let out = replay.wait_with_output().unwrap();
    assert!(out.status.success());
    let replayed = String::from_utf8(out.stdout).unwrap();
    assert_eq!(proof.obligations, replayed.lines().count());
    assert_eq!(replayed, "sat\nunsat\nunsat\n");
}

#[test]
fn signed_operations_distinguish_overflow_from_division_by_zero() {
    for (expression, reason) in [
        ("-9223372036854775808 - 1", "overflow"),
        ("-9223372036854775808 * -1", "overflow"),
        ("9223372036854775807 * 2", "overflow"),
        ("-(-9223372036854775808)", "overflow"),
        ("-9223372036854775808 / -1", "overflow"),
        ("-9223372036854775808 % -1", "overflow"),
        ("3 / 0", "division by zero"),
        ("3 % 0", "division by zero"),
    ] {
        let source = format!("fn main()->i64 {{ return {expression}; }}");
        let err = compile(&source).unwrap().verify().unwrap_err();
        assert!(err.message.contains(reason), "{expression}: {err:?}");
    }
}

#[test]
fn assertions_use_signed_truncating_division_and_remainder() {
    compile(
        "fn check() {
        assert -7 / 3 == -2;
        assert -7 % 3 == -1;
        assert 7 % -3 == 1;
        assert -7 / -3 == 2;
        assert 2 * -2 <= -4;
        assert -9223372036854775808 >= -9223372036854775808;
        return;
    }",
    )
    .unwrap()
    .verify()
    .unwrap();
}

#[test]
fn failed_assertions_report_signed_and_boolean_arguments() {
    let source = "fn f(x:i64, ready:bool) requires x == -1; { assert !ready; return; }";
    let err = compile(source).unwrap().verify().unwrap_err();
    assert_eq!(err.offset.unwrap(), source.find('!').unwrap());
    for word in ["assertion", "x=-1", "ready=true"] {
        assert!(err.message.contains(word), "{err:?}");
    }
}

#[test]
fn short_circuiting_guards_only_the_evaluated_rhs() {
    let source = "fn f(x: i64) -> bool
        ensures result == (x != 0 && 1 / x != 0);
    {
        assert x == 0 || x / x == 1;
        return x != 0 && 1 / x != 0;
    }";
    compile(source).unwrap().verify().unwrap();
    let error = compile(&source.replace("x == 0 ||", "x != 0 ||"))
        .unwrap()
        .verify()
        .unwrap_err();
    assert!(error.message.contains("division by zero"), "{error:?}");
    assert!(error.message.contains("x=0"), "{error:?}");
}

#[test]
fn only_nonempty_preconditions_can_be_assumed_and_main_starts_unconditionally() {
    let empty = "fn f(x: i64) requires x > 0; requires x <= 0; { assert false; return; }";
    let error = compile(empty).unwrap().verify().unwrap_err();
    assert!(
        error.message.contains("inconsistent preconditions"),
        "{error:?}"
    );
    let source = "fn main() requires false; { return; }";
    let error = compile(source).unwrap().verify().unwrap_err();
    assert_eq!(error.offset.unwrap(), source.find("false").unwrap());
    assert!(error.message.contains("main precondition"), "{error:?}");
}

#[test]
fn contract_expressions_must_be_safe_independently_of_the_function_body() {
    for source in [
        "fn f(x: i64) requires x + 1 > x; { return; }",
        "fn f() -> i64 ensures result + 1 > result; { return 0; }",
    ] {
        let error = compile(source).unwrap().verify().unwrap_err();
        assert_eq!(error.offset.unwrap(), source.find('+').unwrap());
        assert!(error.message.contains("integer overflow"), "{error:?}");
    }
    compile("fn f() -> i64 ensures result < 100; ensures result + 1 > result; { return 0; }")
        .unwrap()
        .verify()
        .unwrap();
}

#[test]
fn branches_merge_assignments_and_stop_returned_paths() {
    let source = "fn choose(ok: bool, value: i64) -> i64
        ensures !ok || result == value;
        ensures ok || result == 0;
    {
        let mut x = 0;
        if ok { x = value; } else { x = 0; }
        if !ok { return x; }
        assert ok;
        return x;
    }";
    compile(source).unwrap().verify().unwrap();
    let err = compile(&source.replace("return x; }", "return 1; }"))
        .unwrap()
        .verify()
        .unwrap_err();
    assert!(err.message.contains("postcondition"), "{err:?}");
    assert!(err.message.contains("ok=false"), "{err:?}");
}

#[test]
fn callers_prove_requirements_and_use_callee_guarantees() {
    let source = "fn main()->i64 ensures result == 42; {
        check(0);
        return inc(inc(40));
    }
    fn check(x:i64) requires x == 0; { return; }
    fn inc(x:i64)->i64 requires x < 100; ensures result == x + 1; {
        return x + 1;
    }";
    compile(source).unwrap().verify().unwrap();
    let bad = source.replace("check(0)", "check(1)");
    let err = compile(&bad).unwrap().verify().unwrap_err();
    assert_eq!(err.offset.unwrap(), bad.find("check").unwrap());
    assert!(err.message.contains("precondition"), "{err:?}");
}

#[test]
fn short_circuit_calls_keep_their_guarantees_on_the_taken_path_only() {
    let source = "fn positive(x:i64)->bool requires x != 0; ensures result; { return true; }
    fn f(x:i64)->bool ensures result; { return x == 0 || positive(x); }";
    compile(source).unwrap().verify().unwrap();
    let bad = source.replace("x == 0 ||", "x != 0 ||");
    let err = compile(&bad).unwrap().verify().unwrap_err();
    assert!(err.message.contains("precondition"), "{err:?}");
    assert!(err.message.contains("x=0"), "{err:?}");
}

#[test]
fn recursive_contracts_cannot_certify_each_other() {
    for source in [
        "fn f()->i64 ensures false; { return f(); }",
        "fn f(){ g(); return; } fn g(){ f(); return; }",
    ] {
        let err = compile(source).unwrap().verify().unwrap_err();
        assert!(err.message.contains("unsupported recursion"), "{err:?}");
    }
}

#[test]
fn loop_invariants_prove_all_iterations_and_the_natural_exit() {
    let source = "fn count(n:i64) -> i64
        requires n >= 0;
        ensures result == n;
    {
        let mut i = 0;
        let mut preserved = 42;
        while i < n
            invariant 0 <= i;
            invariant i <= n;
        {
            let one = 1;
            i = i + one;
        }
        assert preserved == 42;
        return i;
    }";
    compile(source).unwrap().verify().unwrap();
    for (before, after, reason) in [
        ("i = 0;", "i = -1;", "invariant initialization"),
        ("i <= n;", "i < 1;", "invariant preservation"),
        ("invariant i <= n;", "", "postcondition"),
    ] {
        let err = compile(&source.replace(before, after))
            .unwrap()
            .verify()
            .unwrap_err();
        assert!(err.message.contains(reason), "{err:?}");
    }
}

#[test]
fn an_invariant_is_well_defined_on_entry_and_every_back_edge() {
    let source = "fn main()->i64 {
        let mut i = 0;
        while i < 10 invariant i + 1 > 0; { i = i + 1; }
        return i;
    }";
    compile(source).unwrap().verify().unwrap();
    let bad = source.replace("i = i + 1;", "i = 9223372036854775807;");
    let err = compile(&bad).unwrap().verify().unwrap_err();
    assert_eq!(err.offset.unwrap(), bad.find('+').unwrap());
    assert!(err.message.contains("overflow"), "{err:?}");
}

#[test]
fn models_from_abstract_loop_heads_are_labelled_as_obligation_counterexamples() {
    let source = "fn main() {
        let mut i = 0;
        while i <= 1 {
            if i == 0 { i = 1; } else { assert i == 1; return; }
        }
        return;
    }";
    let error = compile(source).unwrap().verify().unwrap_err();
    assert!(
        error.message.contains("obligation counterexample"),
        "{error:?}"
    );
    let stronger = source.replace("while i <= 1 {", "while i <= 1 invariant i >= 0; {");
    compile(&stronger).unwrap().verify().unwrap();
}

#[test]
fn a_missing_or_inconclusive_solver_never_produces_evidence() {
    #[cfg(unix)]
    {
        use std::{env, fs, os::unix::fs::PermissionsExt, process::Command};
        if let Ok(expected) = env::var("XENO_EXPECT_VERIFICATION_ERROR") {
            // The isolated child has no concurrent spawns that could inherit
            // a writable descriptor for the executable.
            let body = env::var("XENO_SOLVER_OUTPUT_SCRIPT").unwrap();
            if !body.is_empty() {
                let binary = std::path::PathBuf::from(env::var_os("PATH").unwrap()).join("z3");
                fs::write(&binary, format!("#!/bin/sh\ninput=$(/bin/cat)\n{body}\n")).unwrap();
                fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).unwrap();
            }
            let err = compile("fn test(x:i64){ assert true; return; }")
                .unwrap()
                .verify()
                .unwrap_err();
            assert!(
                err.message.contains(&expected),
                "expected {expected:?}, got {err:?}"
            );
            return;
        }
        let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
        for (body, expected) in [
            ("", "cannot run z3"),
            ("echo sat; echo unsat; echo 'solver error' >&2", "z3 failed"),
            ("echo sat; echo unknown", "solver returned unknown"),
            (
                r#"echo sat; echo unknown; case "$input" in *reason-unknown*) echo '(:reason-unknown "timeout")';; esac"#,
                "solver timeout",
            ),
            ("echo timeout", "timeout"),
            (
                r#"case "$input" in *get-value*) echo sat; echo unknown; echo '((p0 #x0000000000000000))';; *) echo sat; echo sat;; esac"#,
                "invalid z3 counterexample",
            ),
            (
                r#"echo sat; echo sat; case "$input" in *get-value*) echo '((p0 #x-000000000000001))';; esac"#,
                "invalid z3 counterexample",
            ),
            ("echo sat", "missing solver response"),
            ("echo sat; echo unsat; echo extra", "unexpected z3 output"),
            ("echo sat; echo unsat; exit 1", "z3 failed"),
        ] {
            let child = Command::new(env::current_exe().unwrap())
                .args([
                    "--exact",
                    "a_missing_or_inconclusive_solver_never_produces_evidence",
                ])
                .env("XENO_EXPECT_VERIFICATION_ERROR", expected)
                .env("XENO_SOLVER_OUTPUT_SCRIPT", body)
                .env("PATH", dir.path())
                .output()
                .unwrap();
            assert!(
                child.status.success(),
                "{}",
                String::from_utf8_lossy(&child.stdout)
            );
        }
    }
}

#[test]
fn proof_size_remains_linear_for_long_arithmetic_expressions() {
    let size = |n| {
        let source = format!("fn f(x: i64) -> i64 {{ return x{}; }}", " + 0".repeat(n));
        compile(&source).unwrap().verify().unwrap().smt2.len()
    };
    assert!(size(80) < 3 * size(40));
}

#[test]
fn the_clamp_example_verifies_and_prints_its_promised_result() {
    let source = include_str!("../examples/verified/clamp.xeno");
    let program = compile(source).unwrap();
    program.verify().unwrap();
    let mut output = Vec::new();
    program.run(&mut &b""[..], &mut output).unwrap();
    assert_eq!(output, b"42\n");
}

#[test]
fn unsupported_programs_never_receive_a_scalar_proof() {
    for src in [
        "fn main() { io::println(1); return; }",
        "fn main() { if false { io::write(1); } return; }",
        "fn main() { assert true || io::write_err(65); return; }",
        "fn main() { return; } fn unused()->bool{return io::write_err(65);}",
        "fn main() { let xs = vec::new(); io::print(vec::len(&xs)); return; }",
        "fn len(x: &Vec<i64>)->i64 { io::print(vec::len(x)); return vec::len(x); }",
        "fn main() { io::print(value()); return; } fn value()->str {return \"hello\";}",
        "fn main() { return; } fn uncalled(x:str) {io::print(x); return;}",
    ] {
        let err = compile(src).unwrap().verify().unwrap_err();
        assert!(err.message.contains("unsupported"), "{}: {err:?}", src);
    }
}
