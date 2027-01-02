use super::Session;

pub(super) fn check(session: &Session) {
    slice_lengths(session);
    slice_reads(session);
    slice_fields(session);
    slice_windows(session);
    slice_diagnostics(session);
    slice_widths(session);
    slice_inputs(session);
    exclusive_forwarding(session);
    exclusive_conflicts(session);
    exclusive_diagnostics(session);
    slice_writes(session);
    capture_before_writing(session);
    slice_ranges(session);
    slice_snapshots(session);
    slice_limits(session);
    packed_frame(session);
}

fn slice_lengths(session: &Session) {
    session.expect(
        "fn size(xs:&[u16])->i64 {return xs.len();}
        fn main()->i64 {
            let a=[u16(1);40];
            let b=[u16(2);2];
            return size(&a)+size(&b);
        }",
        b"",
        b"42\n",
    );
}

fn slice_reads(session: &Session) {
    let src = "fn at(xs:&[i16],i:i64)->i16
        ensures result==old(xs[i]);
        {return xs[i];}
        fn forward(s:&[i16],j:i64)->i16 {return at(s,j);}
        fn main()->i64{
            let a=[i16(-32768),i16(42)];
            assert forward(&a,0)==i16(-32768);
            return i64(forward(&a,1));
        }";
    session.expect(src, b"", b"42\n");
    for i in [-1, 2, 1_i64 << 32, i64::MAX] {
        session.trap(
            &src.replace("&a,1", &format!("&a,{i}")),
            "array index out of bounds",
        );
    }
}

fn slice_fields(session: &Session) {
    session.expect(
        "struct Block{bytes:[u8;5],tail:u16}
        struct Frame { tag:u8, data:Block, more:[u8;2] }
        fn combine(x:&[u8],y:&[u8])->i64 {
            return i64(x[x.len()-1])+i64(y[0]);
        }
        fn pass(s:&[u8],p:Frame)->i64 {
            assert (&p.data.bytes).len()==5 && (&p.more)[0]==u8(2);
            return combine(&s,&p.more);
        }
        fn main()->i64 {
            let frame=Frame{tag:u8(1),data:Block{tail:u16(7),bytes:[u8(40);5]},more:[u8(2);2]};
            return pass(&frame.data.bytes,frame);
        }",
        b"",
        b"42\n",
    );
}

fn slice_windows(session: &Session) {
    session.expect(
        "fn size(s:&[u8])->i64 {return s.len();}
        fn head(s:&[u8])->u8 {return s[0];}
        fn pick(s:&[u8],n:i64)->u8
            requires 0<=n && n<s.len();
            ensures result==old((&s[n..])[0]);
        {
            assert size(&s[..n])==n;
            assert size(&s[n..n])==0;
            return head(&s[n..]);
        }
        fn main()->i64 {
            let a=[u8(7),u8(8),u8(42),u8(9)];
            assert size(&a[..])==4 && size(&a[4..])==0;
            return i64(pick(&a[1..3],1));
        }",
        b"",
        b"42\n",
    );
}

fn slice_diagnostics(session: &Session) {
    for (bad, reason) in [
        (
            "fn f(a:&[i8]){return;} fn g(){let a=[u8(1)]; f(&a[..]);return;}",
            "expected &[i8], found &[u8]",
        ),
        ("fn f(a:&[i8])->&[i8]{return a;}", "cannot return a borrow"),
        ("fn f(a:&[i8]){let b=a;return;}", "cannot store a borrow"),
        (
            "fn f(a:&[i8]){let b=&a[0..1];return;}",
            "cannot store a borrow",
        ),
        (
            "fn f(a:&[i8]){let b=vec::len(a);return;}",
            "expected vector borrow",
        ),
        ("fn f(a:&[i8]){let b=&a[0];return;}", "expected .."),
        (
            "fn f(a:&[i8]){let b=(&a[false..]).len();return;}",
            "expected i64, found bool",
        ),
        (
            "fn f(a:&[i8]){let b=(&a[..u8(0)]).len();return;}",
            "expected i64, found u8",
        ),
        (
            "fn f(a:&[i8]){a[0]=i8(0);return;}",
            "cannot write to a shared slice",
        ),
        (
            "fn f(a:&[i8]) ensures old(a).len()==1;{return;}",
            "old needs a copyable value",
        ),
        (
            "fn f(a:&[i8]) ensures old(&a[0..1]).len()==1;{return;}",
            "old needs a copyable value",
        ),
        (
            "fn f(a:&[i8]) requires (&a[0..io::read()]).len()==1;{return;}",
            "calls are not allowed",
        ),
        (
            "fn f(a:&[i8]) requires a[false]==i8(0);{return;}",
            "expected i64, found bool",
        ),
        (
            "fn f(a:&[bool]){return;}",
            "expected an integer slice element type",
        ),
        (
            "fn f(a:&[u8]){let n=mem::size_of(&[u8]);return;}",
            "expected a type with the requested layout",
        ),
        (
            "struct Hidden{data:&[u8]}",
            "expected an integer or struct field",
        ),
    ] {
        session.reject_at_seed_offset(&format!("{bad} fn main(){{return;}}"), reason);
    }
}

fn slice_widths(session: &Session) {
    let mut source = String::new();
    let mut main = String::from("fn main()->i64 {");
    for (ty, edge) in [
        ("i8", "-128"),
        ("u8", "255"),
        ("i16", "-32768"),
        ("u16", "65535"),
        ("i32", "-2147483648"),
        ("u32", "4294967295"),
        ("i64", "-9223372036854775808"),
        ("u64", "0xffffffffffffffff"),
    ] {
        source += &format!(
            "struct M_{ty}{{tag:u8,a:[{ty};5],tail:u8}}
            struct P_{ty}{{tag:u8,m:M_{ty}}}
            fn read_{ty}(a:&[{ty}],b:&[{ty}],i:i64)->{ty}
                requires a.len()==1 && 0<=i && i<b.len();
                ensures result==old(b[i]);
            {{
                assert a[0]=={ty}(1);
                return b[i];
            }}
            fn forward_{ty}(x:&[{ty}])->{ty}
                requires x.len()==3;
                ensures result==(&x[1..])[1];
            {{
                return read_{ty}(&x[..1],&x[1..],1);
            }}
            fn set_{ty}(a:&mut [{ty}],i:i64,v:{ty})
                requires 0<=i && i<a.len();
                ensures a[i]==v && a.len()==old(a.len());
                ensures a[0]==old(a[0]);
            {{
                a[i]=v;
                return;
            }}
            fn patch_{ty}(a:&mut [{ty}]){{
                set_{ty}(&mut a[1..a.len()],1,{ty}({edge}));
                return;
            }}
            fn run_{ty}(){{
                let a=[{ty}(0),{ty}(1),{ty}(2),{ty}({edge}),{ty}(4)];
                let p=P_{ty}{{tag:u8(3),m:M_{ty}{{tag:u8(8),a:a,tail:u8(7)}}}};
                assert forward_{ty}(&p.m.a[1..4])=={ty}({edge});
                assert read_{ty}(&a[1..2],&p.m.a,4)=={ty}(4);
                let mut q=p;
                q.m.a[3]={ty}(3);
                let before=q;
                patch_{ty}(&mut q.m.a[1..4]);
                assert q.m.a[3]=={ty}({edge}) && before.m.a[3]=={ty}(3);
                assert q.m.a[0]=={ty}(0) && q.m.a[1]=={ty}(1);
                assert q.m.a[2]=={ty}(2) && q.m.a[4]=={ty}(4);
                assert q.tag==u8(3) && q.m.tag==u8(8) && q.m.tail==u8(7);
                return;
            }}"
        );
        main += &format!("run_{ty}();");
    }
    source += &main;
    source += "return 42;}";
    session.expect(&source, b"", b"42\n");
}

fn slice_inputs(session: &Session) {
    let src = "fn mark(c:i64,n:i64)->i64{io::write(c);return n;}
        fn bound(raw:i64)->i64{
            if raw==200{return 4294967296;}
            if raw==201{return 9223372036854775807;}
            if raw==202{return -9223372036854775808;}
            return raw-1;
        }
        fn read(a:&[u16],i:i64)->i64{
            io::write(67);
            return i64(a[i]);
        }
        fn write(a:&mut [u16],i:i64) {
            a[mark(67,i)]=u16(mark(68,50+a.len()));
            return;
        }
        fn sub(a:&mut [u16],lo:i64,hi:i64,i:i64,edit:bool)->i64 {
            if edit {
                write(&mut a[mark(65,lo)..mark(66,hi)],i);
                return i64(a[lo+i]);
            }
            return read(&a[mark(65,lo)..mark(66,hi)],i);
        }
        fn main()->i64 {
            let mut a=[u16(99),u16(40),u16(41),u16(42),u16(98)];
            let x=sub(&mut a[1..4],bound(io::read()),bound(io::read()),bound(io::read()),io::read()==1);
            assert a[0]==u16(99) && a[4]==u16(98);
            return x;
        }";
    let program = session.compile_program(src);
    let mut inputs = Vec::new();
    for start in 0..=4 {
        for stop in 0..=5 {
            for index in 0..=4 {
                inputs.push([start, stop, index]);
            }
        }
    }
    for large in [200, 201, 202] {
        inputs.extend([
            [large, 4, 1],
            [1, large, 1],
            [large, large, 1],
            [1, 4, large],
        ]);
    }
    for [lo, hi, i] in inputs {
        for edit in [0, 1] {
            let input = [lo, hi, i, edit];
            let out = session.compare(src, &program, &input);
            let (reason, expected) = if lo == 0 || hi > 4 || lo > hi {
                ("slice out of bounds", String::from("AB"))
            } else if i == 0 || i > hi - lo {
                ("array index out of bounds", String::from("ABC"))
            } else if edit == 1 {
                ("", format!("ABCD{}\n", 50 + hi - lo))
            } else {
                ("", format!("ABC{}\n", 38 + lo + i))
            };
            assert_eq!(out.stdout, expected.as_bytes(), "{input:?}");
            assert_eq!(out.status.success(), reason.is_empty(), "{input:?}");
            assert!(
                String::from_utf8_lossy(&out.stderr).contains(reason),
                "{out:?}"
            );
        }
    }
}

fn exclusive_forwarding(session: &Session) {
    session.expect(
        "fn read(s:&[i64])->i64 {return s[0];}
        fn f(s:&mut [i64])->i64 {return read(&s[..s.len()]);}
        fn pass(s:&mut [i64])->i64 {return f(s);}
        fn main()->i64 {
            let mut a=[7,42,9];
            return pass(&mut a[1..a.len()]);
        }",
        b"",
        b"42\n",
    );
}

fn exclusive_conflicts(session: &Session) {
    let prelude = "struct Row { a:[i64;2], b:[i64;2], n:i64 }
        fn read(s:&[i64])->i64 {return s[0];}
        fn probe(s:&mut [i64])->i64 {return s.len();}
        fn take(s:&mut [i64], n:i64) {return;}
        fn both(a:&mut [i64], b:&mut [i64]) {return;}
        fn pair(a:&[i64], b:&mut [i64]) {return;}
        fn copy(a:&mut [i64], b:Row) {return;}
        fn arr(a:&mut [i64], b:[i64;2]) {return;}";
    let setup = "let mut p=Row{a:[1,2],b:[3,4],n:1}; let mut q=p;";
    session.expect(
        &format!(
            "{prelude} fn main()->i64 {{ {setup}
            both(&mut p.a, &mut q.a);
            pair(&p.b, &mut q.b);
            take(&mut p.b[..p.a[0]], read(&q.a));
            assert read(&p.a)==p.a[0];
            return probe(&mut p.a[p.n..])+41;
        }}"
        ),
        b"",
        b"42\n",
    );
    for bad in [
        "both(&mut p.a, &mut p.a);",
        "both(&mut p.a, &mut p.b);",
        "both(&mut p.a[..1], &mut p.a[1..]);",
        "pair(&p.a, &mut p.b);",
        "take(&mut p.a, read(&p.a));",
        "take(&mut p.a, p.a[0]);",
        "take(&mut p.a, p.a.len());",
        "take(&mut p.a, ((p).b)[0]);",
        "take(&mut p.a, p.n);",
        "copy(&mut p.a, p);",
        "arr(&mut p.a, p.b);",
        "let v=probe(&mut p.a[..probe(&mut p.b)]);",
        "let v=probe(&mut p.b[probe(&mut p.a)..]);",
        "let v=p.a[probe(&mut p.b)];",
        "let v=(&mut p.a)[p.n];",
        "p.a[probe(&mut p.b)]=0;",
        "p.a[0]=probe(&mut p.b);",
        "p.n=probe(&mut p.b);",
    ] {
        session.reject_at_seed_offset(
            &format!("{prelude} fn main(){{ {setup} {bad} return; }}"),
            "conflicting borrow",
        );
    }
    for bad in [
        "both(s,s);",
        "take(s,s[0]);",
        "take(s,read(&s));",
        "take(s,s.len());",
        "take(&mut s, (s)[0]);",
        "let e=s[probe(s)];",
        "let e=(&mut s)[s.len()];",
    ] {
        session.reject_at_seed_offset(
            &format!("{prelude} fn f(s:&mut [i64]){{ {bad} return; }} fn main(){{return;}}"),
            "conflicting borrow",
        );
    }
}

fn exclusive_diagnostics(session: &Session) {
    for (source, reason) in [
        (
            "fn f(s:&mut [i64]){let a=[1]; f(&mut a);return;}",
            "expected a mutable array or exclusive slice",
        ),
        (
            "struct P{a:[i64;1]} fn f(p:P){let b=&mut p.a;return;}",
            "expected a mutable array or exclusive slice",
        ),
        (
            "fn f(s:&[i64]){let b=&mut s;return;}",
            "expected a mutable array or exclusive slice",
        ),
        (
            "fn f(s:&mut [i64]){f(&s[..]);return;}",
            "expected &mut [i64], found &[i64]",
        ),
        (
            "fn f(s:&[i64]){let mut a=[1]; f(&mut a);return;}",
            "expected &[i64], found &mut [i64]",
        ),
        (
            "fn f(s:&mut [i64]){let mut a=[u64(1)]; f(&mut a);return;}",
            "expected &mut [i64], found &mut [u64]",
        ),
        (
            "fn f(s:&mut [i64]){let b=s;return;}",
            "cannot store a borrow",
        ),
        (
            "fn f(s:&mut [i64])->&mut [i64]{return s;}",
            "cannot return a borrow",
        ),
        (
            "fn f(s:&mut [i64]) ensures old(s).len()==1;{return;}",
            "old needs a copyable value",
        ),
        ("fn f(s:&mut [i64]){s=s;return;}", "immutable local"),
    ] {
        session.reject_at_seed_offset(&format!("{source} fn main(){{return;}}"), reason);
    }
}

fn slice_writes(session: &Session) {
    let src = "fn mark(c:i64,n:i64)->i64 {io::write(c);return n;}
        fn set(s:&mut [i64], i:i64) {
            s[mark(65,i)]=mark(66,s[0]+s.len());
            return;
        }
        fn main()->i64 {
            let mut a=[0,40,2,3];
            let mut i=io::read()-1;
            if i==3 {i=4294967296;}
            if i==4 {i=9223372036854775807;}
            set(&mut a[1..3],i);
            assert a[0]==0 && a[3]==3;
            return a[1+i];
        }";
    let program = session.compile_program(src);
    for i in 0..=5 {
        let out = session.compare(src, &program, &[i]);
        if i == 1 || i == 2 {
            assert_eq!(out.stdout, b"AB42\n");
        } else {
            assert_eq!(out.stdout, b"A");
            assert!(!out.status.success());
        }
    }
    for (bad, reason) in [
        ("s[false]=0;", "expected i64, found bool"),
        ("s[0]=u8(1);", "expected i64, found u8"),
        ("s[0]=probe(s);", "conflicting borrow"),
        ("s[probe(&mut s)]=0;", "conflicting borrow"),
        ("s[0]=s[probe(s)];", "conflicting borrow"),
    ] {
        session.reject_at_seed_offset(
            &format!(
                "fn probe(s:&mut [i64])->i64 {{return s.len();}}
                fn f(s:&mut [i64]){{ {bad} return; }} fn main(){{return;}}"
            ),
            reason,
        );
    }
}

fn capture_before_writing(session: &Session) {
    for (clause, prefix) in [("ensures s[i]==old(s[i])+1;", "AB"), ("", "ABC")] {
        let src = format!(
            "fn mark(c:i64,v:i64)->i64 {{io::write(c);return v;}}
             fn store(s:&mut [i64], i:i64) {clause} {{
                 s[mark(67,i)]=mark(68,s[i]+1);
                 return;
             }}
             fn main()->i64 {{
                 let mut a=[0,41,0];
                 store(&mut a[mark(65,1)..mark(66,2)],io::read());
                 return a[1];
             }}"
        );
        let program = session.compile_program(&src);
        let ok = session.compare(&src, &program, &[0]);
        assert!(ok.status.success());
        assert_eq!(ok.stdout, b"ABCD42\n");
        let err = session.compare(&src, &program, &[1]);
        assert!(!err.status.success());
        assert_eq!(err.stdout, prefix.as_bytes());
    }
}

fn slice_ranges(session: &Session) {
    let source = "struct Frame { head:i64, data:[u16;5], tail:u8 }
        fn replace(s:&mut [u16], i:i64, v:u16)
            requires 0<=i && i<s.len();
            modifies s[i..i+1];
            ensures s[i]==v;
            ensures s.len()==old(s.len());
        { s[i]=v;return; }
        fn update(s:&mut [u16], i:i64)
            requires 1<=i && i<s.len()-1;
            modifies s[i..i+1];
            ensures s[i]==u16(42);
            ensures s[i-1]==old(s[i-1]) && s[i+1]==old(s[i+1]);
        { replace(&mut s[1..], i-1, u16(42));return; }
        fn main()->i64 {
            let mut f=Frame{head:7,data:[u16(11);5],tail:u8(12)};
            update(&mut f.data[1..4],1);
            assert f.head==7 && f.tail==u8(12);
            return i64(f.data[2]);
        }";
    let clause = "modifies s[i..i+1];";
    session.expect(source, b"", b"42\n");
    session.expect_erased(source, clause);
    let erased = "modifies s[i/0..i64((&s[..])[s.len()])];";
    let unchecked = source.replace(clause, erased);
    session.expect(&unchecked, b"", b"42\n");
    session.expect_erased(&unchecked, erased);
    for (invalid, reason) in [
        ("modifies s[true..1];", "expected integer"),
        ("modifies s[0..io::read()];", "calls are not allowed"),
        ("modifies s[old(s.len())..1];", "old is only allowed"),
        ("modifies s[0..result];", "result is unavailable"),
        (
            "modifies s[0..1]; modifies s[1..2];",
            "duplicate modifies range for parameter",
        ),
    ] {
        session.reject_at_seed_offset(&source.replace(clause, invalid), reason);
    }
    session.reject_at_seed_offset(
        "fn f(s:&[i64]) modifies s[0..1]; {return;} fn main(){return;}",
        "modifies needs an exclusive vector parameter or slice",
    );
}

fn slice_snapshots(session: &Session) {
    let source = "struct Row { tag:i64, data:[i64;3] }
        fn mark(s:&mut [i64])->i64 {
            s[0]=99;
            return 10;
        }
        fn pair(old:Row,y:i64)->i64 { return old.data[0]+y; }
        fn add(old:[i64;3],y:i64)->i64 { return old[0]+y; }
        fn read(s:&mut [i64])->i64 {
            return s[0]+mark(s);
        }
        fn main()->i64 {
            let mut p=Row{tag:7,data:[32,1,0]};
            assert pair(p,mark(&mut p.data))==42;
            assert p.data[0]==99;
            p.data[0]=32;
            assert add(p.data,mark(&mut p.data))==42;
            let mut a=[32,0,0];
            assert add(a,mark(&mut a))==42;
            a[0]=32;
            assert a[0]+mark(&mut a)==42;
            a[0]=32;
            assert read(&mut a)==42;
            a[0]=0;
            let mut b=[0,1];
            b[a[0]]=mark(&mut a);
            assert b[0]==10 && b[1]==1;
            return 42;
        }";
    session.expect(source, b"", b"42\n");
}

fn slice_limits(session: &Session) {
    let source = "fn edit(a:&mut [u8])
        requires a.len()>=2;
        modifies a[0..a.len()];
        ensures a[0]==old(a[0])+u8(1);
        ensures a[a.len()-1]==old(a[a.len()-1])+u8(1);
        {
            let mut i=0;
            while i<a.len()
                invariant 0<=i && i<=a.len();
                decreases a.len()-i;
            {
                a[i]=a[i]+u8(1);
                i=i+1;
            }
            return;
        }
        fn empty(a:&mut [u8]) requires a.len()==0; {return;}
        fn main()->i64 {
            let mut a=[u8(41);65536];
            edit(&mut a[65534..]);
            empty(&mut a[a.len()..]);
            assert a[0]==u8(41) && a[65533]==u8(41) && a[65534]==u8(42);
            return i64(a[65535]);
        }";
    session.expect(source, b"", b"42\n");
    session.expect_erased(source, "decreases a.len()-i;");
}

fn packed_frame(session: &Session) {
    // Resolve this one fixture's namespace before passing a single file to stage two.
    let library = include_str!("../../std/bytes.vela");
    let example = include_str!("../../examples/verified/packed_frame.vela").replace("bytes::", "");
    session.expect(&format!("{library}\n{example}"), b"", b"42\n");
}
