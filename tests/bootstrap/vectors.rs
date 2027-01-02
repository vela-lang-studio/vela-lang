use super::Session;

pub(super) fn check(session: &Session) {
    session.expect(
        include_str!("../../examples/verified/owned_bytes.vela"),
        b"",
        b"42\n",
    );
    reject_invalid_uses(session);
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    if let super::Format::Elf = session.format {
        packed_storage(session);
    }
}

fn reject_invalid_uses(session: &Session) {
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
