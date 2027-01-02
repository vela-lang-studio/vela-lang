use super::{checked, emit, refused, solve, total};
use std::path::Path;

pub(super) fn text(dir: &Path) {
    let program = r#"fn main(){
        let value=first("é\0");
        assert value == 195;
        assert text::len("é\0") == 3;
        assert text::byte("é\0", 1)==169 && text::byte("é\0", 2)==0;
        return;
    }
    fn first(s:str)->i64
        requires text::len(s)>0;
        ensures result==text::byte(s,0);
    {return text::byte(s,0);}"#;
    let script = emit(dir, program);
    assert!(script.starts_with("(set-logic QF_AUFBV)"));
    assert!(script.contains(include_str!("../../src/verification/utf8.smt2")));
    let out = solve(dir, program);
    assert!(
        out.status.success()
            && String::from_utf8_lossy(&out.stdout).contains(" sequence obligations"),
        "{out:?}"
    );
    for index in [-1, 3] {
        let bad = program.replace(", 2)", &format!(", {index})"));
        refused(solve(dir, &bad), "text index obligation counterexample");
    }
    let impossible = "fn main(){return;}
        fn invalid(s:str) requires text::len(s)==1;
        requires text::byte(s,0)==255; {return;}";
    refused(solve(dir, impossible), "inconsistent preconditions");
    let valid = impossible.replace("==255", "==127");
    checked(dir, &valid);
}

pub(super) fn vectors(dir: &Path) {
    let source = "fn main(){
        let mut xs=vec::new(u8);
        vec::push(&mut xs, u8(2));
        vec::push(&mut xs, u8(255));
        let mut ys=xs;
        vec::set(&mut ys, 0, u8(42));
        assert vec::pop(&mut ys)==u8(255);
        assert vec::get(&ys,0)==u8(42);
        assert vec::len(&ys)==1;
        return;
    }";
    checked(dir, source);
    for (from, to, reason) in [
        ("get(&ys,0)", "get(&ys,1)", "vector index"),
        ("set(&mut ys, 0", "set(&mut ys, -1", "vector index"),
        ("u8(42));", "u8(43));", "assertion"),
    ] {
        refused(
            solve(dir, &source.replace(from, to)),
            &format!("{reason} obligation counterexample"),
        );
    }
    let empty = "fn main(){let mut v=vec::new(); let x=vec::pop(&mut v); return;}";
    refused(solve(dir, empty), "empty vector obligation counterexample");
    for ty in ["i8", "u8", "i16", "u16", "i32", "u32", "i64", "u64"] {
        let value = if ty.starts_with('i') { "-2" } else { "255" };
        checked(
            dir,
            &format!(
                "fn main(){{ let mut v=vec::new({ty}); vec::push(&mut v,{ty}({value})); assert vec::pop(&mut v)=={ty}({value}); return; }}"
            ),
        );
    }
    checked(dir, include_str!("../../examples/verified/returned.xeno"));
}

pub(super) fn short_circuit(dir: &Path) {
    let source = "fn main(){return;}
        fn conditional(skip:bool) {
            let mut v=vec::new();
            vec::push(&mut v,42);
            assert skip || (true && vec::pop(&mut v)==42);
            if skip {assert vec::len(&v)==1;} else {assert vec::len(&v)==0;}
            return;
        }";
    checked(dir, source);
    refused(
        solve(dir, &source.replace("==1;", "==0;")),
        "assertion obligation counterexample",
    );
}

pub(super) fn loop_effects(dir: &Path) {
    let wrong = "fn main(){
        let mut xs=vec::new();
        while vec::len(&xs)<3 invariant vec::len(&xs)<=3; {
            assert vec::len(&xs)<2;
            vec::push(&mut xs,7);
        }
        return;
    }";
    refused(solve(dir, wrong), "assertion obligation counterexample");
    let guard = "fn main(){let mut v=vec::new(); vec::push(&mut v,1); while vec::pop(&mut v)==1 {} return;}";
    refused(solve(dir, guard), "empty vector obligation counterexample");
    checked(
        dir,
        "fn main(){
        let mut xs=vec::new(); vec::push(&mut xs,0);
        while vec::get(&xs,0)==0 {vec::set(&mut xs,0,1);}
        assert vec::len(&xs)==1;
        return;
    }",
    );
    checked(dir, include_str!("../../examples/verified/text_bytes.xeno"));
}

pub(super) fn exclusive(dir: &Path) {
    let drain = include_str!("../../examples/verified/drain.xeno");
    let out = total(dir, drain);
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    refused(
        total(dir, &drain.replace("let last = vec::pop(xs);", "")),
        "recursive call decrease obligation counterexample",
    );
    let source = "fn main() {
        let mut v=vec::new();
        vec::push(&mut v,42);
        update(&mut v);
        assert vec::get(&v,0)==5;
        return;
    }
    fn update(xs:&mut Vec<i64>)
        requires vec::len(xs)==1;
        ensures vec::len(xs)==old(vec::len(xs));
        ensures vec::get(xs,0)==5;
    {vec::set(xs,0,5); return;}";
    checked(dir, source);
    refused(
        solve(
            dir,
            &source.replace("ensures vec::len(xs)==old(vec::len(xs));", ""),
        ),
        "vector index obligation counterexample",
    );
    refused(
        solve(dir, &source.replace("ensures vec::get(xs,0)==5;", "")),
        "assertion obligation counterexample",
    );
    let stale = "fn main(){
        let mut xs=vec::new();
        while vec::len(&xs)<3 invariant vec::len(&xs)<=3; {
            assert vec::len(&xs)<2;
            grow(&mut xs);
        }
        return;
    }
    fn grow(xs:&mut Vec<i64>) requires vec::len(xs)<3;
        ensures vec::len(xs)==old(vec::len(xs))+1;
    {vec::push(xs,0); return;}";
    refused(solve(dir, stale), "assertion obligation counterexample");
    refused(
        solve(
            dir,
            &source.replace("ensures vec::len", "modifies xs[0..0]; ensures vec::len"),
        ),
        "write outside modifies range obligation counterexample",
    );
}

pub(super) fn vector_lengths(dir: &Path) {
    let stores = (0..40)
        .map(|i| format!("vec::set(xs, {i}, 3);"))
        .collect::<String>();
    let program = format!(
        "fn main(){{return;}}
        fn run(xs:&mut Vec<i64>, b:bool) requires vec::len(xs)==40; {{
            {stores}
            if b {{vec::push(xs,3);}} else {{let x=vec::pop(xs);}}
            assert (b && vec::len(xs)==41) || (!b && vec::len(xs)==39);
            assert vec::get(xs,0)==3;
            return;
        }}"
    );
    checked(dir, &program);
    // Length tests must not traverse the forty element stores.
    assert!(!emit(dir, &program).contains("#xffffffffffffffff"));
}
