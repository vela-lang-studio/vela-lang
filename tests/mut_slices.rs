#[path = "support/slices.rs"]
mod support;
use support::{check, trapped};
use vela::compile;

#[test]
fn writable_views_require_a_mutable_owner_and_hold_exclusive_access_during_the_call() {
    let prelude = "struct Data { a:[i64;2], b:[i64;2] }
        fn read(a:&[i64])->i64 {return a[0];}
        fn both(a:&mut [i64], b:&mut [i64]){return;}
        fn probe(a:&mut [i64])->i64 {return a.len();}
        fn take(a:&mut [i64], b:i64){return;}
        fn pass(a:&mut [i64]) { take(&mut a[..a.len()], 1); return; }";
    let setup = "let mut p=Data{a:[4,6],b:[8,2]};let mut q=p;";
    let good = format!(
        "{prelude} fn main()->i64 {{
        {setup}
        pass(&mut p.a);
        both(&mut p.a, &mut q.a);
        take(&mut q.b, read(&p.b));
        assert read(&p.a)==p.a[0];
        return probe(&mut p.a[p.b[1]..])+42;
    }}"
    );
    let p = compile(&good).unwrap();
    let mut out = vec![];
    p.run(&mut &b""[..], &mut out).unwrap();
    assert_eq!(out, b"42\n");
    for (bad, why) in [
        ("let a=[0]; pass(&mut a);", "mutable"),
        ("let r=p; pass(&mut r.b);", "mutable"),
        ("pass(&p.a);", "expected &mut [i64]"),
        ("let alias=&mut q.b;", "cannot be stored"),
        ("both(&mut p.a, &mut p.a);", "conflicting borrow"),
        ("both(&mut p.a, &mut p.b);", "conflicting borrow"),
        ("both(&mut p.a[..1], &mut p.a[1..]);", "conflicting borrow"),
        ("take(&mut p.a, read(&p.a));", "conflicting borrow"),
        ("take(&mut p.a, p.a[0]);", "conflicting borrow"),
        ("take(&mut p.a, p.a.len());", "conflicting borrow"),
        ("pass(&mut p.a[..probe(&mut p.a)]);", "conflicting borrow"),
        ("p.a[probe(&mut p.a)]=0;", "conflicting borrow"),
        ("p.a[0]=probe(&mut p.a);", "conflicting borrow"),
        ("let v=p.a[probe(&mut p.b)];", "conflicting borrow"),
    ] {
        let src = format!("{prelude} fn main() {{ {setup} {bad} return; }}");
        let err = compile(&src).unwrap_err();
        assert!(err.message.contains(why), "{bad}: {err:?}");
    }
    for (bad, why) in [
        ("fn f(s:&[u8]){let t=&mut s;return;}", "mutable"),
        (
            "fn f(s:&mut [i64]){both(s,s);return;}",
            "conflicting borrow",
        ),
        (
            "fn f(s:&mut [i64]){take(s,s[0]);return;}",
            "conflicting borrow",
        ),
        (
            "fn f(s:&mut [i64]){take(s,read(&s));return;}",
            "conflicting borrow",
        ),
        (
            "fn f(s:&mut [i64]){take(s,s.len());return;}",
            "conflicting borrow",
        ),
        (
            "fn f(s:&mut [i64]){let e=s[probe(s)];return;}",
            "conflicting borrow",
        ),
        ("fn f(s:&mut [i64])->&mut [i64]{return s;}", "escape"),
        ("pub extern \"C\" fn f(s:&mut [i64]){return;}", "C ABI"),
    ] {
        let err = compile(&format!("{prelude} {bad}")).unwrap_err();
        assert!(err.message.contains(why), "{bad}: {err:?}");
    }
}

const EDIT: &str = r#"
    struct Pair { pad:i64, lane:[u16;5] }
    struct Frame { inner:Pair, code:u8 }
    fn set(xs:&mut [u16], i:i64, v:u16)
        requires 0<=i && i<xs.len();
        ensures xs[i]==v;
        ensures xs.len()==old(xs.len());
    { xs[i]=v; return; }
    fn add(xs:&mut [u16])
        requires xs.len()>=2;
        ensures xs[1]==u16(42);
    { set(&mut xs[1..],0,u16(42));return; }
    fn update(xs:&mut [u16]) { add(xs);return; }
    fn main()->i64 {
        let mut h=Frame{inner:Pair{pad:7,lane:[u16(11);5]}, code:u8(12)};
        let original=h;
        let mut copy=h.inner.lane;
        update(&mut h.inner.lane[1..4]);
        assert h.inner.lane[0]==u16(11) && h.inner.lane[4]==u16(11);
        assert h.inner.lane[1]==u16(11) && h.inner.lane[3]==u16(11);
        assert h.code==u8(12) && h.inner.pad==7;
        assert copy[2]==u16(11);
        assert original.inner.lane[2]==u16(11);
        set(&mut copy, 2, u16(65535));
        assert original.inner.lane[2]==u16(11);
        assert copy[2]==u16(65535);
        return i64(h.inner.lane[2]);
    }"#;

#[test]
fn nested_writes_reach_the_owner_and_leave_prior_copies_unchanged() {
    check(EDIT, b"42\n");
}

#[test]
fn writes_check_the_relative_index_before_the_right_hand_side() {
    for index in [-1, 1, 1i64 << 32, i64::MAX] {
        let src = format!(
            "fn mark(x:i64,c:i64)->i64 {{io::write(c);return x;}}
           fn bad(s:&mut [i64]) {{ s[mark({index},65)]=mark(0,66);return; }}
           fn main(){{let mut x=[0;4];bad(&mut x[1..2]);return;}}"
        );
        trapped(
            &src,
            src.find("[mark").unwrap(),
            "array index out of bounds",
            b"A",
        );
    }
}

#[test]
fn by_value_arguments_and_element_reads_are_captured_before_sibling_writes() {
    let src = "struct R { a:[i64;2] }
    fn mark(x:&mut [i64])->i64 { x[0]=99;return 10; }
    fn pair(old:R,y:i64)->i64 { return old.a[0]+y; }
    fn read(old:[i64;2], y:i64)->i64 { return old[0]+y; }
    fn main()->i64 {
        let mut item=R{a:[32,0]};
        assert pair(item,mark(&mut item.a))==42;
        assert item.a[0]==99;
        item.a[0]=32;
        assert read(item.a,mark(&mut item.a))==42;
        let mut a=[32,0];
        assert read(a,mark(&mut a))==42;
        a[0]=32;
        assert a[0]+mark(&mut a)==42;
        a[0]=0;
        let mut b=[0;2];
        b[a[0]]=mark(&mut a);
        assert b[0]==10;
        return 42;
    }";
    check(src, b"42\n");
}

#[test]
fn a_write_contract_covers_the_shifted_subrange_and_retains_its_neighbors() {
    let src = "fn replace(a:&mut [u16],i:i64,value:u16)
        requires 0<=i && i<a.len();
        modifies a[i..i+1];
        ensures a[i]==value;
        ensures a.len()==old(a.len());
    { a[i]=value;return; }
    fn forward(xs:&mut [u16], i:i64)
        requires 1<=i && i<xs.len()-1;
        modifies xs[i..i+1];
        ensures xs[i]==u16(42);
        ensures xs[i-1]==old(xs[i-1]) && xs[i+1]==old(xs[i+1]);
    { replace(&mut xs[1..],i-1,u16(42));return; }
    struct Payload { prefix:u64, data:[u16;6], tail:u8 }
    struct Message { flags:i32, payload:Payload, suffix:u32 }
    fn work(msg:Message,i:i64,other:i64)->Message
        requires 2<=i && i<4;
        requires 0<=other && other<6 && other!=i;
        ensures result.payload.data[i]==u16(42);
        ensures result.payload.data[other]==msg.payload.data[other];
        ensures result.payload.prefix==msg.payload.prefix;
        ensures result.payload.tail==msg.payload.tail;
        ensures result.flags==msg.flags && result.suffix==msg.suffix;
    {
        let mut h=msg;
        forward(&mut h.payload.data[1..5],i-1);
        return h;
    }";
    compile(src).unwrap().verify_total().unwrap();
    for (bad, why) in [
        (src.replace("a[i]=value;", "a[i]=a[i];"), "postcondition"),
        (
            src.replace("modifies a[i..i+1]", "modifies a[i..i]"),
            "write outside modifies",
        ),
        (
            src.replace("xs[1..],i-1", "xs[1..],i"),
            "call outside modifies",
        ),
        (
            src.replace("requires 1<=i", "requires 0<=i"),
            "array index out of bounds",
        ),
        (
            src.replace(
                "result.payload.data[i]==u16(42)",
                "result.payload.data[i]==msg.payload.data[i]",
            ),
            "postcondition",
        ),
    ] {
        let err = compile(&bad).unwrap().verify_total().unwrap_err();
        assert!(err.message.contains(why), "{why}: {err:?}");
    }
}
