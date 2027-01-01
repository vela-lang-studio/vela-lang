use vela::compile;

#[test]
fn explicit_conversions_preserve_values_across_calls_and_bindings() {
    let program = compile(
        "fn copy(x:i8, y:u8, z:i16, w:u16, a:i32, b:u32) -> u32 {
            let mut n: i64 = i64(x);
            assert n == -128;
            n = i64(y);
            assert n == 255;
            assert i64(z) == -32768 && i64(w) == 65535;
            assert i64(a) == -2147483648;
            return b;
        }
        fn main() -> i64 {
            let v: u32 = copy(i8(-128), u8(255), i16(-32768), u16(65535),
                              i32(-2147483648), u32(0xffff_ffff));
            return i64(v);
        }",
    )
    .unwrap();
    let mut output = Vec::new();
    program.run(&mut &b""[..], &mut output).unwrap();
    assert_eq!(output, b"4294967295\n");
}

#[test]
fn conversions_trap_at_the_first_unrepresentable_value() {
    for expr in [
        "u8(-1)",
        "u8(256)",
        "i8(-129)",
        "i8(u8(128))",
        "u16(i8(-1))",
        "u16(65536)",
        "i16(-32769)",
        "i16(32768)",
        "u32(-1)",
        "u32(4294967296)",
        "i32(-2147483649)",
        "i32(u32(2147483648))",
    ] {
        let source = format!("fn main() {{ let x = {expr}; return; }}");
        let err = compile(&source)
            .unwrap()
            .run(&mut &b""[..], &mut Vec::new())
            .unwrap_err();
        assert_eq!(err.message, "integer overflow", "{source}");
        assert_eq!(err.offset, source.find(expr));
    }
}
