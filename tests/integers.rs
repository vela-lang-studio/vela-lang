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

#[test]
fn arithmetic_and_comparisons_keep_the_operand_type() {
    let source = "fn sum(a:i8, b:i8)->i8
            requires a >= i8(-100);
            ensures result == a + b;
        { return a + b; }
        fn main()->i64 {
            assert sum(i8(-3), i8(1)) == -i8(2);
            assert u8(128) > u8(127);
            assert i16(-29) / i16(6) == i16(-4);
            assert i16(-29) % i16(6) == i16(-5);
            assert u16(65535) / u16(255) == u16(257);
            assert u32(4294967295) % u32(2) == u32(1);
            assert i32(-2147483647) - i32(1) == i32(-2147483648);
            let mut n:u32 = u32(65535);
            n = n * n;
            return i64(n);
        }";
    let mut output = Vec::new();
    compile(source)
        .unwrap()
        .run(&mut &b""[..], &mut output)
        .unwrap();
    assert_eq!(output, b"4294836225\n");
}

#[test]
fn arithmetic_checks_the_declared_range_before_a_wider_conversion() {
    for (expr, at, reason) in [
        ("i8(127) + i8(1)", "+", "integer overflow"),
        ("u8(0) - u8(1)", "-", "integer overflow"),
        ("-i16(-32768)", "-", "integer overflow"),
        ("-u16(1)", "-", "integer overflow"),
        ("u32(65536) * u32(65536)", "*", "integer overflow"),
        ("u32(4294967295) * u32(4294967295)", "*", "integer overflow"),
        ("i32(-2147483648) / i32(-1)", "/", "integer overflow"),
        ("i8(-128) % i8(-1)", "%", "integer overflow"),
        ("u32(0) / u32(0)", "/", "division by zero"),
        ("u16(1) % u16(0)", "%", "division by zero"),
    ] {
        let source = format!("fn main() {{ let x = i64({expr}); return; }}");
        let err = compile(&source)
            .unwrap()
            .run(&mut &b""[..], &mut Vec::new())
            .unwrap_err();
        assert_eq!(err.message, reason, "{source}");
        assert_eq!(err.offset, source.find(at), "{source}");
    }
}

#[test]
fn integer_contexts_do_not_coerce_values_or_literals() {
    for (source, reason) in [
        ("fn f()->i32 { return 42; }", "expected i32, found i64"),
        ("fn f(n:u8)->i8 { return n; }", "expected i8, found u8"),
        ("fn f(x:i8)->i8 { return x + 1; }", "expected i8, found i64"),
        (
            "fn f(x:i8)->bool { return x == u8(1); }",
            "expected i8, found u8",
        ),
        (
            "fn f(x:u8)->u8 { return x & i16(1); }",
            "expected u8, found i16",
        ),
        (
            "fn f(x:i8)->i8 { return x << u8(1); }",
            "expected i64, found u8",
        ),
        (
            "fn f()->u32 { return u32(false); }",
            "expected integer, found bool",
        ),
        (
            "fn f(){ let n:u16 = u8(1); return; }",
            "expected u16, found u8",
        ),
        (
            "fn f(n:i8) { return; } fn main(){ f(1); return; }",
            "expected i8, found i64",
        ),
        (
            "fn main()->i8 { return i8(1); }",
            "expected fn main() or fn main() -> i64",
        ),
        ("fn u8() { return; }", "expected identifier"),
    ] {
        let error = compile(source).unwrap_err();
        assert_eq!(error.message, reason, "{source}");
        assert!(error.offset.is_some());
    }
}

#[test]
fn narrow_bit_operations_use_their_declared_width_and_signedness() {
    let source = "fn main() {
        assert ~u8(0) == u8(255);
        assert ~i8(0) == i8(-1);
        assert (u8(240) | u8(3)) ^ u8(15) == u8(252);
        assert i8(-128) & i8(-1) == i8(-128);
        assert u16(0x8001) << 1 == u16(2);
        assert i16(1) << 15 == i16(-32768);
        assert i8(-3) >> 1 == i8(-2);
        assert u32(0xffff_ffff) >> 31 == u32(1);
        assert i32(0x40000000) << 1 == i32(-2147483648);
        return;
    }";
    compile(source)
        .unwrap()
        .run(&mut &b""[..], &mut Vec::new())
        .unwrap();
}

#[test]
fn shifts_check_the_full_count_against_the_left_operands_width() {
    for (ty, count) in [
        ("u8", 8),
        ("i8", -1),
        ("i16", 16),
        ("u16", 1i64 << 32),
        ("i32", 32),
        ("u32", 63),
    ] {
        for op in ["<<", ">>"] {
            let source = format!("fn main() {{ let v = {ty}(1) {op} {count}; return; }}");
            let err = compile(&source)
                .unwrap()
                .run(&mut &b""[..], &mut Vec::new())
                .unwrap_err();
            assert_eq!(err.message, "shift count out of range", "{source}");
            assert_eq!(err.offset, source.find(op));
        }
    }
}

#[test]
fn an_explicit_u64_literal_can_set_the_high_bit() {
    let program = compile(
        "fn main() {
        let max:u64 = u64(18_446_744_073_709_551_615);
        assert max == u64(0xffff_ffff_ffff_ffff);
        assert max == ~u64(0);
        assert u64(0x8000_0000_0000_0000) == u64(1) << 63;
        return;
    }",
    )
    .unwrap();
    program.run(&mut &b""[..], &mut Vec::new()).unwrap();
    for (expr, reason) in [
        ("18446744073709551615", "outside i64 range"),
        ("u64(18446744073709551616)", "outside u64 range"),
        ("u64(0x1_0000_0000_0000_0000)", "outside u64 range"),
        ("u64(0x_1)", "invalid integer literal"),
        ("u64(9223372036854775808 + 0)", "outside i64 range"),
    ] {
        let source = format!("fn main() {{ let n = {expr}; return; }}");
        let error = compile(&source).unwrap_err();
        assert!(error.message.contains(reason), "{expr}: {error:?}");
        assert_eq!(
            error.offset,
            source.find(expr.strip_prefix("u64(").unwrap_or(expr))
        );
    }
}

#[test]
fn proofs_do_not_silently_reinterpret_unsigned_literals_as_signed() {
    let source = "fn main() { assert u64(0xffff_ffff_ffff_ffff) < u64(1); return; }";
    let program = compile(source).unwrap();
    let error = program.verify().unwrap_err();
    assert!(
        error
            .message
            .contains("assertion obligation counterexample"),
        "{error:?}"
    );
    assert_eq!(error.offset, source.find('<'));
}

#[test]
fn unsigned_arithmetic_preserves_the_high_bit() {
    let source = "fn main()->i64 {
        let high = u64(1) << 63;
        let max = ~u64(0);
        assert high > u64(0) && max >= high;
        assert u64(0) < high && high <= max;
        assert u64(9223372036854775807) + u64(1) == high;
        assert high - u64(1) == u64(9223372036854775807);
        assert u64(1) << 62 == high / u64(2);
        assert high * u64(1) == high;
        assert max / high == u64(1);
        assert max % high == u64(9223372036854775807);
        assert max >> 63 == u64(1);
        return i64(max >> 1);
    }";
    let mut bytes = Vec::new();
    compile(source)
        .unwrap()
        .run(&mut &b""[..], &mut bytes)
        .unwrap();
    assert_eq!(bytes, b"9223372036854775807\n");
}

#[test]
fn unsigned_operations_trap_on_overflow_including_signed_conversions() {
    for expr in [
        "u64(-1)",
        "u64(i8(-1))",
        "i64(~u64(0))",
        "i8(~u64(0))",
        "u32(~u64(0))",
        "i64(u64(1) << 63)",
        "~u64(0) + u64(1)",
        "u64(0) - u64(1)",
        "u64(2) * (u64(1) << 63)",
        "-u64(1)",
        "-u64(0xffff_ffff_ffff_ffff)",
    ] {
        let source = format!("fn main() {{ let n = {expr}; return; }}");
        let error = compile(&source)
            .unwrap()
            .run(&mut &b""[..], &mut Vec::new())
            .unwrap_err();
        assert_eq!(error.message, "integer overflow", "{expr}");
        assert!(error.offset.is_some());
    }
}
