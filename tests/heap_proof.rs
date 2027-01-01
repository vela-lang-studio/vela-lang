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
