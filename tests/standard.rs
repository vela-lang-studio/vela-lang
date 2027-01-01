use vela::compile;

fn execute(source: &str, input: &[u8]) -> Result<Vec<u8>, String> {
    let program = compile(source).map_err(|e| e.render("program.vela", source))?;
    let mut output = Vec::new();
    program
        .run(&mut &*input, &mut output)
        .map_err(|e| e.render("program.vela", source))?;
    Ok(output)
}

#[test]
fn byte_streams_preserve_nuls_non_utf8_and_eof() {
    let source = "fn main() {
        let mut c = io::read();
        while c >= 0 {
            io::write(c);
            c = io::read();
        }
        io::println(c);
        return;
    }";
    assert_eq!(execute(source, b"a\0\xff").unwrap(), b"a\0\xff-1\n");
    let err = execute("fn main(){io::write(256); return;}", b"").unwrap_err();
    assert!(err.contains("byte out of range"), "{err}");
}

#[test]
fn immutable_text_uses_utf8_byte_lengths_and_checked_indexing() {
    let source = r#"
        fn label() -> str { return "Vela 船\n\"\\\0"; }
        fn main() {
            let s = label();
            io::print(s);
            io::println(text::len(s));
            io::write(text::byte(s, 0));
            return;
        }
    "#;
    assert_eq!(
        execute(source, b"").unwrap(),
        "Vela 船\n\"\\\u{0}12\nV".as_bytes()
    );
    for i in [-1, 3] {
        let source = format!(r#"fn main()->i64 {{ return text::byte("abc", {i}); }}"#);
        assert!(execute(&source, b"").unwrap_err().contains("out of bounds"));
    }
    for invalid in [r#""a\q""#, r#""a"#, r#""\""#] {
        assert!(compile(&format!("fn main() {{ io::print({invalid}); return; }}")).is_err());
    }
}
