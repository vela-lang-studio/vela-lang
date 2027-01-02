#[path = "support/slices.rs"]
mod support;
use support::{check, trapped};
use xeno::compile;

const EXCHANGE: &str = "
fn change(s:&mut [u8], x:u8) -> u8 {
    let prior=s[0];
    s[0]=x;
    return prior;
}
fn head(s:&[u8])->u8 {return s[0];}
fn edit(v:&mut Vec<u8>) -> i64 {
    let prior=change(&mut v[1..vec::len(&v)], u8(42));
    assert prior==u8(17);
    assert head(&v[..1])==u8(9);
    return i64(head(&v[1..]));
}
fn main()->i64 {
    let mut data=vec::new(u8);
    vec::push(&mut data,u8(9));
    vec::push(&mut data,u8(17));
    let x=edit(&mut data);
    let mut moved=data;
    assert vec::len(&moved)==2 && vec::pop(&mut moved)==u8(x);
    vec::push(&mut moved,u8(33));
    return x;
}";

#[test]
fn a_temporary_window_can_be_observed_without_a_slice_parameter() {
    let src = "fn main()->i64 {
        let mut v=vec::new(u8);
        assert (&v[..]).len()==0;
        vec::push(&mut v,u8(42));
        assert (&mut v[..])[0]==u8(42);
        return i64((&v[..])[0]);
    }";
    check(src, b"42\n");
    compile(src).unwrap().verify_total().unwrap();
    let negative = format!(
        "fn pop(v:&mut Vec<u8>)->i64 {{let x=vec::pop(v);return 0;}} {}",
        src.replace("(&v[..])[0]", "(&v[..])[pop(&mut v)]")
    );
    assert!(
        compile(&negative)
            .unwrap_err()
            .message
            .contains("conflicting borrow")
    );
}

#[test]
fn a_write_through_a_vector_window_survives_return_and_move() {
    check(EXCHANGE, b"42\n");
}

#[test]
fn element_writes_in_a_loop_preserve_length_unless_another_path_can_resize() {
    let source = |writes: &str| {
        format!(
            "
        fn set(s:&mut [u8]) requires s.len()==1; {{s[0]=u8(42); return;}}
        fn put(v:&mut Vec<u8>) requires vec::len(v)==1; modifies v[0..1];
        {{vec::set(v,0,u8(9));return;}}
        fn append(v:&mut Vec<u8>) requires vec::len(v)<9223372036854775807;
            ensures vec::len(v)==old(vec::len(v))+1;
        {{vec::push(v,u8(2));return;}}
        fn update(v:&mut Vec<u8>) requires vec::len(v)==1;
            ensures vec::len(v)==1;
        {{
            let mut i=0;
            while i<2 invariant 0<=i && i<=2; decreases 2-i; {{
                {writes}
                i=i+1;
            }}
            return;
        }}"
        )
    };
    for writes in ["set(&mut v[..]);", "vec::set(v,0,u8(8));", "put(v);"] {
        let src = source(writes);
        compile(&src).unwrap().verify_total().unwrap();
        let wrong = src.replace(
            "ensures vec::len(v)==1;",
            "ensures vec::len(v)==1; ensures vec::get(v,0)==u8(0);",
        );
        let err = compile(&wrong).unwrap().verify_total().unwrap_err();
        assert!(err.message.contains("postcondition"), "{err:?}");
    }
    for writes in [
        "set(&mut v[0..1]); append(v);",
        "append(v); set(&mut v[0..1]);",
        "set(&mut v[0..1]); if i==0 {vec::push(v,u8(2));}",
        "if i==0 {let last=vec::pop(v);} else {put(v);}",
    ] {
        let err = compile(&source(writes))
            .unwrap()
            .verify_total()
            .unwrap_err();
        assert!(err.message.contains("counterexample"), "{writes}: {err:?}");
    }
}

#[test]
fn a_field_exchange_preserves_the_owner_length_and_the_rest_of_the_packet() {
    let src = std::fs::read_to_string("examples/verified/vector_window.xeno").unwrap();
    check(&src, b"42\n");
    compile(&src).unwrap().verify_total().unwrap();
    for (before, after, reason) in [
        (
            "modifies data[at..at + 2];",
            "modifies data[at..at + 1];",
            "modifies range",
        ),
        (
            "&mut data[at..at + 2]",
            "&mut data[at..]",
            "slice out of bounds",
        ),
        (
            "old(vec::get(data, at))",
            "old(vec::get(data, at + 1))",
            "postcondition",
        ),
        (
            "assert vec::get(&packet, 3) == u8(0xff)",
            "assert vec::get(&packet, 3) == u8(0)",
            "assertion",
        ),
    ] {
        assert!(src.contains(before), "{before}");
        let err = compile(&src.replace(before, after))
            .unwrap()
            .verify_total()
            .unwrap_err();
        assert!(err.message.contains(reason), "{before}: {err:?}");
    }
}

#[test]
fn a_large_owner_can_lend_only_windows_that_respect_the_slice_byte_limit() {
    for (ty, limit) in [("u8", 65536), ("i16", 32768), ("u32", 16384), ("i64", 8192)] {
        let prefix = format!(
            "fn accept(s:&[{ty}]) {{ assert s.len()<={limit};return; }}
        fn loan(v:&Vec<{ty}>) requires vec::len(v)=={limit}+1;"
        );
        let src = format!("{prefix}{{accept(&v[1..]);accept(&v[..{limit}]);return;}}");
        compile(&src).unwrap().verify_total().unwrap();
        for range in ["..", "0..", "..vec::len(v)", "0..vec::len(v)"] {
            let src = format!("{prefix}{{accept(&v[{range}]);return;}}");
            let err = compile(&src).unwrap().verify_total().unwrap_err();
            assert_eq!(err.offset, src.rfind('['), "{err:?}");
            assert!(err.message.contains("slice out of bounds"), "{err:?}");
        }
    }
}

#[test]
fn the_byte_limit_is_applied_to_the_window_after_vector_growth() {
    for bits in [8, 16, 32, 64] {
        for sign in ['i', 'u'] {
            let ty = format!("{sign}{bits}");
            let limit = 65536 / (bits / 8);
            let source = format!(
                "fn update(s:&mut [{ty}]) {{
                    if s.len()!=0 {{s[s.len()-1]={ty}(42);}}
                    return;
                }}
                fn size(s:&[{ty}])->i64 {{return s.len();}}
                fn main()->i64 {{
                    let mut v=vec::new({ty});
                    update(&mut v[..]);
                    assert size(&v[..])==0;
                    let mut i=0;
                    while i<{limit}+1 {{
                        vec::push(&mut v,{ty}(17));
                        i=i+1;
                    }}
                    update(&mut v[1..]);
                    assert size(&v[1..])=={limit};
                    assert size(&v[i..])==0;
                    assert vec::get(&v,0)=={ty}(17);
                    return i64(vec::get(&v,{limit}));
                }}"
            );
            check(&source, b"42\n");
            let invalid = source.replace("update(&mut v[1..])", "update(&mut v[0..])");
            let offset = invalid.find("[0..]").unwrap();
            trapped(&invalid, offset, "slice out of bounds", b"");
        }
    }
}

#[test]
fn endpoints_run_once_in_order_before_the_next_argument() {
    let src = "fn mark(i:i64,c:i64)->i64 {io::write(c);return i;}
        fn put(a:&mut [i32], value:i64) {a[0]=i32(value);return;}
        fn main()->i64 {
            let mut v=vec::new(i32);
            vec::push(&mut v,i32(1));
            put(&mut v[mark(0,65)..mark(vec::len(&v),66)],mark(42,67));
            return i64(vec::get(&v,0));
        }";
    check(src, b"ABC42\n");
    let invalid = src.replace("mark(0,65)", "mark(2,65)");
    trapped(
        &invalid,
        invalid.find("[mark").unwrap(),
        "slice out of bounds",
        b"AB",
    );
}

#[test]
fn reserved_capacity_and_released_elements_are_never_in_the_window() {
    for range in ["..2", "..4294967296", "-1..", "1..0", "2..2", "0..-1"] {
        let src = format!(
            "fn size(a:&[u8])->i64 {{return a.len();}}
            fn main()->i64 {{
                let mut data=vec::new(u8);
                vec::push(&mut data,u8(1));vec::push(&mut data,u8(2));
                assert vec::pop(&mut data)==u8(2);
                return size(&data[{range}]);
            }}"
        );
        trapped(&src, src.rfind('[').unwrap(), "slice out of bounds", b"");
    }
}

#[test]
fn the_source_stays_available_for_shared_bound_reads_and_reserved_for_the_whole_call() {
    let helpers = "
    fn observe(v:&Vec<u8>)->i64 {return vec::len(v);}
    fn two(a:&[u8],b:&[u8]) {assert a.len()==b.len();return;}
    fn drop_value(v:Vec<u8>)->i64 {return 0;}
    fn alter(v:&mut Vec<u8>)->i64 {vec::push(v,u8(0));return 0;}
    fn write(a:&mut [u8],i:i64) {a[i]=u8(42);return;}
    fn use_both(a:&[u8],i:i64) {return;}
    fn mix(a:&[u8],b:&mut [u8]) {return;}";
    let source = |body: &str| {
        format!(
            "{helpers}
        fn main() {{
            let mut v=vec::new(u8); vec::push(&mut v,u8(0));
            {body}
            return;
        }}"
        )
    };
    for (body, why) in [
        ("let moved=v;two(&v[..],&moved[..]);", "moved"),
        (
            "while true {two(&v[..],&v[..]);let moved=v;}",
            "previous iteration",
        ),
        ("write(&mut v[alter(&mut v)..],0);", "conflicting borrow"),
        ("write(&mut v[..drop_value(v)],0);", "conflicting borrow"),
        ("write(&mut v[..],observe(&v));", "conflicting borrow"),
        ("use_both(&v[..],alter(&mut v));", "conflicting borrow"),
        ("use_both(&v[..],drop_value(v));", "conflicting borrow"),
        ("mix(&v[..0],&mut v[0..]);", "conflicting borrow"),
        ("let a=&v[..];", "borrow"),
        ("let x=v;write(&mut x[..],0);", "mutable"),
    ] {
        let err = compile(&source(body)).unwrap_err();
        assert!(err.message.contains(why), "{body}: {err:?}");
    }
    compile(&source(
        "two(&v[..],&v[..]);write(&mut v[..observe(&v)],0);",
    ))
    .unwrap();
    let forwarded = format!(
        "{helpers}
        fn fill(v:&mut Vec<u8>) {{write(&mut v[..observe(&v)],0); return;}}"
    );
    compile(&forwarded).unwrap();
    for read in ["observe(v)", "vec::len(v)", "vec::len(&mut v)"] {
        let err = compile(&forwarded.replace("observe(&v)", read)).unwrap_err();
        assert!(
            err.message.contains("conflicting borrow"),
            "{read}: {err:?}"
        );
    }
}
