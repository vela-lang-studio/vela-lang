use super::Session;

pub(super) fn check(session: &Session) {
    session.expect(
        include_str!("../../examples/verified/vector_window.xeno"),
        b"",
        b"42\n",
    );
    every_width(session);
    loans(session);
    endpoints(session);
}

fn every_width(session: &Session) {
    let mut functions = String::new();
    let mut main = String::from("fn main()->i64{let mode=io::read();");
    for (index, ty) in ["i8", "u8", "i16", "u16", "i32", "u32", "i64", "u64"]
        .iter()
        .enumerate()
    {
        let limit = 65536 >> (index / 2);
        let range = ["..", "0..", "..vec::len(&v)", "0..vec::len(&v)"][index % 4];
        functions += &format!(
            "
            fn update_{ty}(s:&mut [{ty}]) {{
                if s.len()!=0 {{s[s.len()-1]={ty}(42);}}
                return;
            }}
            fn run_{ty}(invalid:bool){{
                let mut v=vec::new({ty});
                assert (&v[..]).len()==0;
                update_{ty}(&mut v[0..0]);
                let mut i=0;
                while i<{limit}+1 {{vec::push(&mut v,{ty}(17));i=i+1;}}
                if invalid {{update_{ty}(&mut v[{range}]);return;}}
                update_{ty}(&mut v[1..]);
                assert (&v[1..]).len()=={limit} && (&v[i..]).len()==0;
                assert (&mut v[..1])[0]=={ty}(17);
                assert (&v[1..])[{limit}-1]=={ty}(42);
                let mut moved=v;
                assert vec::pop(&mut moved)=={ty}(42);
                vec::push(&mut moved,{ty}(43));
                assert vec::get(&moved,{limit})=={ty}(43);
                return;
            }}
        "
        );
        main += &format!("if mode<0 || mode=={index} {{run_{ty}(mode>=0);}}");
    }
    let source = format!("{functions}{main}return 42;}}");
    let program = session.compile_program(&source);
    let ok = session.compare(&source, &program, b"");
    assert!(ok.status.success(), "{ok:?}");
    assert_eq!(ok.stdout, b"42\n");
    for mode in 0..8 {
        let out = session.compare(&source, &program, &[mode]);
        assert_eq!(out.status.code(), Some(1), "{mode}: {out:?}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("slice out of bounds"));
    }
}

fn loans(session: &Session) {
    let helpers = "
        fn observe(v:&Vec<u8>)->i64 {return vec::len(v);}
        fn two(a:&[u8],b:&[u8]) {assert a.len()==b.len();return;}
        fn take(v:Vec<u8>)->i64 {return 0;}
        fn alter(v:&mut Vec<u8>)->i64 {vec::push(v,u8(0));return 0;}
        fn write(a:&mut [u8],i:i64) {a[i]=u8(42);return;}
        fn both(a:&[u8],i:i64) {return;}
        fn mix(a:&[u8],b:&mut [u8]) {return;}";
    let program = |body: &str| {
        format!(
            "{helpers}
        fn main() {{
            let mut v=vec::new(u8); vec::push(&mut v,u8(0));
            {body}
            return;
        }}"
        )
    };
    for (body, reason) in [
        ("let moved=v;two(&v[..],&moved[..]);", "use of moved vector"),
        (
            "while true {two(&v[..],&v[..]);let moved=v;}",
            "vector may have moved on a previous iteration",
        ),
        ("write(&mut v[alter(&mut v)..],0);", "conflicting borrow"),
        ("write(&mut v[..take(v)],0);", "conflicting borrow"),
        ("write(&mut v[..],observe(&v));", "conflicting borrow"),
        ("both(&v[..],alter(&mut v));", "conflicting borrow"),
        ("both(&v[..],take(v));", "conflicting borrow"),
        ("mix(&v[..0],&mut v[0..]);", "conflicting borrow"),
        ("let x=(&v[..])[alter(&mut v)];", "conflicting borrow"),
        ("let x=(&mut v[..])[observe(&v)-1];", "conflicting borrow"),
        ("let a=&v[..];", "cannot store a borrow"),
        ("let x=v;write(&mut x[..],0);", "expected mutable vector"),
        ("write(&mut v[0],0);", "expected .."),
        ("write(&mut v[..u8(1)],0);", "expected i64"),
    ] {
        session.reject_at_seed_offset(&program(body), reason);
    }
    session.expect(
        &program(
            "two(&v[..],&v[..]);write(&mut v[..observe(&v)],0);
        assert (&v[..])[0]==u8(42); let moved=v; assert (&moved[..]).len()==1;",
        ),
        b"",
        b"",
    );
    let forwarded = format!(
        "{helpers}
        fn fill(v:&mut Vec<u8>)->u8
            requires (&v[..]).len()==1; modifies v[0..1];
            ensures result==old((&v[..])[0]);
            ensures (&v[..])[0]==u8(42);
        {{
            let before=(&v[..])[0];
            write(&mut v[..observe(&v)],0);
            return before;
        }}
        fn main()->i64 {{
            let mut data=vec::new(u8); vec::push(&mut data,u8(17));
            assert fill(&mut data)==u8(17);
            return i64((&data[..])[0]);
        }}"
    );
    session.expect(&forwarded, b"", b"42\n");
    for implicit in ["observe(v)", "vec::len(v)", "vec::len(&mut v)"] {
        session.reject_at_seed_offset(
            &forwarded.replace("observe(&v)", implicit),
            "conflicting borrow",
        );
    }
    session.reject_at_seed_offset(
        "fn f(v:Vec<u8>) ensures (&v[..]).len()==0; {return;} fn main(){return;}",
        "postconditions cannot borrow owned vector parameters",
    );
}

fn endpoints(session: &Session) {
    let source = "fn mark(i:i64,c:i64)->i64 {io::write(c);return i;}
        fn put(a:&mut [i32],value:i64) {a[0]=i32(value);return;}
        fn main()->i64 {
            let mut v=vec::new(i32);
            vec::push(&mut v,i32(1));vec::push(&mut v,i32(2));
            assert vec::pop(&mut v)==i32(2);
            let mode=io::read();
            put(&mut v[mark(mode-1,65)..mark(vec::len(&v),66)],mark(42,67));
            return i64(vec::get(&v,0));
        }";
    let program = session.compile_program(source);
    for (mode, stdout) in [(0, "AB"), (1, "ABC42\n"), (2, "ABC"), (3, "AB")] {
        let out = session.compare(source, &program, &[mode]);
        assert_eq!(out.status.success(), mode == 1);
        assert_eq!(out.stdout, stdout.as_bytes());
    }
    for range in ["..2", "..4294967296", "-1..", "1..0", "2..2", "0..-1"] {
        let invalid = source.replace("mark(mode-1,65)..mark(vec::len(&v),66)", range);
        session.trap(&invalid, "slice out of bounds");
    }
}
