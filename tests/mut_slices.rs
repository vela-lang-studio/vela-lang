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

#[test]
fn both_effectful_endpoints_run_once_and_fresh_output_observes_the_selected_interval() {
    let src = "fn tick(cell:&mut [i64])->i64
        requires cell.len()==1 && 1<=cell[0] && cell[0]<=2;
        ensures result==old(cell[0]) && cell[0]==result+1;
    { let x=cell[0];cell[0]=x+1;return x; }
    fn put(s:&mut [i64]) requires s.len()==1;ensures s[0]==42;
    { s[0]=42; return; }
    fn main()->i64 ensures result==42; {
        let mut n=[1];
        let mut a=[-1;4];
        put(&mut a[tick(&mut n)..tick(&mut n)]);
        assert n[0]==3;
        assert a[0]==-1 && a[2]==-1 && a[3]==-1;
        return a[1];
    }";
    check(src, b"42\n");
    compile(src).unwrap().verify_total().unwrap();
}

#[test]
fn the_whole_child_may_be_written_only_when_it_fits_its_parents_frame() {
    let src = "fn update(a:&mut [i8]) { if a.len()>0 { a[0]=i8(42); } return; }
    fn bounded(xs:&mut [i8])
        requires xs.len()>=3;
        modifies xs[1..2];
        ensures xs[0]==old(xs[0]) && xs[2]==old(xs[2]);
    {
        update(&mut xs[0..0]);
        update(&mut xs[1..2]);
        return;
    }";
    compile(src).unwrap().verify_total().unwrap();
    for wider in ["&mut xs[..2]", "&mut xs[1..]", "xs"] {
        let bad = src.replace("&mut xs[1..2]", wider);
        let err = compile(&bad).unwrap().verify_total().unwrap_err();
        assert!(err.message.contains("call outside modifies"), "{err:?}");
    }
}

#[test]
fn loop_havoc_and_short_circuit_merge_retain_the_slice_width_and_length() {
    let src = "fn bump(xs:&mut [u8])->bool
        requires xs.len()>0;
        modifies xs[0..1];
        ensures xs[0]==u8(42) && result;
    {xs[0]=u8(42);return true;}
    fn test(xs:&mut [u8], flag:bool)
        requires xs.len()>=2;
        modifies xs[0..1];
        ensures xs[1]==old(xs[1]);
    {
        let first=xs[0];
        let y=flag && bump(xs);
        if y {assert xs[0]==u8(42);} else {assert xs[0]==first;}
        let mut i=0;
        while i<2 invariant 0<=i && i<=2; decreases 2-i; {
            xs[0]=u8(i);
            i=i+1;
        }
        assert xs.len()>=2;
        return;
    }";
    compile(src).unwrap().verify_total().unwrap();
    let wrong = src.replace("assert xs.len()>=2;", "assert xs[0]==first;");
    let err = compile(&wrong).unwrap().verify_total().unwrap_err();
    assert!(err.message.contains("assertion"), "{err:?}");
}

#[test]
fn a_network_word_can_be_stored_in_a_packed_array_without_changing_neighbors() {
    let src = "fn main()->i64 ensures result==42; {
        let mut a=[u8(0xa5);4];
        bytes::store_u16_be(&mut a[1..],u16(0x802a));
        assert a[0]==u8(0xa5) && a[3]==u8(0xa5);
        assert a[1]==u8(0x80);
        return i64(a[2]);
    }";
    check(src, b"42\n");
    compile(src).unwrap().verify_total().unwrap();
}

#[test]
fn every_packed_store_roundtrips_arbitrary_bits_and_preserves_unrelated_bytes() {
    for order in ["be", "le"] {
        for (ty, width) in [("u16", 2), ("u32", 4), ("u64", 8)] {
            let src = format!(
                "fn roundtrip(buf:&mut [u8], at:i64, other:i64, value:{ty}) -> {ty}
                requires 0<=at && at<=buf.len()-{width};
                requires 0<=other && other<buf.len();
                modifies buf[at..at+{width}];
                ensures result==value;
                ensures (other>=at && other<at+{width}) || buf[other]==old(buf[other]);
            {{
                bytes::store_{ty}_{order}(&mut buf[at..],value);
                return bytes::load_{ty}_{order}(&buf[at..]);
            }}"
            );
            compile(&src).unwrap().verify_total().unwrap();
            let short = format!(
                "fn main(){{let mut buf=[u8(0);{}];
                bytes::store_{ty}_{order}(&mut buf,{ty}(42)); return;}}",
                width - 1
            );
            let p = compile(&short).unwrap();
            let err = p.run(&mut &b""[..], &mut Vec::new()).unwrap_err();
            assert_eq!(err.message, "precondition failed");
            let err = p.verify_total().unwrap_err();
            assert_eq!(err.offset, short.find("bytes::"));
            assert!(err.message.contains("call precondition"), "{err:?}");
        }
    }
}

#[test]
fn proving_a_fixed_window_needs_no_shifts_as_wide_as_the_page() {
    let src = "struct Page { head:u32, body:[u8;32], tail:u16 }
        fn edit(p:Page,value:u16)->u16 ensures result==value; {
            let mut q=p;
            bytes::store_u16_le(&mut q.body[30..],value);
            assert q.body[0]==p.body[0] && q.body[29]==p.body[29];
            assert q.head==p.head && q.tail==p.tail;
            return bytes::load_u16_le(&q.body[30..32]);
        }";
    let proof = compile(src).unwrap().verify_total().unwrap();
    assert!(!proof.smt2.contains("(_ zero_extend 192)"));
    let shifted = src.replace("body[30..32]", "body[29..31]");
    let err = compile(&shifted).unwrap().verify_total().unwrap_err();
    assert!(err.message.contains("postcondition"), "{err:?}");
    for bad in ["31..30", "30..33", "30..4294967328"] {
        let src = src.replace("30..32", bad);
        let err = compile(&src).unwrap().verify_total().unwrap_err();
        assert!(err.message.contains("slice out of bounds"), "{err:?}");
    }
}

#[test]
fn packed_fields_use_their_declared_order_across_the_execution_modes() {
    let src = include_str!("../examples/verified/packed_frame.vela");
    check(src, b"42\n");
    compile(src).unwrap().verify_total().unwrap();
    for op in ["store_u16_be", "store_u32_le", "store_u64_be"] {
        let reversed = if op.ends_with("_be") {
            op.replace("_be", "_le")
        } else {
            op.replace("_le", "_be")
        };
        let p = compile(&src.replace(op, &reversed)).unwrap();
        let err = p.verify_total().unwrap_err();
        assert!(err.message.contains("counterexample"), "{err:?}");
    }
}

#[test]
fn an_empty_window_has_no_packed_write_back_and_keeps_all_call_checks() {
    let src = "fn idle(s:&mut [u8]) requires s.len()==0; {return;}
        fn pass(raw:[u8;32])->u8 ensures result==raw[31]; {
            let mut a=raw; idle(&mut a[32..]); return a[31];
        }";
    for window in ["0..0", "16..16", "32..32", "32.."] {
        let p = compile(&src.replace("32..", window)).unwrap();
        let proof = p.verify_total().unwrap();
        assert!(!proof.smt2.contains("bvshl"), "{window}");
    }
    for (window, why) in [
        ("31..", "call precondition"),
        ("33..33", "slice out of bounds"),
    ] {
        let p = compile(&src.replace("32..", window)).unwrap();
        let err = p.verify_total().unwrap_err();
        assert!(err.message.contains(why), "{err:?}");
    }
}

#[test]
#[cfg(target_os = "linux")]
fn invalid_static_endpoints_on_a_full_page_report_the_bound_before_any_write() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("window.vela");
    for window in [
        "65537..65537",
        "4294967297..4294967298",
        "65000..1",
        "-1..2",
    ] {
        let source = format!(
            "fn idle(s:&mut [u8]) {{return;}}
            fn pass(raw:[u8;65536])->u8 ensures result==raw[65535]; {{
                let mut a=raw; idle(&mut a[{window}]); return a[65535];
            }}"
        );
        std::fs::write(&input, source).unwrap();
        let out = std::process::Command::new("sh")
            .args([
                "-c",
                r#"ulimit -c 0 && ulimit -v 600000 && exec "$0" verify "$1" --total"#,
            ])
            .arg(env!("CARGO_BIN_EXE_vela"))
            .arg(&input)
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success() && err.contains("slice out of bounds"),
            "{window}: {err}"
        );
    }
}
