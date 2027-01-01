use vela::compile;

#[test]
fn fixed_integer_arrays_have_an_inline_layout() {
    for (width, types) in [
        (1, ["i8", "u8"]),
        (2, ["i16", "u16"]),
        (4, ["i32", "u32"]),
        (8, ["i64", "u64"]),
    ] {
        for ty in types {
            let source = format!(
                "struct Frame {{ tag: u8, data: [{ty}; 5], tail:u8 }}
                fn main()->i64 {{
                    assert mem::size_of([{ty}; 5]) == {width} * 5;
                    assert mem::align_of([{ty}; 5]) == {width};
                    assert mem::offset_of(Frame, data) == {width};
                    assert mem::offset_of(Frame, tail) == {width} * 6;
                    assert mem::size_of(Frame) == {width} * 7;
                    return 42;
                }}"
            );
            let program = compile(&source).unwrap();
            let mut out = Vec::new();
            program.run(&mut &b""[..], &mut out).unwrap();
            assert_eq!(out, b"42\n");
            program.verify_total().unwrap();
        }
    }
}

#[test]
fn c_headers_expose_native_arrays_and_reject_stale_element_types_or_lengths() {
    let source = r#"pub struct Packet { id:u32, bytes:[u8; 3] }
        pub extern "C" fn echo_packet(packet:Packet) -> Packet {
            return packet;
        }"#;
    let dir = tempfile::tempdir().unwrap();
    let header = compile(source).unwrap().c_header();
    for alternative in ["u8; 3", "u8; 4", "i8; 3"] {
        let next = compile(&source.replace("u8; 3", alternative))
            .unwrap()
            .c_header();
        let caller = format!(
            "{header}\n{next}\n_Static_assert(sizeof(struct Packet)==8, \"packet size\");\nint get(struct Packet p) {{return p.bytes[1];}}"
        );
        std::fs::write(dir.path().join("probe.c"), caller).unwrap();
        let out = std::process::Command::new(std::env::var_os("CC").unwrap_or_else(|| "cc".into()))
            .current_dir(dir.path())
            .args(["-std=c11", "-pedantic-errors", "-fsyntax-only", "probe.c"])
            .output()
            .unwrap();
        let errors = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.success(), alternative == "u8; 3", "{errors}");
        if !out.status.success() {
            assert!(errors.contains("Packet.bytes type"), "{errors}");
        }
    }
}

#[test]
fn fixed_array_shape_is_part_of_the_type() {
    for (from, to) in [("u8; 2", "u8; 3"), ("u8; 2", "i8; 2"), ("u32; 2", "u64; 1")] {
        let bad = format!("fn copy(a:[{from}])->[{to}]{{ return a; }}");
        let err = compile(&bad).unwrap_err();
        assert_eq!(err.message, format!("expected [{to}], found [{from}]"));
    }
    for ty in [
        "[u8;0]",
        "[u16;32769]",
        "[i64;0x7fff_ffff_ffff_ffff]",
        "[u8;-1]",
        "[u16;n]",
        "[bool;4]",
        "[Vec<i64>;4]",
        "[[u8;2];2]",
    ] {
        let src = format!("fn f(a:{ty}) {{ return; }}");
        assert!(compile(&src).is_err(), "{src}");
    }
    for ty in ["[u8;65_536]", "[i16;0x8000]", "[i64;0b10000000000000]"] {
        compile(&format!("fn f(a:{ty})->{ty} {{ return a; }}")).unwrap();
    }
    for src in [
        r#"extern "C" fn f(a:[u8;6]);"#,
        r#"extern "C" fn f()->[u8;6];"#,
    ] {
        assert!(compile(src).unwrap_err().message.contains("C ABI"));
    }
}
