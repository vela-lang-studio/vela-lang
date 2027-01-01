use vela::compile;

#[test]
fn fresh_vectors_are_empty_with_both_verification_modes() {
    for source in [
        "fn main() { let xs = vec::new(); return; }",
        "fn main() { let xs = vec::new(); assert vec::len(&xs) == 0; return; }",
    ] {
        let program = compile(source).unwrap();
        program.verify().unwrap();
        program.verify_total().unwrap();
    }
}

#[test]
fn pushes_preserve_prior_elements_after_a_move_and_reinitialization() {
    let source = "fn main() -> i64 ensures result == 42; {
        let mut xs = vec::new();
        vec::push(&mut xs, 19);
        vec::push(&mut xs, 23);
        let moved = xs;
        xs = vec::new();
        assert vec::len(&xs) == 0;
        assert vec::len(&moved) == 2;
        return vec::get(&moved, 0) + vec::get(&moved, 1);
    }";
    let program = compile(source).unwrap();
    program.verify().unwrap();
    let mut output = Vec::new();
    program.run(&mut &b""[..], &mut output).unwrap();
    assert_eq!(output, b"42\n");
    let bad = source.replace("19", "20");
    let error = compile(&bad).unwrap().verify().unwrap_err();
    assert!(error.message.contains("postcondition"), "{error:?}");
}

#[test]
fn a_conditional_set_updates_only_the_selected_element_and_checks_the_whole_index() {
    let source = "fn choose(change: bool, i: i64) -> i64
        requires i == 1;
        ensures result == 7 || result == 9;
        ensures change == (result == 9);
    {
        let mut xs = vec::new();
        vec::push(&mut xs, 5);
        vec::push(&mut xs, 7);
        if change { vec::set(&mut xs, i, 9); }
        assert vec::len(&xs) == 2;
        assert vec::get(&xs, 0) == 5;
        return vec::get(&xs, i);
    }";
    compile(source).unwrap().verify_total().unwrap();
    for n in [-1, 2, 1i64 << 32, i64::MAX] {
        let bad = source.replace("i == 1", &format!("i == {n}"));
        let error = compile(&bad).unwrap().verify().unwrap_err();
        assert_eq!(error.offset, bad.find("vec::set"));
        assert!(
            error.message.contains("vector index out of bounds"),
            "{error:?}"
        );
        assert!(
            error.message.contains(&format!("change=true, i={n}")),
            "{error:?}"
        );
    }
}

#[test]
fn pops_are_sequenced_left_to_right_and_cannot_read_stale_elements() {
    let source = "fn f() -> i64 ensures result == 42; {
        let mut xs = vec::new();
        vec::push(&mut xs, 1);
        vec::push(&mut xs, 99);
        assert vec::pop(&mut xs) == 99;
        vec::push(&mut xs, 43);
        let difference = vec::pop(&mut xs) - vec::pop(&mut xs);
        assert vec::len(&xs) == 0;
        return difference;
    }";
    compile(source).unwrap().verify_total().unwrap();
    for (replacement, message) in [
        ("vec::get(&xs, 0)", "vector index out of bounds"),
        ("vec::pop(&mut xs)", "cannot pop an empty vector"),
    ] {
        let bad = source.replace("return difference", &format!("return {replacement}"));
        let error = compile(&bad).unwrap().verify().unwrap_err();
        assert_eq!(error.offset, bad.rfind("vec::"));
        assert!(error.message.contains(message), "{error:?}");
    }
}

#[test]
fn short_circuit_joins_keep_only_the_vector_effects_that_ran() {
    let source = "fn f(skip: bool) {
        let mut xs = vec::new();
        vec::push(&mut xs, 10);
        assert skip || vec::pop(&mut xs) == 10;
        assert skip == (vec::len(&xs) == 1);
        let used = skip && vec::pop(&mut xs) == 10;
        assert used == skip;
        assert vec::len(&xs) == 0;
        return;
    }";
    compile(source).unwrap().verify().unwrap();
    let bad = source.replace("skip &&", "!skip &&");
    let error = compile(&bad).unwrap().verify().unwrap_err();
    assert!(error.message.contains("empty vector"), "{error:?}");
    assert!(error.message.contains("skip=false"), "{error:?}");
}

#[test]
fn iterations_cannot_reuse_vector_contents_from_before_the_loop() {
    let source = "fn drain() {
        let mut xs = vec::new();
        vec::push(&mut xs, 42);
        while vec::len(&xs) > 0 {
            let last = vec::pop(&mut xs);
        }
        assert vec::len(&xs) == 1;
        return;
    }";
    let error = compile(source).unwrap().verify().unwrap_err();
    assert!(error.message.contains("assertion"), "{error:?}");
    let fixed = source.replace("== 1", "== 0");
    compile(&fixed).unwrap().verify().unwrap();
}

#[test]
fn length_and_contents_are_inductive_facts_and_the_length_can_be_a_measure() {
    let source = "fn clear() {
        let mut xs = vec::new();
        vec::push(&mut xs, 42);
        vec::push(&mut xs, 7);
        while vec::len(&xs) > 0
            invariant vec::len(&xs) == 0 || vec::get(&xs, 0) == 42;
            decreases vec::len(&xs);
        {
            let last = vec::pop(&mut xs);
        }
        assert vec::len(&xs) == 0;
        return;
    }";
    compile(source).unwrap().verify_total().unwrap();
    for (from, to, reason) in [
        ("42);", "41);", "invariant initialization"),
        (
            "let last = vec::pop(&mut xs);",
            "vec::set(&mut xs, 0, 7);",
            "invariant preservation",
        ),
        ("let last = vec::pop(&mut xs);", "", "loop decrease"),
        ("vec::len(&xs) == 0 || ", "", "vector index out of bounds"),
    ] {
        let bad = source.replace(from, to);
        let error = compile(&bad).unwrap().verify_total().unwrap_err();
        assert!(error.message.contains(reason), "{bad} => {error:?}");
    }
}

#[test]
fn loop_specs_cannot_read_a_vector_moved_before_entry_or_on_a_back_edge() {
    for clause in ["invariant vec::len(&xs) >= 0;", "decreases vec::len(&xs);"] {
        for (before, body) in [("let y = xs;", ""), ("", "let y = xs;")] {
            let source = format!(
                "fn f() {{
                let xs = vec::new();
                {before}
                while true {clause} {{ {body} }}
                return;
            }}"
            );
            let error = compile(&source).unwrap_err();
            assert!(error.message.contains("moved"), "{source} => {error:?}");
        }
    }
}

#[test]
fn shared_parameters_carry_the_callers_contents_through_checked_contracts() {
    compile("fn len(x: &Vec<i64>)->i64 { return vec::len(x); }")
        .unwrap()
        .verify()
        .unwrap();
    let source = "fn head(xs: &Vec<i64>) -> i64
        requires vec::len(xs) > 0;
        ensures result == vec::get(xs, 0);
    {
        return vec::get(xs, 0);
    }
    fn main() -> i64 ensures result == 42; {
        let mut xs = vec::new();
        vec::push(&mut xs, 42);
        let value = head(&xs);
        assert vec::get(&xs, 0) == value;
        return value;
    }";
    compile(source).unwrap().verify_total().unwrap();
    let bad = source.replace("vec::push(&mut xs, 42);", "");
    let error = compile(&bad).unwrap().verify().unwrap_err();
    assert_eq!(error.offset, bad.rfind("head"));
    assert!(error.message.contains("call precondition"), "{error:?}");
}

#[test]
fn counterexamples_show_concrete_lengths_elements_and_scalar_arguments() {
    let source = "fn lookup(xs: &Vec<i64>, i: i64) -> i64
        requires vec::len(xs) == 2;
        requires vec::get(xs, 0) == -7;
        requires vec::get(xs, 1) == 42;
        requires i == 2;
    { return vec::get(xs, i); }";
    let error = compile(source).unwrap().verify().unwrap_err();
    assert_eq!(error.offset, source.rfind("vec::get"));
    for field in [
        "vector index out of bounds",
        "len(xs)=2",
        "xs[0]=-7",
        "xs[1]=42",
        "i=2",
    ] {
        assert!(
            error.message.contains(field),
            "missing {field} in {error:?}"
        );
    }
    assert!(!error.message.contains("xs[2]"), "{error:?}");
}

#[test]
fn exclusive_borrows_publish_only_their_proved_return_state() {
    let source = "fn put(xs: &mut Vec<i64>, x: i64)
        requires vec::len(xs) == 0;
        ensures vec::len(xs) == 1;
        ensures vec::get(xs, 0) == x;
    {
        vec::push(xs, x);
        return;
    }
    fn main() -> i64 ensures result == 42; {
        let mut xs = vec::new();
        put(&mut xs, 42);
        return vec::get(&xs, 0);
    }";
    let program = compile(source).unwrap();
    program.verify_total().unwrap();
    let mut output = Vec::new();
    program.run(&mut &b""[..], &mut output).unwrap();
    assert_eq!(output, b"42\n");
    for (before, after, reason) in [
        ("vec::push(xs, x);", "", "postcondition"),
        ("ensures vec::get(xs, 0) == x;", "", "postcondition"),
        (
            "ensures vec::len(xs) == 1;",
            "",
            "vector index out of bounds",
        ),
    ] {
        let bad = source.replace(before, after);
        let error = compile(&bad).unwrap().verify_total().unwrap_err();
        assert!(error.message.contains(reason), "{bad} => {error:?}");
    }
}

#[test]
fn effects_of_calls_in_conditions_are_included_in_the_next_loop_head() {
    let source = "fn take(xs: &mut Vec<i64>) -> bool
        requires vec::len(xs) == 1;
        ensures vec::len(xs) == 0;
        ensures result;
    {
        let last = vec::pop(xs);
        return true;
    }
    fn main() {
        let mut xs = vec::new();
        vec::push(&mut xs, 42);
        while take(&mut xs)
            invariant vec::len(&xs) == 1;
            decreases vec::len(&xs);
        { }
        return;
    }";
    let bad = source.replace("invariant vec::len(&xs) == 1;", "");
    let error = compile(&bad).unwrap().verify_total().unwrap_err();
    assert!(error.message.contains("call precondition"), "{error:?}");
    let error = compile(source).unwrap().verify_total().unwrap_err();
    assert!(
        error.message.contains("invariant preservation"),
        "{error:?}"
    );
    let safe = source
        .replace(
            "invariant vec::len(&xs) == 1;",
            "invariant vec::len(&xs) <= 1;",
        )
        .replace("while take", "while vec::len(&xs) > 0 && take");
    compile(&safe).unwrap().verify_total().unwrap();
}

#[test]
fn function_specs_obey_borrow_lifetimes_and_cannot_mutate_or_reuse_moved_owners() {
    for clause in [
        "requires vec::get(&mut xs, vec::len(&xs)) == 42;",
        "ensures vec::get(&mut xs, vec::len(&xs)) == 42;",
        "decreases vec::get(&mut xs, vec::len(&xs));",
    ] {
        let source = format!("fn bad(xs: &mut Vec<i64>) {clause} {{return;}}");
        let error = compile(&source).unwrap_err();
        assert!(error.message.contains("conflicting borrow"), "{error:?}");
    }
    for clause in [
        "requires vec::pop(xs) == 1;",
        "ensures vec::pop(xs) == 1;",
        "decreases vec::pop(xs);",
    ] {
        let source = format!("fn bad(xs: &mut Vec<i64>) {clause} {{return;}}");
        let error = compile(&source).unwrap_err();
        assert!(error.message.contains("calls are not allowed"), "{error:?}");
    }
    let owner = "fn take(xs: Vec<i64>) -> Vec<i64>
        ensures vec::len(&xs) == 0; { return xs; }";
    let error = compile(owner).unwrap_err();
    assert!(error.message.contains("cannot borrow owned"), "{error:?}");
}

#[test]
fn owned_arguments_transfer_input_facts_and_unconstrained_results_need_a_guard() {
    let source = "fn consume(xs: Vec<i64>) -> i64
        requires vec::len(&xs) == 1;
        requires vec::get(&xs, 0) == 42;
        ensures result == 42;
    {
        let moved = xs;
        return vec::get(&moved, 0);
    }
    fn mystery() -> Vec<i64> { return vec::new(); }
    fn main() -> i64 ensures result == 42; {
        let mut ys = vec::new();
        vec::push(&mut ys, 42);
        let n = consume(ys);
        ys = mystery();
        if vec::len(&ys) > 0 { let x = vec::get(&ys, 0); }
        return n;
    }";
    compile(source).unwrap().verify_total().unwrap();
    let bad = source.replace("if vec::len(&ys) > 0", "if true");
    let error = compile(&bad).unwrap().verify().unwrap_err();
    assert!(
        error.message.contains("vector index out of bounds"),
        "{error:?}"
    );
    let bad = source.replace("ys, 42", "ys, 41");
    let error = compile(&bad).unwrap().verify().unwrap_err();
    assert!(error.message.contains("call precondition"), "{error:?}");
}

#[test]
fn recursive_borrows_compare_the_new_length_with_the_entrance_length() {
    let source = include_str!("../examples/verified/drain.vela");
    let program = compile(source).unwrap();
    program.verify_total().unwrap();
    let mut output = Vec::new();
    program.run(&mut &b""[..], &mut output).unwrap();
    assert_eq!(output, b"42\n");
    let bad = source.replace("let last = vec::pop(xs);", "");
    let error = compile(&bad).unwrap().verify_total().unwrap_err();
    assert!(
        error.message.contains("recursive call decrease"),
        "{error:?}"
    );
}

#[test]
fn text_literals_use_utf8_byte_indices_even_through_branch_joins_and_embedded_nul() {
    let source = r#"fn sample(short: bool) -> i64
        ensures result == 0;
    {
        let mut s = "é\0";
        if short { s = "a\0"; }
        assert short == (text::len(s) == 2);
        assert short || text::byte(s, 0) == 195 && text::byte(s, 1) == 169;
        return text::byte(s, text::len(s) - 1);
    }"#;
    compile(source).unwrap().verify_total().unwrap();
    let bad = source.replace("text::len(s) - 1", "2");
    let error = compile(&bad).unwrap().verify().unwrap_err();
    assert_eq!(error.offset, bad.rfind("text::byte"));
    assert!(
        error.message.contains("text index out of bounds"),
        "{error:?}"
    );
    assert!(error.message.contains("short=true"), "{error:?}");
}

#[test]
fn function_result_and_parameter_text_can_be_observed_in_specs_and_code() {
    for source in [
        "fn main() { let unused = value(); return; } fn value()->str {return \"hello\";}",
        "fn main() { return; } fn uncalled(x:str) {return;}",
    ] {
        compile(source).unwrap().verify().unwrap();
    }
    let source = r#"fn word() -> str
        ensures text::len(result) == 2;
        ensures text::byte(result, 0) == 0xC3;
        ensures text::byte(result, 1) == 0xA9;
    { return "é"; }
    fn byte(s: str, i: i64) -> i64
        requires 0 <= i && i < text::len(s);
        ensures result == text::byte(s, i);
    { return text::byte(s, i); }
    fn main() -> i64 ensures result == 169; {
        return byte(word(), 1);
    }"#;
    compile(source).unwrap().verify_total().unwrap();
    let bad = source.replace("word(), 1", "word(), 2");
    let error = compile(&bad).unwrap().verify().unwrap_err();
    assert!(error.message.contains("call precondition"), "{error:?}");
}

#[test]
fn symbolic_text_preconditions_only_admit_whole_utf8_scalars() {
    for bytes in [
        &[0x80][..],
        &[0xC0, 0x80],
        &[0xC2],
        &[0xC3, 0x41],
        &[0xE0, 0x9F, 0xBF],
        &[0xED, 0xA0, 0x80],
        &[0xED, 0x9F, 0xBF],
        &[0xF0, 0x8F, 0xBF, 0xBF],
        &[0xF4, 0x8F, 0xBF, 0xBF],
        &[0xF4, 0x90, 0x80, 0x80],
        &[0xF5, 0x80, 0x80, 0x80],
        &[0x41, 0xC2, 0x80, 0x00],
        &[0xC2, 0x80, 0x80],
    ] {
        let mut source = format!("fn f(s: str) requires text::len(s) == {};", bytes.len());
        for (i, b) in bytes.iter().enumerate() {
            source.push_str(&format!(" requires text::byte(s, {i}) == {b};"));
        }
        source.push_str(" { return; }");
        let proof = compile(&source).unwrap().verify();
        if std::str::from_utf8(bytes).is_ok() {
            proof.unwrap();
        } else {
            let error = proof.unwrap_err();
            assert!(
                error.message.contains("inconsistent preconditions"),
                "{source} => {error:?}"
            );
        }
    }
}

#[test]
fn a_text_counterexample_reports_the_observed_bytes_and_byte_length() {
    let source = "fn f(s: str) -> i64
        requires text::len(s) == 3;
        requires text::byte(s, 0) == 0xE2;
        requires text::byte(s, 1) == 0x82;
        requires text::byte(s, 2) == 0xAC;
    { return text::byte(s, 3); }";
    let error = compile(source).unwrap().verify().unwrap_err();
    assert_eq!(error.offset, source.rfind("text::byte"));
    for part in [
        "text index out of bounds",
        "len(s)=3",
        "byte(s, 0)=226",
        "byte(s, 1)=130",
        "byte(s, 2)=172",
    ] {
        assert!(error.message.contains(part), "{error:?}");
    }
}

#[test]
fn out_of_bounds_diagnostics_include_the_queried_index_and_length_without_parameters() {
    for (access, expected) in [
        ("vec::get(&xs, -1)", "index=-1, length=1"),
        ("vec::get(&xs, vec::len(&xs) + 4)", "index=5, length=1"),
        ("text::byte(\"é\", 2)", "index=2, length=2"),
    ] {
        let source = format!(
            "fn main() -> i64 {{
            let mut xs = vec::new();
            vec::push(&mut xs, 7);
            return {access};
        }}"
        );
        let error = compile(&source).unwrap().verify().unwrap_err();
        assert!(error.message.contains("out of bounds"), "{error:?}");
        assert!(error.message.contains(expected), "{error:?}");
    }
}

#[test]
fn verification_marks_sequence_use_even_for_in_place_literal_observations() {
    for (source, sequences, logic) in [
        ("fn f()->i64 {return 42;}", false, "QF_BV"),
        ("fn f()->i64 {return text::len(\"abc\");}", true, "QF_AUFBV"),
        ("fn f(xs: &Vec<i64>){return;}", true, "QF_AUFBV"),
    ] {
        let program = compile(source).unwrap();
        for proof in [program.verify().unwrap(), program.verify_total().unwrap()] {
            assert_eq!(proof.uses_sequences, sequences, "{source}");
            assert!(proof.smt2.starts_with(&format!("(set-logic {logic})")));
        }
    }
}

#[test]
fn copying_utf8_bytes_to_a_vector_produces_replayable_sequence_obligations() {
    use std::{fs, process::Command};

    let program = compile(include_str!("../examples/verified/text_bytes.vela")).unwrap();
    let proof = program.verify_total().unwrap();
    assert!(proof.uses_sequences);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("text-bytes.smt2");
    fs::write(&path, &proof.smt2).unwrap();
    let replay = Command::new("z3").arg(&path).output().unwrap();
    assert!(replay.status.success(), "{replay:?}");
    let answers = String::from_utf8(replay.stdout).unwrap();
    assert_eq!(answers.lines().count(), proof.obligations);
    assert_eq!(answers.lines().filter(|l| *l == "sat").count(), 2);
    assert!(
        answers.lines().eq(proof
            .smt2
            .lines()
            .filter_map(|line| line.split_once("expect ").map(|(_, expected)| expected)))
    );
    let mut output = Vec::new();
    program.run(&mut &b""[..], &mut output).unwrap();
    assert_eq!(output, b"42\n");
}

#[test]
fn a_returned_vector_contract_transfers_length_and_contents_to_its_owner() {
    let source = include_str!("../examples/verified/returned.vela");
    let program = vela::compile(source).unwrap();
    program.verify_total().unwrap();
    let mut out = Vec::new();
    program.run(&mut &b""[..], &mut out).unwrap();
    assert_eq!(out, b"42\n");
    let bad = source.replace("values, value", "values, 0");
    let error = vela::compile(&bad).unwrap().verify().unwrap_err();
    assert!(
        error.message.contains("postcondition") && error.message.contains("singleton"),
        "{error:?}"
    );
    let unsafe_read = source.replace("ensures vec::len(&result) == 1;", "");
    let error = vela::compile(&unsafe_read).unwrap().verify().unwrap_err();
    assert!(
        error.message.contains("vector index out of bounds"),
        "{error:?}"
    );
}

#[test]
fn the_result_borrow_is_shared_only_and_requires_a_returned_owner() {
    for source in [
        "fn f()->i64 ensures vec::len(&result)==1; { return 1; }",
        "fn f()->Vec<i64> ensures vec::len(&mut result)==0; {return vec::new();}",
        "fn f()->Vec<i64> requires vec::len(&result)==0; {return vec::new();}",
        "fn f()->Vec<i64> ensures vec::pop(&result)==0; {return vec::new();}",
    ] {
        let error = vela::compile(source).unwrap_err();
        assert!(error.offset.is_some(), "{source}: {error:?}");
    }
}
