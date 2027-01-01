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
