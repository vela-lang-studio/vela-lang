use xeno::compile;

const REPLACE: &str = "fn replace(xs: &mut Vec<i64>, at: i64, value: i64)
    requires 0 <= at && at < vec::len(xs);
    modifies xs[at..at + 1];
    ensures vec::len(xs) == old(vec::len(xs));
    ensures vec::get(xs, at) == value;
{
    vec::set(xs, at, value);
    return;
}";

#[test]
fn a_single_element_frame_preserves_all_other_indices_at_the_call_site() {
    let source = format!(
        "{REPLACE}
        fn use_it(xs:&mut Vec<i64>, i:i64, j:i64, value:i64)
            requires 0 <= i && i < vec::len(xs);
            requires 0 <= j && j < vec::len(xs);
            requires i != j;
            ensures vec::len(xs) == old(vec::len(xs));
            ensures vec::get(xs, j) == old(vec::get(xs, j));
            ensures vec::get(xs, i) == value;
        {{ replace(xs, i, value); return; }}"
    );
    compile(&source).unwrap().verify_total().unwrap();
}

#[test]
fn an_outside_write_is_forbidden_even_if_it_restores_the_same_value() {
    let source = REPLACE
        .replace("    modifies", "    requires at == 1;\n    modifies")
        .replace(
            "    return;",
            "    let n = vec::get(xs,0); vec::set(xs,0,n); return;",
        );
    let error = compile(&source).unwrap().verify().unwrap_err();
    assert_eq!(error.offset, source.rfind("vec::set"));
    assert!(error.message.contains("outside modifies"), "{error:?}");
}

#[test]
fn every_wire_writer_must_preserve_all_elements_outside_its_field() {
    for width in [2, 4, 8] {
        let ty = format!("u{}", width * 8);
        for order in ["le", "be"] {
            let source = format!(
                "fn encode(data:&mut Vec<i64>, at:i64, v:{ty}, i:i64)
                requires 0 <= at && at <= vec::len(data) - {width};
                requires 0 <= i && i < vec::len(data);
                requires i < at || i >= at + {width};
                ensures vec::len(data) == old(vec::len(data));
                ensures vec::get(data, i) == old(vec::get(data, i));
            {{ bytes::write_{ty}_{order}(data, at, v); return; }}"
            );
            compile(&source).unwrap().verify_total().unwrap();
        }
    }
}

#[test]
fn loop_effects_retain_the_frame_in_the_inductive_state() {
    let source = "fn fill(xs:&mut Vec<i64>, first:i64, end:i64, value:i64, watch:i64)
        requires 0 <= first && first <= end && end <= vec::len(xs);
        requires 0 <= watch && watch < vec::len(xs);
        requires watch < first || watch >= end;
        modifies xs[first..end];
        ensures vec::len(xs) == old(vec::len(xs));
        ensures vec::get(xs, watch) == old(vec::get(xs, watch));
    {
        let mut i = first;
        while i < end
            invariant first <= i && i <= end;
            decreases end - i;
        {
            vec::set(xs, i, value);
            i = i + 1;
        }
        return;
    }";
    compile(source).unwrap().verify_total().unwrap();
    let bad = source.replace("vec::set(xs, i", "vec::set(xs, watch");
    let err = compile(&bad).unwrap().verify_total().unwrap_err();
    assert_eq!(err.offset, bad.rfind("vec::set"));
    assert!(err.message.contains("outside modifies"));
}

#[test]
fn forwarding_proves_a_subset_for_every_exclusive_argument() {
    let source = format!(
        "{REPLACE}
        fn swap(xs:&mut Vec<i64>, ys:&mut Vec<i64>, i:i64)
            requires 1 <= i && i < vec::len(xs);
            requires vec::len(ys) > 2;
            modifies ys[1..3];
            modifies xs[1..vec::len(xs)];
            ensures vec::len(xs) == old(vec::len(xs));
            ensures vec::len(ys) == old(vec::len(ys));
            ensures vec::get(ys, 1) == old(vec::get(xs, i));
            ensures vec::get(xs, i) == old(vec::get(ys, 1));
        {{
            let a = vec::get(xs, i);
            let b = vec::get(ys, 1);
            replace(xs, i, b);
            replace(ys, 1, a);
            return;
        }}"
    );
    compile(&source).unwrap().verify_total().unwrap();
    for bad in [
        source.replace("replace(ys, 1", "replace(ys, 0"),
        source.replace("replace(xs, i", "replace(xs, 0"),
        source.replace("modifies xs[at..at + 1];", ""),
    ] {
        let err = compile(&bad).unwrap().verify_total().unwrap_err();
        assert!(err.message.contains("call outside modifies"), "{err:?}");
    }
}

#[test]
fn frame_bounds_are_proved_at_entry_even_when_no_store_executes() {
    for (range, reason) in [
        ("-1..0", "invalid modifies"),
        ("0..-1", "invalid modifies"),
        ("1..0", "invalid modifies"),
        ("0..vec::len(xs) + 1", "overflow"),
        ("0..1", "invalid modifies"),
        ("0..vec::get(xs, 0)", "out of bounds"),
    ] {
        let source = format!("fn no_op(xs:&mut Vec<i64>) modifies xs[{range}]; {{return;}}");
        let p = compile(&source).unwrap();
        for err in [p.verify().unwrap_err(), p.verify_total().unwrap_err()] {
            assert!(err.message.contains(reason), "{range}: {err:?}");
        }
    }
}

#[test]
fn a_frame_disallows_length_changes_and_unconstrained_forwarding_on_the_live_path() {
    let source = "fn write(xs:&mut Vec<i64>) requires vec::len(xs) == 1;
        modifies xs[0..1];
        { vec::set(xs, 0, 42); return; }";
    for update in ["let n = vec::pop(xs);", "vec::push(xs, 0);"] {
        let bad = source.replace("vec::set(xs, 0, 42);", update);
        let err = compile(&bad).unwrap().verify_total().unwrap_err();
        assert!(err.message.contains("outside modifies"), "{err:?}");
        let guarded = source.replace(
            "vec::set(xs, 0, 42);",
            &format!("if vec::len(xs) != 1 {{ {update} }}"),
        );
        compile(&guarded).unwrap().verify_total().unwrap();
    }
}

#[test]
fn frames_do_not_make_the_overwritten_region_immutable() {
    let source = format!(
        "{REPLACE}
        fn bad(xs:&mut Vec<i64>) requires vec::len(xs) == 2;
        {{
            let before = vec::get(xs, 1);
            replace(xs, 1, 7);
            assert before == vec::get(xs, 1);
            return;
        }}"
    );
    let err = compile(&source).unwrap().verify_total().unwrap_err();
    assert!(err.message.contains("assertion"), "{err:?}");
}

#[test]
fn a_frame_names_one_exclusive_parameter_and_two_pure_integer_bounds() {
    for (ty, clause) in [
        ("i64", "xs[0..1]"),
        ("Vec<i64>", "xs[0..1]"),
        ("&Vec<i64>", "xs[0..1]"),
        ("&mut Vec<i64>", "other[0..1]"),
        ("&mut Vec<i64>", "xs[false..1]"),
        ("&mut Vec<i64>", "xs[0..u8(1)]"),
        ("&mut Vec<i64>", "xs[0..vec::pop(xs)]"),
        ("&mut Vec<i64>", "xs[0..io::read()]"),
        ("&mut Vec<i64>", "xs[0..1]; modifies xs[1..2]"),
        ("&mut Vec<i64>", "xs[0..result]"),
        ("&mut Vec<i64>", "xs[0..old(1)]"),
    ] {
        let src = format!("fn f(xs:{ty}) -> i64 modifies {clause}; {{ return 0; }}");
        let err = compile(&src).unwrap_err();
        assert!(err.offset.is_some(), "{src}: {err:?}");
    }
}

#[test]
fn diagnostics_mark_the_entry_scope_of_a_range() {
    for bound in ["result", "vec::len(&result)"] {
        let src = format!(
            "fn f(xs:&mut Vec<i64>)->Vec<i64> modifies xs[0..{bound}]; {{ return vec::new(); }}"
        );
        let err = compile(&src).unwrap_err();
        assert!(
            err.message.contains("result is unavailable at entry"),
            "{err:?}"
        );
        assert_eq!(
            err.offset,
            src.find("&result").or_else(|| src.find("result"))
        );
    }
}

#[test]
fn a_loop_havocs_each_modified_vector_once_but_checks_every_store() {
    fn source(end: usize) -> String {
        let stores = (0..8)
            .map(|i| format!("vec::set(xs, {i}, {i});"))
            .collect::<String>();
        format!(
            "fn reset(xs:&mut Vec<i64>) requires vec::len(xs) == 8;
            modifies xs[0..{end}]; {{
                let mut n = 0;
                while n < 4 invariant 0 <= n && n <= 4; decreases 4 - n; {{
                    {stores}
                    n = n + 1;
                }}
                return;
            }}"
        )
    }
    let checked = compile(&source(8)).unwrap().verify_total().unwrap();
    assert_eq!(checked.smt2.matches("(declare-fun ").count(), 2);
    let bad = source(7);
    let err = compile(&bad).unwrap().verify_total().unwrap_err();
    assert!(err.message.contains("outside modifies"));
    assert_eq!(err.offset, bad.rfind("vec::set"));
}

#[test]
fn vector_bounds_are_independent_of_element_updates_in_the_solver() {
    let program = format!(
        "{REPLACE}
        fn run(xs:&mut Vec<i64>, b:bool) requires vec::len(xs) == 40; {{
            {}
            if b {{ vec::push(xs, 3); }} else {{ let x=vec::pop(xs); }}
            replace(xs, 1, 5);
            assert (b && vec::len(xs) == 41) || (!b && vec::len(xs) == 39);
            assert vec::get(xs, 0) == 3;
            return;
        }}",
        (0..40)
            .map(|i| format!("vec::set(xs, {i}, 3);"))
            .collect::<String>()
    );
    let checked = compile(&program).unwrap().verify_total().unwrap();
    // Reading lengths through the element map expands every preceding store.
    assert!(!checked.smt2.contains("#xffffffffffffffff"));
    let bad = program.replace("replace(xs, 1, 5)", "replace(xs, 39, 5)");
    let err = compile(&bad).unwrap().verify_total().unwrap_err();
    assert!(err.message.contains("precondition"), "{err:?}");
}

#[test]
fn clearing_a_payload_preserves_a_network_header_and_an_end_marker() {
    let src = include_str!("../examples/verified/write_range.xeno");
    let valid = compile(src).unwrap();
    valid.verify_total().unwrap();
    let mut out = Vec::new();
    valid.run(&mut &b""[..], &mut out).unwrap();
    assert_eq!(out, b"42\n");

    let damaged = src.replace("2, 4);", "2, 5);");
    let err = compile(&damaged).unwrap().verify_total().unwrap_err();
    assert!(err.message.contains("assertion"), "{err:?}");
}

#[test]
fn a_recursive_call_can_only_narrow_its_parent_range() {
    let src = "fn clear(xs:&mut Vec<i64>, i:i64)
        requires 0 <= i && i <= vec::len(xs);
        modifies xs[i..vec::len(xs)];
        decreases vec::len(xs) - i;
    {
        if i < vec::len(xs) {
            vec::set(xs, i, 0);
            clear(xs, i + 1);
        }
        return;
    }";
    compile(src).unwrap().verify_total().unwrap();

    let wider = src.replace("xs[i..vec", "xs[i & 1..vec");
    let err = compile(&wider).unwrap().verify_total().unwrap_err();
    assert!(err.message.contains("call outside modifies"), "{err:?}");
    assert_eq!(err.offset, wider.rfind("clear"));
}
