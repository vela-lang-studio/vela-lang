use super::{checked, refused, solve, verifier};
use std::path::Path;

#[test]
fn self_hosted_aggregates() {
    let work = verifier("verify");
    arrays(work.path());
    shared_slices(work.path());
    exclusive_slices(work.path());
    borrowed_loop_effects(work.path());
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
    let vectors="fn use_it(xs:&[u16]) {return;}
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
