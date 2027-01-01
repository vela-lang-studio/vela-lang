use vela::compile;

#[test]
fn integer_layout_is_constant_in_code_and_contracts() {
    for (name, size) in [
        ("u8", 1),
        ("i8", 1),
        ("u16", 2),
        ("i16", 2),
        ("u32", 4),
        ("i32", 4),
        ("u64", 8),
        ("i64", 8),
    ] {
        let src = format!(
            "fn main() -> i64
            ensures result == mem::size_of({name});
            {{ return mem::align_of({name}); }}"
        );
        let program = compile(&src).unwrap();
        program.verify_total().unwrap();
        let mut out = Vec::new();
        program.run(&mut &b""[..], &mut out).unwrap();
        assert_eq!(out, format!("{size}\n").as_bytes());
    }
}
