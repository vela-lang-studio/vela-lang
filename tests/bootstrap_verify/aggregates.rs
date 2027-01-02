use super::{checked, refused, solve, verifier};
use std::path::Path;

#[test]
fn self_hosted_aggregates() {
    let work = verifier("verify");
    records(work.path());
    array_fields(work.path());
    borrowed_fields(work.path());
    arrays(work.path());
    shared_slices(work.path());
    exclusive_slices(work.path());
    borrowed_loop_effects(work.path());
    compare_effects(work.path());
    byte_library(work.path());
}

fn arrays(dir: &Path) {
    let program = "fn write(xs:[i64;3], i:i64)->[i64;3]
        requires 0<=i && i<xs.len();
        ensures result[i]==42;
        ensures i==0 || result[0]==old(xs[0]);
        ensures result.len()==3;
    {let mut out=xs;out[i]=42;return out;}
    fn main(){
        let v=[1,2,3];
        let copy=write(v,2);
        assert v[2]==3 && copy[0]==1 && copy[2]==42;
        assert write([0;3],1)[1]==42;
        return;
    }";
    checked(dir, program);
    for index in ["-1", "3", "4294967296"] {
        for bad in [
            program.replace("out[i]=", &format!("out[{index}]=")),
            program.replace("v[2]==", &format!("v[{index}]==")),
        ] {
            refused(solve(dir, &bad), "array index obligation counterexample");
        }
    }
    refused(
        solve(dir, &program.replace("out[i]=42", "out[i]=41")),
        "postcondition obligation counterexample",
    );
    checked(
        dir,
        "fn main(){let mut a=[u8(1);65536];let b=a;a[65535]=u8(42);assert a[65535]==u8(42) && b[65535]==u8(1);return;}",
    );
    let side_effect = "fn main(){
        let mut xs=vec::new();
        vec::push(&mut xs,7);
        let a=[vec::pop(&mut xs);10];
        assert a[0]==7 && a[9]==7 && vec::len(&xs)==0;
        return;
    }";
    checked(dir, side_effect);
}

fn shared_slices(dir: &Path) {
    let source = "fn head(xs:&[u16])->u16
          requires xs.len()>0;
          ensures result==xs[0];
      {return xs[0];}
      fn small(xs:&[u16]) {assert xs.len()<=32768;return;}
      fn empty(xs:&[u16]) requires xs.len()==0;{return;}
      fn main(){
          let a=[u16(10),u16(20),u16(30)];
          assert head(&a[1..3])==u16(20);
          assert head(&a[..2])==u16(10);
          assert head(&a[2..])==u16(30);
          empty(&a[3..3]);
          return;
      }";
    checked(dir, source);
    for bad in ["-1..3", "1..4", "3..1", "0..4294967296"] {
        refused(
            solve(dir, &source.replace("1..3", bad)),
            "slice bounds obligation counterexample",
        );
    }
    refused(
        solve(dir, &source.replace("return xs[0]", "return xs[1]")),
        "array index obligation counterexample",
    );
    let vectors = "fn use_it(xs:&[u16]) {return;}
        fn relay(v:&Vec<u16>) requires vec::len(v)==32768; {use_it(&v[..]);return;}
        fn main(){let mut v=vec::new(u16);vec::push(&mut v,u16(42));assert (&v[..])[0]==u16(42);return;}";
    checked(dir, vectors);
    refused(
        solve(dir, &vectors.replace("32768", "32769")),
        "slice length obligation counterexample",
    );
}

fn exclusive_slices(dir: &Path) {
    let source = "fn put(xs:&mut [u16])
          requires xs.len()>=2;
          modifies xs[1..2];
          ensures xs[1]==u16(42);
        {xs[1]=u16(42);return;}
        fn relay(xs:&mut [u16])
            requires xs.len()>=4;
            modifies xs[2..3];
            ensures xs[2]==u16(42);
        {put(&mut xs[1..]);return;}
        fn main(){
            let mut xs=[u16(7);6];
            let before=xs;
            relay(&mut xs[1..5]);
            assert xs[2]==u16(7) && xs[3]==u16(42) && xs[4]==u16(7);
            assert xs[0]==u16(7) && xs[5]==u16(7) && before[3]==u16(7);
            return;
        }";
    checked(dir, source);
    for bad in [
        source.replace("modifies xs[1..2];", ""),
        source.replace("put(&mut xs[1..]", "put(&mut xs[2..]"),
    ] {
        refused(
            solve(dir, &bad),
            "call outside modifies range obligation counterexample",
        );
    }
    refused(
        solve(dir, &source.replace("xs[1]=u16(42)", "xs[0]=u16(42)")),
        "write outside modifies range obligation counterexample",
    );
    refused(
        solve(dir, &source.replace("xs[1]=u16(42)", "xs[2]=u16(42)")),
        "array index obligation counterexample",
    );
    let effectful = "fn put(a:&mut [i64]) requires a.len()==1; ensures a[0]==42; {a[0]=42;return;}
        fn main(){
            let mut bounds=vec::new();vec::push(&mut bounds,2);vec::push(&mut bounds,1);
            let mut data=[0;3];
            put(&mut data[vec::pop(&mut bounds)..vec::pop(&mut bounds)]);
            assert data[0]==0 && data[1]==42 && data[2]==0 && vec::len(&bounds)==0;
            return;
        }";
    checked(dir, effectful);
    for sample in [
        include_str!("../../examples/verified/packed_frame.xeno"),
        include_str!("../../examples/verified/vector_window.xeno"),
    ] {
        let out = super::total(dir, sample);
        assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    }
}

fn borrowed_loop_effects(dir: &Path) {
    let fill="fn change(v:&mut Vec<i64>) requires vec::len(v)==1; modifies v[0..1]; {vec::set(v,0,1);return;}
        fn main(){
            let mut v=vec::new();
            vec::push(&mut v,0);
            while vec::get(&v,0)==0 {change(&mut v);}
            assert vec::len(&v)==1;
            return;
        }";
    checked(dir, fill);
    refused(
        solve(dir, &fill.replace("modifies v[0..1];", "")),
        "vector index obligation counterexample",
    );
    let conditional = "fn bump(xs:&mut [u8])->bool
        requires xs.len()>0; modifies xs[0..1]; ensures xs[0]==u8(42) && result;
      {xs[0]=u8(42);return true;}
      fn test(xs:&mut [u8], flag:bool)
        requires xs.len()>=2; modifies xs[0..1]; ensures xs[1]==old(xs[1]);
      {
        let first=xs[0];
        let y=flag && bump(xs);
        if y {assert xs[0]==u8(42);} else {assert xs[0]==first;}
        let mut i=0;
        while i<2 invariant 0<=i && i<=2; decreases 2-i; {xs[0]=u8(i);i=i+1;}
        assert xs.len()>=2;
        return;
      }
      fn main(){return;}";
    checked(dir, conditional);
    refused(
        solve(
            dir,
            &conditional.replace("assert xs.len()>=2;", "assert xs[0]==first;"),
        ),
        "assertion obligation counterexample",
    );
}

fn byte_library(dir: &Path) {
    let source = include_str!("../../std/bytes.xeno");
    let project = |s: &str| format!("#!xeno-library-v1\n1\nwire {} 0\n{s}\n", s.len());
    let out = super::total(dir, &project(source));
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    let corrupted = source.replace("buf[7] = u8(value >> 56);", "buf[7] = u8(0);");
    refused(
        super::total(dir, &project(&corrupted)),
        "postcondition obligation counterexample",
    );
}

fn records(dir: &Path) {
    let counter = include_str!("../../examples/verified/counter.xeno");
    let out = super::total(dir, counter);
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    let data = "pub struct Unit { value:u16 }
        pub fn make(x:u16)->Unit ensures result.value==x; {return Unit{value:x};}";
    let app = "struct Unit { value:i8 }
        fn main(){let u=Unit{value:i8(-1)};let v=data::make(u16(42));
            assert v.value==u16(42) && u.value==i8(-1);return;}";
    let project = format!(
        "#!xeno-project-v1\n2\ndata {} 0\n{data}\napp {} 1 0\n{app}\n",
        data.len(),
        app.len()
    );
    checked(dir, &project);
    refused(
        solve(dir, &project.replace("==u16(42)", "==u16(41)")),
        "assertion obligation counterexample",
    );
    let packet = include_str!("../../examples/verified/packet.xeno");
    checked(dir, packet);
    refused(
        solve(dir, &packet.replace("next.to.port =", "next.from.port =")),
        "postcondition obligation counterexample",
    );
    let source = "struct Pair {x:i8, y:u64}
        struct Outer {a:Pair,b:Pair,z:i32}
        fn change(h:Outer,b:bool)->Outer
            ensures result.a.x==h.a.x && result.a.y==h.a.y;
            ensures result.z==h.z;
            ensures b || result.b.x==h.a.x;
            ensures !b || result.b.x==i8(-42);
            ensures result.b.y==old(h.a.y);
        {
            let mut copy=h;
            copy.b=copy.a;
            if b {copy.b.x=i8(-42);}
            return copy;
        }
        fn main(){
            let mut v=vec::new(i8);
            vec::push(&mut v,i8(-2));vec::push(&mut v,i8(-1));
            let h=Outer{z:i32(-3),b:Pair{x:vec::pop(&mut v),y:u64(0)},a:Pair{y:u64(0xffff_ffff_ffff_ffff),x:vec::pop(&mut v)}};
            assert h.b.x==i8(-1) && h.a.x==i8(-2);
            let copy=change(h,true);
            assert copy.z==i32(-3) && copy.b.y==u64(0xffff_ffff_ffff_ffff);
            assert copy.b.x==i8(-42) && h.b.x==i8(-1);
            return;
        }";
    checked(dir, source);
    refused(
        solve(dir, &source.replace("copy.b=copy.a;", "copy.a=copy.b;")),
        "postcondition obligation counterexample",
    );
}

fn array_fields(dir: &Path) {
    let packet = include_str!("../../examples/verified/inline_frame.xeno");
    checked(dir, packet);
    refused(
        solve(
            dir,
            &packet.replace("return next;", "next.data[0]=u8(0);return next;"),
        ),
        "postcondition obligation counterexample",
    );
    let record = "struct Payload {tag:u8, a:[i16;3], b:[u64;2], c:u8}
        struct Msg {header:u16, inner:Payload, tail:u64}
        fn edit(m:Msg,i:i64)->Msg
            requires 0<=i && i<3;
            ensures result.inner.a[i]==i16(-42);
            ensures result.inner.b[0]==m.inner.b[0];
            ensures result.inner.c==m.inner.c && result.inner.tag==m.inner.tag;
            ensures result.header==m.header && result.tail==m.tail;
        {let mut tmp=m;tmp.inner.a[i]=i16(-42);return tmp;}
        fn main(){
            let data=Payload{a:[i16(-1);3],b:[u64(7);2],tag:u8(9),c:u8(3)};
            let mut m=Msg{header:u16(5),inner:data,tail:u64(9)};
            let copy=edit(m,2);
            m.inner.a=copy.inner.a;
            assert m.inner.a[2]==i16(-42) && data.a[2]==i16(-1);
            assert m.inner.b[1]==u64(7) && copy.inner.c==u8(3);
            return;
        }";
    checked(dir, record);
    refused(
        solve(dir, &record.replace("tmp.inner.a[i]", "tmp.inner.a[3]")),
        "array index obligation counterexample",
    );
}

fn borrowed_fields(dir: &Path) {
    let program = "struct Stripe {tag:u16, data:[u16;6], tail:u64}
        struct Packet {kind:u32, stripe:Stripe, version:u8}
        fn set(xs:&mut [u16], i:i64)
            requires 0<=i && i<xs.len();
            modifies xs[i..i+1];
            ensures xs[i]==u16(42);
        {xs[i]=u16(42);return;}
        fn read(xs:&[u16],i:i64)->u16
            requires 0<=i && i<xs.len();
            ensures result==xs[i];
        {return xs[i];}
        fn work(msg:Packet,i:i64,j:i64)->Packet
            requires 1<=i && i<5;
            requires 0<=j && j<6 && i!=j;
            ensures result.stripe.data[i]==u16(42);
            ensures result.stripe.data[j]==msg.stripe.data[j];
            ensures result.stripe.tag==msg.stripe.tag && result.stripe.tail==msg.stripe.tail;
            ensures result.kind==msg.kind && result.version==msg.version;
        {
            let mut updated=msg;
            set(&mut updated.stripe.data[1..5],i-1);
            assert read(&updated.stripe.data,i)==u16(42);
            return updated;
        }
        fn main(){return;}";
    checked(dir, program);
    refused(
        solve(dir, &program.replace("i-1);", "i);")),
        "call precondition obligation counterexample",
    );
    refused(
        solve(dir, &program.replace("&& i!=j", "")),
        "postcondition obligation counterexample",
    );
    let loop_case = "struct Page {bytes:[u8;65536]}
        fn put(xs:&mut [u8]) requires xs.len()==1; ensures xs[0]==u8(1); {xs[0]=u8(1); return;}
        fn main(){
            let mut p=Page{bytes:[u8(0);65536]};
            while p.bytes[65535]==u8(0) { put(&mut p.bytes[65535..]); }
            assert p.bytes[65535]!=u8(0); return;
        }";
    checked(dir, loop_case);
    refused(
        solve(dir, &loop_case.replace("!=u8(0)", "==u8(0)")),
        "assertion obligation counterexample",
    );
}

// This independent interpreter also runs programs rejected by the verifier.
// A write of the same value is observable to modifies but not to execution.
fn compare_effects(dir: &Path) {
    let check = |source: &str, rejection: Option<&str>, runs: bool| {
        let program = xeno::compile(source).unwrap();
        let proof = program.verify_total();
        let actual = super::total(dir, source);
        if let Some(reason) = rejection {
            let error = proof.unwrap_err();
            assert!(error.message.contains(reason), "{error:?}");
            refused(actual, reason);
        } else {
            proof.unwrap();
            assert!(
                actual.status.success() && actual.stderr.is_empty(),
                "{actual:?}"
            );
        }
        assert_eq!(program.run(&mut &b""[..], &mut Vec::new()).is_ok(), runs);
    };
    let empty = "fn noop(xs:&mut Vec<i64>) requires vec::len(xs)==2;
            modifies xs[2..2]; {return;}
        fn main(){
            let mut v=vec::new(); vec::push(&mut v,1); vec::push(&mut v,2);
            noop(&mut v); assert vec::get(&v,0)==1; return;
        }";
    check(empty, None, true);
    check(
        &empty.replace("2..2", "2..3"),
        Some("invalid modifies range"),
        true,
    );
    check(
        &empty.replace(
            "{return;}",
            "{let n=vec::get(xs,0);vec::set(xs,0,n);return;}",
        ),
        Some("write outside modifies range"),
        true,
    );

    let guard = "struct Packet {pad:u8,body:[i64;3]}
        fn step(xs:&mut [i64])->bool
            requires xs.len()==1;
            modifies xs[0..1];
            ensures result==(old(xs[0])==0);
            ensures xs[0]==1;
        {let before=xs[0];xs[0]=1;return before==0;}
        fn relay(xs:&mut [i64])->bool
            requires xs.len()==1;
            modifies xs[0..1];
            ensures result==(old(xs[0])==0);
            ensures xs[0]==1;
        {return step(&mut xs[..]);}
        fn main(){
            let mut item=Packet{pad:u8(6),body:[20,0,30]};
            let copy=item;
            while false || relay(&mut item.body[1..2])
                invariant 0<=item.body[1] && item.body[1]<=1;
                decreases 1-item.body[1]; {}
            assert item.body[1]==1 && copy.body[1]==0;
            return;
        }";
    check(guard, None, true);
    for bad in ["item.body[1]==0", "copy.body[1]==1"] {
        check(
            &guard.replace("item.body[1]==1 && copy.body[1]==0", bad),
            Some("assertion obligation counterexample"),
            false,
        );
    }
    let swap = "fn swap(x:&mut [i64], y:&mut [i64]) requires x.len()==1 && y.len()==1;
        modifies x[0..1]; modifies y[0..1];
        ensures x[0]==old(y[0]) && y[0]==old(x[0]);
        {let before=x[0];x[0]=y[0];y[0]=before;return;}
        fn main(){let mut a=[7];let mut b=[5];swap(&mut a,&mut b);assert a[0]==5 && b[0]==7;return;}";
    check(swap, None, true);
    let alias = swap.replace("&mut b)", "&mut a)");
    assert!(xeno::compile(&alias).is_err());
    refused(super::total(dir, &alias), "conflicting borrow");
}
