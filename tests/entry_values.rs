use vela::compile;

#[test]
fn a_postcondition_reads_an_element_before_the_body_removes_it() {
    let source = include_str!("../examples/verified/take.vela");
    let program = compile(source).unwrap();
    let mut output = Vec::new();
    program.run(&mut &b""[..], &mut output).unwrap();
    assert_eq!(output, b"42\n");
    program.verify_total().unwrap();
}

#[test]
fn a_caller_can_rely_on_the_exact_wire_buffer_length_after_each_write() {
    for bytes in [2, 4, 8] {
        for order in ["be", "le"] {
            let ty = format!("u{}", bytes * 8);
            let source = format!(
                "fn put(data:&mut Vec<i64>, at:i64, x:{ty})
                requires 0 <= at && at <= vec::len(data) - {bytes};
                ensures vec::len(data) == old(vec::len(data));
            {{ bytes::write_{ty}_{order}(data, at, x); return; }}"
            );
            compile(&source).unwrap().verify_total().unwrap();
        }
    }
}

#[test]
fn old_values_are_eager_after_preconditions_and_before_any_body_effect() {
    let source = "fn read(xs:&Vec<i64>) -> i64
        requires vec::len(xs) > 0;
        ensures true || old(vec::get(xs,0)) == result;
    { io::write(65); return 42; }
    fn main()->i64 { let xs = vec::new(); return read(&xs); }";
    for (p, reason) in [
        (source.to_owned(), "precondition failed"),
        (
            source.replace(" > 0;", " >= 0;"),
            "vector index out of bounds",
        ),
    ] {
        let prog = compile(&p).unwrap();
        for run in [vela::Program::run, vela::Program::run_jit] {
            let mut out = Vec::new();
            let err = run(&prog, &mut &b""[..], &mut out).unwrap_err();
            assert_eq!(err.message, reason);
            assert!(out.is_empty());
        }
    }
    let p = source
        .replace(" > 0;", " >= 0;")
        .replace("io::write(65);", "");
    let err = compile(&p).unwrap().verify_total().unwrap_err();
    assert_eq!(err.offset, p.find("vec::get"));
    assert!(err.message.contains("out of bounds"), "{err:?}");
}

#[test]
fn entry_observations_allow_moving_the_original_afterwards() {
    let source = "fn preserve(xs:Vec<i64>) -> Vec<i64>
        ensures vec::len(&result) == old(vec::len(&xs));
        ensures vec::len(&result) == 0 || vec::get(&result, 0) == old(vec::get(&xs, 0));
    { return xs; }";
    let bad = compile(source).unwrap().verify().unwrap_err();
    assert!(bad.message.contains("out of bounds"), "{bad:?}");
    let valid = source.replace(
        "ensures vec::len(&result) == old",
        "requires vec::len(&xs) > 0; ensures vec::len(&result) == old",
    );
    let main = "fn main()->i64 ensures result == 42; {
        let mut xs = vec::new();
        vec::push(&mut xs, 42);
        let moved = preserve(xs);
        return vec::get(&moved, 0);
    }";
    let program = compile(&format!("{valid} {main}")).unwrap();
    program.verify_total().unwrap();
    let mut output = Vec::new();
    program.run_jit(&mut &b""[..], &mut output).unwrap();
    assert_eq!(output, b"42\n");
}

#[test]
fn snapshots_must_be_pure_and_cannot_capture_borrows_result_or_a_previous_snapshot() {
    for (value, message) in [
        ("&owned", "copyable value"),
        ("owned", "copyable value"),
        ("xs", "copyable value"),
        ("result", "result is unavailable at entry"),
        ("&result", "result is unavailable at entry"),
        ("vec::pop(xs)", "calls are not allowed"),
        ("io::read()", "calls are not allowed"),
        ("old(1)", "only allowed in a postcondition"),
        ("vec::get(xs, vec::len(xs) - 1)", "conflicting borrow"),
    ] {
        let source = format!(
            "fn f(xs:&mut Vec<i64>, owned:Vec<i64>)->i64
           ensures old({value}) == 1;
           {{ return 1; }}"
        );
        let err = compile(&source).unwrap_err();
        assert!(err.message.contains(message), "{source}: {err:?}");
    }
    let outside = "fn f(n:i64) requires old(n) >= 0; { return; }";
    assert!(
        compile(outside)
            .unwrap_err()
            .message
            .contains("only allowed in a postcondition")
    );
    let outside = "fn old(n:i64)->i64 { return n; } fn main()->i64 { return old(42); }";
    compile(outside).unwrap().verify_total().unwrap();
}

#[test]
fn a_certified_function_must_not_discard_an_unmodeled_entry_obligation() {
    let source = r#"pub extern "C" fn echo(x:i64)->i64
        ensures result == old(x);
    { return x; }"#;
    compile(source).unwrap().verify_total().unwrap();
    for proof in [None, Some("by rfl")] {
        let err = vela::certify(source, proof).unwrap_err();
        assert!(err.message.contains("old"), "{err:?}");
    }
}

#[test]
fn a_guard_inside_old_short_circuits_for_an_empty_input() {
    let source = "fn was_empty_or_zero(xs: &mut Vec<i64>) -> bool
        requires vec::len(xs) <= 1;
        ensures result == old(vec::len(xs) == 0 || vec::get(xs, 0) == 0);
        ensures vec::len(xs) == 1;
    {
        let empty = vec::len(xs) == 0;
        let zero = empty || vec::get(xs, 0) == 0;
        if empty { vec::push(xs, 42); }
        return zero;
    }
    fn main()->i64 ensures result == 42; {
        let mut xs = vec::new();
        assert was_empty_or_zero(&mut xs);
        return 42;
    }";
    let program = compile(source).unwrap();
    program.verify_total().unwrap();
    for run in [vela::Program::run, vela::Program::run_jit] {
        let mut out = Vec::new();
        run(&program, &mut &b""[..], &mut out).unwrap();
        assert_eq!(out, b"42\n");
    }
}
