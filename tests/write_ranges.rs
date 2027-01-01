use vela::compile;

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
