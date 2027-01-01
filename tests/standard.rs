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

#[test]
fn vector_access_can_be_shared_or_exclusive_for_one_call() {
    let source = "
        fn push_pair(out: &mut Vec<i64>, a: i64, b: i64) {
            vec::push(out, a);
            vec::push(&mut out, b);
            return;
        }
        fn sum(xs: &Vec<i64>) -> i64 {
            let mut i = 0;
            let mut total = 0;
            while i < vec::len(xs) {
                total = total + vec::get(xs, i);
                i = i + 1;
            }
            return total;
        }
        fn main() -> i64 {
            let mut data = vec::new();
            push_pair(&mut data, 19, 22);
            vec::set(&mut data, 0, 20);
            return sum(&data);
        }";
    assert_eq!(execute(source, b"").unwrap(), b"42\n");
    for op in ["vec::set(&mut xs, -1, 7);", "let bad = vec::get(&xs, 0);"] {
        let source = format!("fn main() {{ let mut xs = vec::new(); {op} return; }}");
        assert!(execute(&source, b"").unwrap_err().contains("out of bounds"));
    }
}

#[test]
fn stack_operations_and_print_use_the_original_types() {
    let source = r#"
        fn main() {
            let mut xs = vec::new();
            vec::push(&mut xs, 7);
            vec::push(&mut xs, -42);
            io::print(vec::pop(&mut xs));
            io::println("!");
            io::println(vec::len(&xs));
            return;
        }
    "#;
    assert_eq!(execute(source, b"").unwrap(), b"-42!\n1\n");
    let err = execute(
        "fn main()->i64 { let mut xs=vec::new(); return vec::pop(&mut xs); }",
        b"",
    )
    .unwrap_err();
    assert!(err.contains("empty vector"), "{err}");
}

#[test]
fn standard_min_uses_a_separate_namespace_and_each_argument_once_in_order() {
    let source = "fn min(x: i64) -> i64 { return x + 1; }
        fn read() -> i64 { let v = io::read(); io::write(v); return v; }
        fn main() -> i64 { return min(math::min(read(), read())); }";
    assert_eq!(execute(source, &[43, 41]).unwrap(), b"+)42\n");
}
