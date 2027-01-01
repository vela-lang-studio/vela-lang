use vela::compile;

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

const COUNTER: &str = "struct Counter { left:u8, total:i64, right:u16 }
    fn advance(c:Counter) -> Counter
        requires c.total >= 0 && c.total < 42;
        ensures result.left == c.left && result.right == c.right;
        ensures result.total == c.total + 1;
    {
        let mut next = c;
        next.total = next.total + 1;
        return next;
    }
    fn main() -> i64 ensures result == 42; {
        let old = Counter { total: 39, right: u16(10), left: u8(255) };
        let mut now = old;
        while now.total < 42
            invariant now.total >= 39 && now.total <= 42;
            invariant now.left == u8(255) && now.right == u16(10);
            decreases 42 - now.total;
        { now = advance(now); }
        assert old.total == 39;
        now.left = u8(7);
        now.right = u16(0);
        assert old.left == u8(255) && old.right == u16(10);
        assert now.left == u8(7) && now.right == u16(0);
        return now.total;
    }";

#[test]
fn field_updates_preserve_siblings_and_value_copies_across_loops() {
    let program = compile(COUNTER).unwrap();
    program.verify_total().unwrap();
    let mut out = Vec::new();
    program.run(&mut &b""[..], &mut out).unwrap();
    assert_eq!(out, b"42\n");
}
