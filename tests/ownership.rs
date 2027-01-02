use xeno::compile;

const PRELUDE: &str = "
    fn consume(v: Vec<i64>) { return; }
    fn identity(v: Vec<i64>) -> Vec<i64> { return v; }
    fn write_one(x: &mut Vec<i64>, n: i64) { vec::push(x, n); return; }
    fn copy(x: &Vec<i64>, y: &mut Vec<i64>) { vec::push(y, vec::get(x, 0)); return; }
    fn both(x: &Vec<i64>, y: &Vec<i64>) -> i64 { return vec::len(x) + vec::len(y); }
";

fn program(body: &str) -> String {
    format!(
        "{PRELUDE} fn main() {{ let mut a = vec::new(); vec::push(&mut a, 21); {body} return; }}"
    )
}

fn reject(body: &str, message: &str) {
    let src = program(body);
    let err = compile(&src).expect_err(body);
    assert!(
        err.message.contains(message),
        "{body} produced {}",
        err.render("input", &src)
    );
}

#[test]
fn moving_a_vector_invalidates_the_old_binding_until_reassigned() {
    reject("let b = a; let n = vec::len(&a);", "moved");
    reject("consume(a); consume(a);", "moved");
    let src = program("let b = a; a = identity(b); io::println(vec::get(&a, 0));");
    let mut bytes = Vec::new();
    compile(&src)
        .unwrap()
        .run(&mut &b""[..], &mut bytes)
        .unwrap();
    assert_eq!(bytes, b"21\n");
}

#[test]
fn a_call_holds_each_argument_borrow_until_it_returns() {
    reject("copy(&a, &mut a);", "borrow");
    reject("write_one(&mut a, vec::get(&a, 0));", "borrow");
    reject("let b = &a;", "cannot be stored");
    reject("let b = vec::new(); vec::push(&mut b, 1);", "mutable");
    for source in [
        "fn escape(x: &Vec<i64>) -> &Vec<i64> { return x; }",
        "fn escalate(x: &Vec<i64>) { vec::push(&mut x, 1); return; }",
        "fn f(x: &mut Vec<i64>, y: Vec<i64>) { return; } fn main(){ let mut a=vec::new(); f(&mut a, a); return; }",
    ] {
        assert!(compile(source).is_err(), "accepted {source}");
    }
    let src = program(
        "let n = both(&a, &a); write_one(&mut a, n); let mut b = vec::new(); copy(&a, &mut b);",
    );
    compile(&src).unwrap();
}

#[test]
fn control_flow_only_joins_paths_that_can_reach_the_next_use() {
    reject("if true { consume(a); } let n = vec::len(&a);", "moved");
    reject(
        "if true { consume(a); } else { a = vec::new(); } consume(a);",
        "moved",
    );
    reject("while true { consume(a); }", "moved");
    for body in [
        "if true { consume(a); return; } consume(a);",
        "if true { consume(a); } else { consume(a); }",
        "while true { consume(a); a = vec::new(); } consume(a);",
        "while false { consume(a); return; } consume(a);",
        "while false { let inner = vec::new(); consume(inner); }",
    ] {
        compile(&program(body)).unwrap_or_else(|e| panic!("{body} {e:?}"));
    }
}

#[test]
fn loops_track_live_inputs_once_even_under_deep_nesting() {
    let mut source = String::from("fn use_vec(x: Vec<i64>) { return; } fn main() {");
    for i in 0..35 {
        source.push_str(&format!(
            "let mut v{i}=vec::new(); while false {{ v{i}=vec::new(); use_vec(v{i});"
        ));
    }
    source.push_str(&"}".repeat(35));
    source.push_str("return; }");
    compile(&source).unwrap();
}

#[test]
fn nested_loops_propagate_reads_before_definite_reinitialization() {
    reject(
        "while true { while false { let n = vec::len(&a); } consume(a); }",
        "moved",
    );
    reject(
        "while true { if false { a = vec::new(); } consume(a); }",
        "moved",
    );
    reject(
        "while true { if true { consume(a); return; } consume(a); }",
        "moved",
    );
    reject(
        "while false { a = vec::new(); consume(a); } consume(a);",
        "moved",
    );
    compile(&program(
        "while false { if true { a = vec::new(); } else { a = vec::new(); } consume(a); }",
    ))
    .unwrap();
}

#[test]
fn type_arguments_can_touch_assignment_without_changing_greater_equal() {
    compile("fn main() { let a:Vec<i64>=vec::new(); assert vec::len(&a)>=0; return; }").unwrap();
}
