use xeno::compile;

#[test]
fn integer_layout_is_constant_in_code_and_contracts() {
    for (name, size) in [
        ("u8", 1),
        ("i8", 1),
        ("u16", 2),
        ("i16", 2),
        ("u32", 4),
        ("i32", 4),
        ("u64", 8),
        ("i64", 8),
    ] {
        let src = format!(
            "fn main() -> i64
            ensures result == mem::size_of({name});
            {{ return mem::align_of({name}); }}"
        );
        let program = compile(&src).unwrap();
        program.verify_total().unwrap();
        let mut out = Vec::new();
        program.run(&mut &b""[..], &mut out).unwrap();
        assert_eq!(out, format!("{size}\n").as_bytes());
    }
}

#[test]
fn public_record_layout_includes_inter_field_and_trailing_padding() {
    let src = "pub struct Header { tag: u8, count: u32, stamp: i64, state:u16, }
        fn main() -> i64
            ensures mem::offset_of(Header, count) == 4;
            ensures mem::offset_of(Header, stamp) == 8;
            ensures result == 24;
        {
            assert mem::offset_of(Header, tag) == 0;
            assert mem::offset_of(Header, state) == 16;
            assert mem::align_of(Header) == 8;
            return mem::size_of(Header);
        }";
    let program = compile(src).unwrap();
    program.verify_total().unwrap();
    let mut out = Vec::new();
    program.run(&mut &b""[..], &mut out).unwrap();
    assert_eq!(out, b"24\n");
}

#[test]
fn records_are_nominal_values_and_fields_evaluate_once_in_source_order() {
    let src = r#"struct Pair { left: i64, right: u8 }
        fn read_pair() -> Pair
            ensures result.right == u8(2);
        {
            return Pair { right: u8(io::read()), left: io::read() };
        }
        fn sum(pair: Pair) -> i64 {
            return pair.left + i64(pair.right);
        }
        fn main() -> i64 {
            let pair: Pair = read_pair();
            let copy = pair;
            assert sum(copy) == sum(pair);
            return sum(pair);
        }"#;
    let program = compile(src).unwrap();
    let mut out = Vec::new();
    program.run(&mut &[2, 40][..], &mut out).unwrap();
    assert_eq!(out, b"42\n");
}

#[test]
fn a_public_function_cannot_expose_a_private_record_type() {
    let err = compile("struct Hidden { a:u8 } pub fn use_it(x:Hidden) { return; }").unwrap_err();
    assert!(err.message.contains("private struct"), "{err:?}");
}

#[test]
fn validated_return_values_keep_every_field_and_check_each_initializer() {
    let src = "struct Pair { a: u8, b: i64, c:u16 }
        fn make(x:u8) -> Pair
            ensures result.a == x;
            ensures result.b == 40;
            ensures result.c == u16(17);
        { return Pair { c: u16(17), b: 40, a:x }; }
        fn main() -> i64 ensures result == 42; {
            assert make(u8(4)).c == u16(17);
            let p = make(u8(2));
            return p.b + i64(p.a);
        }";
    compile(src).unwrap().verify_total().unwrap();
    let bad = src.replace("b: 40,", "b: 39,");
    let error = compile(&bad).unwrap().verify().unwrap_err();
    assert!(error.message.contains("postcondition"), "{error:?}");
}

#[test]
fn a_record_counterexample_names_fields_and_ignores_padding() {
    let src = "struct Packet { kind: i8, flags:u64, size:u16 }
        fn inspect(slot: u8, value: Packet, xs: &Vec<i64>)
            requires slot == u8(1);
            requires value.kind == i8(-128);
            requires value.flags == ~u64(0);
            requires value.size == u16(42);
            requires vec::len(xs) == 0;
        { assert value.kind >= i8(0); return; }";
    let err = compile(src).unwrap().verify_total().unwrap_err();
    for fact in [
        "assertion obligation counterexample",
        "slot=1",
        "value.kind=-128",
        "value.flags=18446744073709551615",
        "value.size=42",
        "len(xs)=0",
    ] {
        assert!(err.message.contains(fact), "{err:?}");
    }
}

const COUNTER: &str = include_str!("../examples/verified/counter.xeno");

#[test]
fn field_updates_preserve_siblings_and_value_copies_across_loops() {
    let program = compile(COUNTER).unwrap();
    program.verify_total().unwrap();
    let mut out = Vec::new();
    program.run(&mut &b""[..], &mut out).unwrap();
    assert_eq!(out, b"42\n");
}

#[test]
fn writing_a_nested_field_keeps_every_other_field_and_the_old_value() {
    let program = compile(include_str!("../examples/verified/packet.xeno")).unwrap();
    program.verify_total().unwrap();
    let mut out = Vec::new();
    program.run(&mut &b""[..], &mut out).unwrap();
    assert_eq!(out, b"42\n");
}

#[test]
fn nested_counterexamples_report_the_exact_path_and_signed_leaf_value() {
    let src = "struct Info { tag:u8, amount:i16 }
        struct Packet { before:Info, length:u32, after:Info }
        fn accept(p:Packet)
            requires p.after.amount == i16(-3);
            requires p.before.tag == u8(255);
        { assert p.after.amount <= i16(-4); return; }";
    let err = compile(src).unwrap().verify().unwrap_err();
    assert!(err.message.contains("p.after.amount=-3"), "{err:?}");
    assert!(err.message.contains("p.before.tag=255"), "{err:?}");
}

#[test]
fn types_with_the_same_fields_are_distinct_and_diagnosed_by_name() {
    let prefix = "struct Bytes{count:u32} struct Pages{count:u32} struct Request{size:Bytes}
        fn accept(size:Bytes){ return; }";
    for body in [
        "fn f(x:Pages)->Bytes{return x;}",
        "fn f(x:Pages){let y:Bytes=x; return;}",
        "fn f(x:Pages){accept(x); return;}",
        "fn f(x:Pages)->Request{return Request{size:x};}",
        "fn f(x:Pages,z:Bytes){let mut y=z;y=x;return;}",
    ] {
        let err = compile(&format!("{prefix} {body}")).unwrap_err();
        assert!(
            err.message.contains("expected Bytes, found Pages"),
            "{body} => {err:?}"
        );
    }
}

#[test]
fn records_reject_partial_initialization_invalid_layout_and_aliases() {
    let prefix = "struct Pair { x: i64, y:u8 } ";
    for (body, reason) in [
        ("struct Empty{}", "empty struct"),
        ("struct Pair{one:u32}", "duplicate struct"),
        ("struct Bad{a:u32, a:u8}", "duplicate field"),
        ("struct Bad{owned:Vec<i64>}", "integer or struct"),
        ("struct Bad{borrow:&Vec<i64>}", "integer or struct"),
        ("struct Bad{ptr:str}", "integer or struct"),
        ("pub struct Bad{v:Pair}", "private struct"),
        ("fn bad(){let p=Pair{x:1};return;}", "missing field 'y'"),
        (
            "fn bad(){let p=Pair{x:1,x:2,y:u8(2)};return;}",
            "duplicate field",
        ),
        ("fn bad(){let p=Pair{x:1,z:u8(2)};return;}", "unknown field"),
        ("fn bad(){let p=Pair{x:1,y:2};return;}", "expected u8"),
        ("fn bad(p:Pair){p.y=u8(3);return;}", "immutable"),
        ("fn bad(p:Pair){let x=p.z;return;}", "unknown field"),
        ("fn bad(p:Pair){let x=p.x.z;return;}", "expected a struct"),
        (
            "fn bad(){let x=mem::offset_of(Pair,missing);return;}",
            "unknown field",
        ),
        (
            "fn bad(){let x=mem::size_of(Vec<i64>);return;}",
            "requested layout",
        ),
        (
            "fn bad(){let x=mem::align_of(str);return;}",
            "requested layout",
        ),
        (
            "fn bad(){let x=mem::offset_of(u32,z);return;}",
            "requested layout",
        ),
        ("fn bad(){let x=Pair{x:1,y:u8(2)} return;}", "expected ';'"),
        ("extern \"C\" fn outside(x:Pair);", "public struct"),
        (
            "pub struct Bad{switch:u32} extern \"C\" fn outside(b:Bad);",
            "reserved C symbol",
        ),
    ] {
        let err = compile(&format!("{prefix} {body}")).unwrap_err();
        assert!(err.message.contains(reason), "{body}: {err:?}");
    }
}

#[test]
fn record_depth_and_layout_growth_are_checked_before_creating_a_frame() {
    for (fields, limit, diagnostic) in [
        ("x:Prev", 64, "nesting limit"),
        ("x:Prev,y:Prev", 14, "65536 bytes"),
    ] {
        let mut src = "struct R0 { x:i64 }".to_string();
        for i in 1..=limit {
            let fields = fields.replace("Prev", &format!("R{}", i - 1));
            src += &format!(" struct R{i} {{ {fields} }}");
        }
        let err = compile(&src).unwrap_err();
        assert!(err.message.contains(diagnostic), "{err:?}");
    }
}

#[test]
fn a_pure_constructor_is_valid_in_an_entry_or_exit_condition() {
    let source = "struct Entry { value:i64 } struct Outer { nested:Entry }
        fn positive(n:i64)->i64
            requires Outer { nested: Entry { value:n } }.nested.value >= 0;
            ensures result == Entry { value:n }.value;
        { return n; }
        fn main()->i64 { return positive(42); }";
    let program = compile(source).unwrap();
    program.verify_total().unwrap();
    let mut out = Vec::new();
    program.run_jit(&mut &b""[..], &mut out).unwrap();
    assert_eq!(out, b"42\n");
    let effect = source.replace("value:n", "value:io::read()");
    assert!(compile(&effect).unwrap_err().message.contains("contracts"));
    let missing = source.replace(".value;\n", ".value\n");
    assert!(compile(&missing).unwrap_err().message.contains("';'"));
}

#[test]
fn large_record_witnesses_mark_omitted_fields_and_retain_scalar_inputs() {
    let mut source = String::from("struct Cell0 { value:u8 }\n");
    for i in 1..=8 {
        let child = i - 1;
        source.push_str(&format!(
            "struct Cell{i} {{ a:Cell{child}, b:Cell{child} }}\n"
        ));
    }
    source.push_str(
        "fn check(page:Cell8, count:i64)
        requires count == 42;
        ensures page.b.b.b.b.b.b.b.b.value == u8(0);
        { return; }",
    );
    let error = compile(&source).unwrap().verify().unwrap_err();
    assert!(error.message.contains("counterexample"));
    assert!(error.message.contains("page.a.a.a.a.a.a.a.a.value="));
    assert!(error.message.contains("omitted"));
    assert!(error.message.contains("count=42"));
    assert!(error.message.len() < 3000);
}
