use super::Session;

pub(super) fn check(session: &Session) {
    session.expect(
        include_str!("../../examples/verified/owned_bytes.xeno"),
        b"",
        b"42\n",
    );
    reject_invalid_uses(session);
    every_width(session);
    runtime_checks(session);
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    if let super::Format::Elf = session.format {
        packed_storage(session);
    }
}

fn every_width(session: &Session) {
    let mut source = String::new();
    let mut calls = String::new();
    let mut expected_bytes = String::new();
    for (ty, edge, width) in [
        ("i8", "-128", 1),
        ("u8", "255", 1),
        ("i16", "-32768", 2),
        ("u16", "65535", 2),
        ("i32", "-2147483648", 4),
        ("u32", "4294967295", 4),
        ("i64", "-9223372036854775808", 8),
        ("u64", "0xffff_ffff_ffff_ffff", 8),
    ] {
        // Cross a page even for bytes. Leave adjacent slots distinguishable.
        source += &format!(
            "fn make_{ty}(k:{ty})->Vec<{ty}>
                ensures vec::len(&result)==4097;
                ensures vec::get(&result,0)==k;
            {{
                let mut v:Vec<{ty}>=vec::new({ty},);
                vec::push(&mut v,k);
                let mut i=1;
                while i<4097 {{ vec::push(&mut v,{ty}(i & 127)); i=i+1; }}
                return v;
            }}
            fn peek_{ty}(v:&Vec<{ty}>)->{ty} {{ return vec::get(v,0); }}
            fn edit_{ty}(v:&mut Vec<{ty}>)
                requires vec::len(v)==4097;
                modifies v[4096..4097];
                ensures vec::get(v,4096)==old(vec::get(v,0));
            {{
                let k=peek_{ty}(v);
                vec::set(v,4096,k);
                return;
            }}
            fn test_{ty}() {{
                let k={ty}({edge});
                let mut a=make_{ty}(k);
                edit_{ty}(&mut a);
                let mut v:Vec<{ty}>=vec::new({ty});
                v=a;
                assert vec::get(&v,4095)=={ty}(127);
                assert vec::pop(&mut v)==k;
                let mut i=4096;
                while i>1 {{
                    i=i-1;
                    assert vec::pop(&mut v)=={ty}(i & 127);
                }}
                let first:{ty}=vec::pop(&mut v);
                assert first==k && vec::len(&v)==0;
                return;
            }}\n"
        );
        calls += &format!("test_{ty}();");
        expected_bytes += &format!("{}\n", 8192 * width);
    }
    source += &format!("fn main()->i64{{{calls}return 42;}}");
    session.expect(&source, b"", b"42\n");
    if let super::Format::C = session.format {
        // Reallocate to a distinct address each time and report the actual
        // bytes of the final allocation when its unique owner releases it.
        let code = session.run("stage2", source.as_bytes());
        assert!(code.status.success(), "{code:?}");
        let mut probe = br#"
            #include <stdlib.h>
            #include <stdio.h>
            #include <string.h>
            static void *owner;
            static size_t bytes;
            static void *grow(void *old, size_t n) {
                if (old!=owner || n<=bytes) abort();
                void *p=malloc(n);
                if (!p) abort();
                if (old) { memcpy(p,old,bytes); free(old); }
                bytes=n;
                return owner=p;
            }
            static void drop(void *p) {
                if (!p) return;
                if (p!=owner) abort();
                fprintf(stderr,"%zu\n",bytes);
                free(p);
                owner=NULL;
                bytes=0;
            }
            #define realloc grow
            #define free drop
        "#
        .to_vec();
        probe.extend_from_slice(&code.stdout);
        session.install(&probe, "probe");
        let measured = session.run("probe", b"");
        assert!(measured.status.success(), "{measured:?}");
        assert_eq!(measured.stdout, b"42\n");
        assert_eq!(measured.stderr, expected_bytes.as_bytes());
    }
}

fn runtime_checks(session: &Session) {
    const SOURCE: &str = "
        fn mark()->i16 {io::write(66); return i16(-3);}
        fn main()->i64 {
            let mut data=vec::new(i16);
            let state=io::read();
            if state>0 {vec::push(&mut data,i16(-32768));}
            if state==2 {let drained=vec::pop(&mut data);}
            let op=io::read();
            let mut at=io::read()-1;
            if at==2 {at=4294967296;}
            if at==3 {at=-9223372036854775808;}
            if at==4 {at=9223372036854775807;}
            io::write(65);
            let mut v=data;
            if op==0 {return i64(vec::pop(&mut v));}
            if op==1 {vec::set(&mut v,at,mark());}
            return i64(vec::get(&v,at));
        }";
    check_vector_inputs(session, SOURCE);
    check_vector_inputs(session, &SOURCE.replace("i16", "i64"));
    let source = include_str!("../../examples/verified/owned_bytes.xeno");
    session.expect_erased(source, "modifies data[at..at + 1];");
    session.trap(
        &source.replace("== next;", "!= next;"),
        "postcondition failed",
    );
    session.trap(
        &source.replace("data, 0, u8(0)", "data, 2, u8(0)"),
        "precondition failed",
    );
}

fn check_vector_inputs(session: &Session, source: &str) {
    let program = session.compile_program(source);
    for state in 0..3 {
        for op in 0..3 {
            for index in 0..6 {
                let out = session.compare(source, &program, &[state, op, index]);
                let ok = state == 1 && (op == 0 || index == 1);
                assert_eq!(out.status.success(), ok);
                let mut expected = if op == 1 {
                    b"AB".to_vec()
                } else {
                    b"A".to_vec()
                };
                if ok {
                    expected.extend_from_slice(if op == 1 { b"-3\n" } else { b"-32768\n" });
                }
                assert_eq!(out.stdout, expected);
            }
        }
    }
}

fn reject_invalid_uses(session: &Session) {
    for (declaration, reason) in [
        (
            "struct Bad{v:Vec<u8>}",
            "expected an integer or struct field",
        ),
        (
            "fn f(v:&Vec<bool>){return;}",
            "expected an integer vector element type",
        ),
        (
            "fn f(v:&Vec<u8>)->&Vec<u8>{return v;}",
            "cannot return a borrow",
        ),
        (
            "fn f()->Vec<i8>{return vec::new(u8);}",
            "expected Vec<i8>, found Vec<u8>",
        ),
        (
            "fn f(v:&mut Vec<u8>) ensures old(v)==v; {return;}",
            "old needs a copyable value",
        ),
        (
            "fn f(v:&mut Vec<u8>) requires vec::pop(v)==u8(0); {return;}",
            "calls are not allowed",
        ),
        (
            "fn f(v:Vec<u8>) ensures vec::len(&v)==0; {return;}",
            "postconditions cannot borrow owned vector parameters",
        ),
        (
            "fn f(v:&mut Vec<u8>) modifies v[0..vec::get(v,0)]; {return;}",
            "expected i64, found u8",
        ),
        (
            "fn f(v:&Vec<i32>) decreases vec::get(v,0); {return;}",
            "expected i64, found i32",
        ),
    ] {
        session.reject_at_seed_offset(&format!("{declaration} fn main(){{return;}}"), reason);
    }
    for (body, reason) in [
        (
            "let x=vec::new(io::read());",
            "expected an integer vector element type",
        ),
        (
            "let x=vec::new(Vec<u8>);",
            "expected an integer vector element type",
        ),
        ("let x=vec::new(u8,u8);", "expected )"),
        (
            "let x:Vec<bool>=v;",
            "expected an integer vector element type",
        ),
        ("vec::push(&mut v,1);", "expected u8, found i64"),
        ("vec::set(&mut v,0,i8(1));", "expected u8, found i8"),
        ("vec::set(&mut v,u8(1),u8(0));", "expected i64, found u8"),
        (
            "let x=vec::get(&v,u8(1));",
            "invalid arguments (expected i64, found u8)",
        ),
        ("io::write(vec::pop(&mut v));", "expected i64, found u8"),
        (
            "io::println(vec::get(&v,0));",
            "invalid arguments (expected i64, found u8)",
        ),
        (
            "let first:i64=vec::pop(&mut v);",
            "binding type mismatch (expected i64, found u8)",
        ),
        ("let a:Vec<u16>=v;", "expected Vec<u16>, found Vec<u8>"),
        ("v=vec::new();", "expected Vec<u8>, found Vec<i64>"),
        ("read(&v);", "expected &Vec<i8>, found &Vec<u8>"),
        ("read(&mut v);", "expected &Vec<i8>, found &mut Vec<u8>"),
        (
            "write(&mut v);",
            "expected &mut Vec<u16>, found &mut Vec<u8>",
        ),
        (
            "vec::push(&v,u8(1));",
            "expected &mut Vec<u8>, found &Vec<u8>",
        ),
        (
            "let k=mem::size_of(Vec<u8>);",
            "expected a type with the requested layout",
        ),
        ("let x=&v;", "cannot store a borrow"),
        ("let a=v;let n=vec::len(&v);", "use of moved vector"),
        (
            "if true{let x=v;}let n=vec::len(&v);",
            "use of moved vector",
        ),
        ("while true{let y=v;}", "vector may have moved"),
        ("mix(&mut v,&v);", "conflicting borrow"),
        ("vec::push(&mut v,vec::get(&v,0));", "conflicting borrow"),
        ("vec::set(&mut v,vec::len(&v),u8(0));", "conflicting borrow"),
        ("vec::push(&mut v,vec::len(&v));", "expected u8, found i64"),
    ] {
        let source = format!(
            "fn read(a:&Vec<i8>){{return;}} fn write(a:&mut Vec<u16>){{return;}}
             fn mix(a:&mut Vec<u8>,b:&Vec<u8>){{return;}}
             fn main(){{let mut v=vec::new(u8);{body}return;}}"
        );
        session.reject_at_seed_offset(&source, reason);
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn packed_storage(session: &Session) {
    // Each payload fits in one MiB including the header. Even one step
    // wider would double the final mapping and exceed the limit.
    for (ty, count) in [("u8", 1_000_000), ("i16", 500_000), ("u32", 250_000)] {
        let src = format!(
            "fn main()->i64 {{
                let mut v=vec::new({ty});
                let mut i=0;
                while i<{count} {{vec::push(&mut v,{ty}(i & 255));i=i+1;}}
                while i>0 {{
                    i=i-1;
                    assert vec::pop(&mut v)=={ty}(i & 255);
                }}
                return vec::len(&v);
            }}"
        );
        session.compile_program(&src);
        let out = std::process::Command::new("prlimit")
            .env_clear()
            .args(["--as=1800000", "--"])
            .arg(session.work.path().join("program"))
            .output()
            .unwrap();
        assert!(out.status.success(), "{ty} {out:?}");
        assert_eq!(out.stdout, b"0\n");
    }
}
