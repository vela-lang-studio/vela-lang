use std::io::Write;
use std::process::{Command, Stdio};
use xeno::compile;

fn in_engine(source: &str, checks: &str) {
    check_module(
        source,
        &format!(
            "assert.deepEqual(WebAssembly.Module.imports(mod), []);
        const api = new WebAssembly.Instance(mod).exports;
        {checks}"
        ),
    );
}

fn check_module(source: &str, checks: &str) {
    let wasm = compile(source).unwrap().emit_wasm().unwrap();
    let script = format!(
        "const assert = require('node:assert/strict');
        const bytes = require('node:fs').readFileSync(0);
        assert(WebAssembly.validate(bytes));
        const mod = new WebAssembly.Module(bytes);
        {checks}"
    );
    let mut child = Command::new("node")
        .args(["-e", &script])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(&wasm).unwrap();
    assert!(child.wait().unwrap().success());
}

#[test]
fn standalone_main_returns_a_signed_i64_without_host_imports() {
    in_engine(
        "fn main() -> i64 { return -9223372036854775808; }",
        "assert.equal(api.main(), -9223372036854775808n);",
    );
}

#[test]
fn wasm_uses_signed_shifts_and_traps_before_the_engine_can_mask_a_count() {
    in_engine(
        include_str!("../examples/verified/bitfield.xeno"),
        "assert.equal(api.main(), 42n);
         assert.equal(api.replace_byte(0n, 7n, 128n), -9223372036854775808n);
         assert.equal(api.replace_byte(-1n, 0n, 0n), -256n);",
    );
    in_engine(
        "fn left(x:i64, n:i64)->i64 { return x << n; }
         fn right(x:i64, n:i64)->i64 { return x >> n; }",
        "assert.equal(api.left(-1n, 63n), -9223372036854775808n);
         assert.equal(api.right(-3n, 1n), -2n);
         for (const op of [api.left, api.right]) {
             assert.equal(op(-42n, 0n), -42n);
             for (const n of [-1n, 64n, 4294967296n, -9223372036854775808n])
                 assert.throws(() => op(1n, n), WebAssembly.RuntimeError);
         }",
    );
}

#[test]
fn scalar_calls_accept_runtime_arguments_and_preserve_unit_results() {
    in_engine(
        "fn main() { noop(); return; }
        fn choose(ok: bool, n: i64) -> i64 {
            if !ok { return -9223372036854775808; }
            let mut result_value = 0;
            result_value = identity(n);
            return result_value;
        }
        fn identity(x: i64) -> i64 { return x; }
        fn noop() { return; }",
        "assert.equal(api.main(), undefined);
        assert.equal(api.choose(1, 42n), 42n);
        assert.equal(api.choose(0, 42n), -9223372036854775808n);",
    );
}

#[test]
fn recursive_calls_and_loops_compute_from_runtime_inputs() {
    in_engine(
        "fn fib(n:i64) -> i64 {
            if n <= 1 { return n; } else { return fib(n-1) + fib(n-2); }
        }
        fn sum(n:i64) -> i64 {
            let mut x = 0;
            let mut i = 0;
            while i < n {
                x = x + fib(i);
                if x >= 20 { return x; }
                i = i + 1;
            }
            return x;
        }",
        "assert.equal(api.sum(0n), 0n);
        assert.equal(api.sum(5n), 7n);
        assert.equal(api.sum(40n), 20n);",
    );
}

#[test]
fn checked_integer_operations_match_unbounded_arithmetic_on_boundary_inputs() {
    in_engine(
        "fn add(a:i64,b:i64)->i64 { return a + b; }
        fn sub(a:i64,b:i64)->i64 { return a - b; }
        fn mul(a:i64,b:i64)->i64 { return a * b; }
        fn div(a:i64,b:i64)->i64 { return a / b; }
        fn rem(a:i64,b:i64)->i64 { return a % b; }
        fn neg(a:i64)->i64 { return -a; }",
        "const min = -(1n<<63n), max = -min-1n;
        const cases = [min, min+1n, -3037000500n, -9n, -2n, -1n, 0n, 1n, 2n, 7n,
                       3037000499n, 3037000500n, max-1n, max];
        function compare(fn, expected) {
            if (expected < min || expected > max)
                assert.throws(fn, WebAssembly.RuntimeError);
            else
                assert.equal(fn(), expected);
        }
        for (const a of cases) {
            compare(() => api.neg(a), -a);
            for (const b of cases) {
                compare(() => api.add(a,b), a+b);
                compare(() => api.sub(a,b), a-b);
                compare(() => api.mul(a,b), a*b);
                if (!b || (a === min && b === -1n)) {
                    assert.throws(() => api.div(a,b), WebAssembly.RuntimeError);
                    assert.throws(() => api.rem(a,b), WebAssembly.RuntimeError);
                } else {
                    compare(() => api.div(a,b), a/b);
                    compare(() => api.rem(a,b), a%b);
                }
            }
        }",
    );
}

#[test]
fn boolean_operators_skip_an_unneeded_right_operand() {
    in_engine(
        "fn test(n:i64, flag:bool) -> bool {
            let ok = n != 0 && 42 / n > 1;
            return (flag == true || 7 / n == 1) && (ok != false || n == 0);
        }",
        "assert.equal(api.test(0n, 1), 1);
        assert.throws(() => api.test(0n, 0), WebAssembly.RuntimeError);
        assert.equal(api.test(7n, 0), 1);
        assert.equal(api.test(-7n, 1), 0);
        assert.throws(() => api.test(7n, 2), WebAssembly.RuntimeError);",
    );
}

#[test]
fn contracts_guard_every_return_and_loop_test() {
    in_engine(
        "fn count(n:i64) -> i64 requires n >= 0; ensures result == n; {
            if n == 7 { return 0; }
            assert n != 8;
            let mut i = 0;
            while i < n invariant n != 0 && i < 5; {
                i = i + 1;
                if n == 9 { return i; }
            }
            return i;
        }
        fn no_result() ensures false; { return; }",
        "assert.equal(api.count(4n), 4n);
        for (const n of [-1n, 0n, 5n, 7n, 8n, 9n])
            assert.throws(() => api.count(n), WebAssembly.RuntimeError);
        assert.throws(() => api.no_result(), WebAssembly.RuntimeError);",
    );
}

#[test]
fn jit_runs_main_and_preserves_the_interpreter_entry_convention() {
    for (source, expected) in [
        ("fn main() -> i64 { return 7 * 6; }", "42\n"),
        (include_str!("../examples/verified/bitfield.xeno"), "42\n"),
        ("fn main() { return; }", ""),
    ] {
        let mut output = Vec::new();
        compile(source)
            .unwrap()
            .run_jit(&mut &b""[..], &mut output)
            .unwrap();
        assert_eq!(output, expected.as_bytes());
    }
    let err = compile("fn f() { return; }")
        .unwrap()
        .run_jit(&mut &b""[..], &mut Vec::new())
        .unwrap_err();
    assert_eq!(err.message, "missing main function");
}

fn compare_error(source: &str, reason: &str) {
    let program = compile(source).unwrap();
    let mut interpreted = Vec::new();
    let mut jitted = Vec::new();
    let expected = program.run(&mut &b""[..], &mut interpreted).unwrap_err();
    let error = program.run_jit(&mut &b""[..], &mut jitted).unwrap_err();
    assert_eq!(expected.message, reason);
    assert_eq!(error.message, reason, "{source}");
    assert_eq!(error.offset, expected.offset, "{source}");
    assert_eq!(jitted, interpreted, "{source}");
}

#[test]
fn jit_reports_the_failing_operator_or_contract_with_its_source_offset() {
    for (body, message) in [
        ("return 1 / 0;", "division by zero"),
        ("return 0 % 0;", "division by zero"),
        ("return -9223372036854775808 % -1;", "integer overflow"),
        ("return -9223372036854775808 / -1;", "integer overflow"),
        ("return 9223372036854775807 + 1;", "integer overflow"),
        ("return -9223372036854775808 - 1;", "integer overflow"),
        ("return -9223372036854775808 * -1;", "integer overflow"),
        ("return -1 * -9223372036854775808;", "integer overflow"),
        ("return -(-9223372036854775808);", "integer overflow"),
        ("return 1 << -1;", "shift count out of range"),
        ("return 1 >> 64;", "shift count out of range"),
        ("return 1 << 0x1_0000_0000;", "shift count out of range"),
        ("return 1 >> -0x8000_0000_0000;", "shift count out of range"),
        ("assert false; return 0;", "assertion failed"),
        (
            "while false invariant false; {} return 1;",
            "loop invariant failed",
        ),
    ] {
        compare_error(&format!("fn main()->i64 {{ {body} }}"), message);
    }
    compare_error(
        "fn main() requires false; { return; }",
        "precondition failed",
    );
    compare_error(
        "fn main()->i64 ensures result == 0; { if true { return 1; } return 0; }",
        "postcondition failed",
    );
}

#[test]
fn utf8_literals_preserve_embedded_nuls_and_guard_full_width_indexes() {
    in_engine(
        r#"fn label()->str { return "船\0V"; }
        fn lookup(index:i64)->i64 {
            let s = label();
            if index == 99 { return text::len(s); }
            return text::byte(s, index);
        }
        fn empty()->i64 { return text::len(""); }"#,
        "assert.equal(api.label, undefined);
        assert.equal(api.empty(), 0n);
        assert.equal(api.lookup(99n), 5n);
        assert.equal(api.lookup(0n), 232n);
        assert.equal(api.lookup(3n), 0n);
        assert.equal(api.lookup(4n), 86n);
        for (const i of [-1n, 5n, 1n<<32n])
            assert.throws(() => api.lookup(i), WebAssembly.RuntimeError);",
    );
    compare_error(
        r#"fn main()->i64 { return text::byte("", 0); }"#,
        "text index out of bounds",
    );
}

#[test]
fn byte_io_uses_only_required_imports_and_rejects_values_outside_the_stream() {
    check_module(
        "fn read()->i64 { return io::read(); }",
        "assert.deepEqual(WebAssembly.Module.imports(mod), [
            { module: 'xeno', name: 'read', kind: 'function' }
        ]);
        let byte = 255;
        const {read} = new WebAssembly.Instance(mod, {xeno: {read: () => byte}}).exports;
        assert.equal(read(), 255n);
        byte = -1;
        assert.equal(read(), -1n);
        for (byte of [-2, 256]) assert.throws(read, WebAssembly.RuntimeError);",
    );
    check_module(
        "fn write(n:i64) { io::write(n); return; }
        fn main() { write(255); return; }",
        "assert.deepEqual(WebAssembly.Module.imports(mod), [
            { module: 'xeno', name: 'write', kind: 'function' }
        ]);
        let bytesOut = [];
        const {write, main} = new WebAssembly.Instance(mod,
            {xeno: {write: b => bytesOut.push(b)}}).exports;
        main();
        write(0n);
        for (const n of [-1n, 256n, 1n<<32n])
            assert.throws(() => write(n), WebAssembly.RuntimeError);
        assert.deepEqual(bytesOut, [255, 0]);",
    );
}

#[test]
fn jit_transfers_bytes_on_demand_and_preserves_output_before_traps() {
    let source = "fn pair(a:i64, b:i64) { io::write(b); io::write(a); return; }
        fn main()->i64 {
            pair(io::read(), io::read());
            io::write(io::read());
            return io::read();
        }";
    let program = compile(source).unwrap();
    let mut output = Vec::new();
    let mut input = &b"a\0\xffxy"[..];
    program.run_jit(&mut input, &mut output).unwrap();
    assert_eq!(output, b"\0a\xff120\n");
    assert_eq!(input, b"y");

    output.clear();
    program.run_jit(&mut &b"a\0\xff"[..], &mut output).unwrap();
    assert_eq!(output, b"\0a\xff-1\n");
    compare_error(
        "fn main() { io::write(255); io::write(256); return; }",
        "byte out of range",
    );
}

#[test]
fn print_uses_wasm_formatting_for_decimal_extremes_and_raw_utf8() {
    let source = r#"
        fn label()->str { return "船\0"; }
        fn main() {
            io::print("");
            io::print(label());
            io::println(-9223372036854775808);
            io::println(9223372036854775807);
            io::print(0);
            io::print(-42);
            io::println("!");
            return;
        }"#;
    let mut output = Vec::new();
    compile(source)
        .unwrap()
        .run_jit(&mut &b""[..], &mut output)
        .unwrap();
    assert_eq!(
        output,
        "船\0-9223372036854775808\n9223372036854775807\n0-42!\n".as_bytes()
    );
    check_module(
        source,
        "assert.deepEqual(WebAssembly.Module.imports(mod), [
        { module: 'xeno', name: 'write', kind: 'function' }
    ]);",
    );
}

#[test]
fn vectors_move_through_calls_and_borrows_remain_private_to_wasm() {
    in_engine(
        "fn empty() -> Vec<i64> { return vec::new(); }
        fn pass(xs:Vec<i64>)->Vec<i64> { return xs; }
        fn size(xs:&Vec<i64>)->i64 { return vec::len(xs); }
        fn main()->i64 {
            let mut xs = empty();
            let owned = xs;
            xs = pass(owned);
            return size(&xs);
        }",
        "assert.equal(api.empty, undefined);
        assert.equal(api.pass, undefined);
        assert.equal(api.size, undefined);
        assert.equal(api.main(), 0n);",
    );
}

#[test]
fn borrowed_vectors_grow_without_losing_values_or_writebacks() {
    in_engine(
        "fn add(xs: &mut Vec<i64>, x: i64) {
            vec::push(xs, x);
            return;
        }
        fn grow(xs: &mut Vec<i64>, n:i64) {
            let mut i = 0;
            while i < n {
                add(&mut xs, i);
                i = i + 1;
            }
            return;
        }
        fn move_back(v: Vec<i64>) -> Vec<i64> { return v; }
        fn check(n:i64)->i64 {
            let mut xs = vec::new();
            grow(&mut xs, n);
            let mut ys = move_back(xs);
            xs = vec::new();
            vec::push(&mut xs, 42);
            let mut i = 0;
            while i < n {
                assert vec::get(&ys, i) == i;
                i = i + 1;
            }
            vec::set(&mut ys, 0, vec::get(&xs, 0));
            return vec::len(&ys) + vec::get(&ys, 0);
        }",
        "assert.equal(api.check(1n), 43n);
        assert.equal(api.check(100000n), 100042n);",
    );
}

#[test]
fn vector_access_is_limited_by_length_even_when_capacity_remains() {
    let setup = "let mut xs = vec::new();
        vec::push(&mut xs, 42); vec::push(&mut xs, -1);
        assert vec::pop(&mut xs) == -1;";
    in_engine(
        &format!(
            "fn main()->i64 {{
            {setup}
            vec::push(&mut xs, 9);
            assert vec::pop(&mut xs) == 9;
            return vec::pop(&mut xs);
        }}"
        ),
        "assert.equal(api.main(), 42n);",
    );
    for operation in [
        "let _n = vec::get(&xs, 1);",
        "vec::set(&mut xs, -1, 0);",
        "vec::set(&mut xs, 4294967296, 0);",
    ] {
        compare_error(
            &format!("fn main() {{ {setup} {operation} return; }}"),
            "vector index out of bounds",
        );
    }
    compare_error(
        "fn main()->i64 { let mut xs = vec::new(); return vec::pop(&mut xs); }",
        "cannot pop an empty vector",
    );
}

#[test]
fn standalone_runner_reverses_binary_input_and_identifies_missing_entries() {
    let source = include_str!("../examples/bytes.xeno");
    let input = b"x\0\xff\xc3\xa9";
    let reversed = b"\xa9\xc3\xff\0x";
    let program = compile(source).unwrap();
    let mut interpreted = Vec::new();
    let mut jitted = Vec::new();
    program.run(&mut &input[..], &mut interpreted).unwrap();
    program.run_jit(&mut &input[..], &mut jitted).unwrap();
    assert_eq!(interpreted, reversed);
    assert_eq!(jitted, reversed);

    let run = |source: &str| {
        let bytes = compile(source).unwrap().emit_wasm().unwrap();
        let path = std::env::temp_dir().join(format!("xeno-module-{}.wasm", std::process::id()));
        {
            let mut file = std::fs::File::create_new(&path).unwrap();
            file.write_all(&bytes).unwrap();
        }
        let mut child = Command::new("node")
            .args(["--liftoff-only", "scripts/wasm.cjs"])
            .arg(&path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(input).unwrap();
        let result = child.wait_with_output().unwrap();
        std::fs::remove_file(path).unwrap();
        result
    };

    let ok = run(source);
    assert!(ok.status.success(), "{ok:?}");
    assert_eq!(ok.stdout, reversed);
    let missing = run("fn library() { return; }");
    assert_eq!(missing.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&missing.stderr).contains("missing main function"),
        "{missing:?}"
    );
}

#[test]
fn standalone_runner_rejects_missing_or_extra_module_paths() {
    for args in [&[][..], &["first.wasm", "second.wasm"][..]] {
        let output = Command::new("node")
            .arg("scripts/wasm.cjs")
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("usage:"),
            "{output:?}"
        );
    }
}

#[test]
fn wasm_rejects_native_c_linkage_before_running_any_code() {
    for declaration in [
        r#"extern "C" fn c_read() -> i64;"#,
        r#"pub extern "C" fn v_read() -> i64 { return 1; }"#,
    ] {
        let src = format!("{declaration} fn main() {{ io::write(0); return; }}");
        let p = xeno::compile(&src).unwrap();
        assert!(matches!(p.emit_wasm(), Err(e) if e.message.contains("C ABI")));
        let mut out = Vec::new();
        assert!(p.run_jit(&mut &b""[..], &mut out).is_err());
        assert!(out.is_empty());
    }
}

#[test]
fn interpreter_and_jit_flush_prompts_before_requesting_input() {
    use std::io::{self, Write};
    struct Full;
    impl Write for Full {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Err(io::Error::other("prompt flush failed"))
        }
    }
    let src = r#"fn main()->i64 { io::print("ready"); return io::read(); }"#;
    let p = compile(src).unwrap();
    for run in [xeno::Program::run, xeno::Program::run_jit] {
        let mut input = &b"*"[..];
        let err = run(&p, &mut input, &mut Full).unwrap_err();
        assert_eq!(input, b"*");
        assert_eq!(err.offset, src.find("io::read"));
        assert!(err.message.contains("prompt flush failed"));
    }
}

#[test]
fn engine_resource_failures_do_not_blame_source_byte_zero() {
    let p = compile("fn repeat() { repeat(); return; } fn main() { repeat(); return; }").unwrap();
    let error = p.run_jit(&mut &b""[..], &mut vec![]).unwrap_err();
    assert!(error.message.contains("stack"), "{error:?}");
    assert_eq!(error.offset, None);
}

#[test]
fn exported_narrow_parameters_and_conversions_guard_full_wasm_values() {
    in_engine(
        "fn widen(x:i8)->i16 { return i16(x); }
         fn narrow(x:u32)->u16 { return u16(x); }
         fn byte(x:i64)->u8 { return u8(x); }",
        "assert.equal(api.widen(-128n), -128n);
         assert.equal(api.narrow(65535n), 65535n);
         assert.equal(api.byte(255n), 255n);
         for (const x of [-129n, 128n, 1n<<32n])
             assert.throws(() => api.widen(x), WebAssembly.RuntimeError);
         for (const x of [-1n, 65536n, 1n<<32n])
             assert.throws(() => api.narrow(x), WebAssembly.RuntimeError);
         assert.throws(() => api.byte(-1n), WebAssembly.RuntimeError);",
    );
}

#[test]
fn jit_reports_checked_arithmetic_before_widening_the_result() {
    for expr in [
        "i8(127) + i8(1)",
        "u16(0) - u16(1)",
        "-i16(-32768)",
        "u32(65536) * u32(65536)",
        "i8(-128) / i8(-1)",
        "i32(-2147483648) % i32(-1)",
    ] {
        compare_error(
            &format!("fn main()->i64 {{ return i64({expr}); }}"),
            "integer overflow",
        );
    }
}

#[test]
fn wasm_shifts_and_masks_preserve_narrow_operand_widths() {
    in_engine(
        include_str!("../examples/integers.xeno"),
        "assert.equal(api.main(), 42n);
         assert.equal(api.be16(255n, 255n), 65535n);",
    );
    in_engine(
        "fn left(x:i8, n:i64)->i8 { return x << n; }
         fn right(x:u32, n:i64)->u32 { return x >> n; }",
        "assert.equal(api.left(1n, 7n), -128n);
         assert.equal(api.right(4294967295n, 31n), 1n);
         assert.throws(() => api.left(1n, 8n), WebAssembly.RuntimeError);
         assert.throws(() => api.right(1n, 32n), WebAssembly.RuntimeError);",
    );
}

#[test]
fn wasm_checks_the_sign_when_converting_to_or_from_u64() {
    in_engine(
        "fn as_unsigned(x:i64)->u64 { return u64(x); }
         fn as_signed(x:u64)->i64 { return i64(x); }
         fn narrow(x:u64)->i8 { return i8(x); }
         fn unsigned(x:u64)->u64 { return u64(x); }",
        "const high = 1n<<63n, max = 2n*high - 1n;
         assert.equal(api.as_unsigned(high-1n), high-1n);
         assert.equal(api.as_signed(high-1n), high-1n);
         assert.equal(api.narrow(127n), 127n);
         assert.equal(BigInt.asUintN(64, api.unsigned(max)), max);
         assert.throws(() => api.as_unsigned(-1n), WebAssembly.RuntimeError);
         assert.throws(() => api.as_signed(high), WebAssembly.RuntimeError);
         assert.throws(() => api.narrow(max), WebAssembly.RuntimeError);",
    );
}

#[test]
fn unsigned_wasm_operations_match_unbounded_arithmetic() {
    in_engine(
        "fn add(a:u64,b:u64)->u64 { return a + b; }
         fn sub(a:u64,b:u64)->u64 { return a - b; }
         fn mul(a:u64,b:u64)->u64 { return a * b; }
         fn div(a:u64,b:u64)->u64 { return a / b; }
         fn rem(a:u64,b:u64)->u64 { return a % b; }
         fn neg(a:u64)->u64 { return -a; }
         fn shr(a:u64,b:i64)->u64 { return a >> b; }
         fn shl(a:u64,b:i64)->u64 { return a << b; }
         fn lt(a:u64,b:u64)->bool { return a < b; }
         fn le(a:u64,b:u64)->bool { return a <= b; }
         fn gt(a:u64,b:u64)->bool { return a > b; }
         fn ge(a:u64,b:u64)->bool { return a >= b; }",
        "const hi = 1n<<63n, max = 2n*hi - 1n;
         function check(run, expected) {
             if (expected < 0n || expected > max)
                 assert.throws(run, WebAssembly.RuntimeError);
             else
                 assert.equal(BigInt.asUintN(64, run()), expected);
         }
         const values = [0n, 1n, 2n, 65535n, 1n<<32n, hi-1n, hi, hi+1n, max-1n, max];
         for (const a of values) {
             check(() => api.neg(a), -a);
             for (const n of [0n, 1n, 32n, 63n]) {
                 check(() => api.shr(a,n), a >> n);
                 check(() => api.shl(a,n), (a << n) & max);
             }
             for (const b of values) {
                 assert.equal(api.lt(a,b), Number(a < b));
                 assert.equal(api.le(a,b), Number(a <= b));
                 assert.equal(api.gt(a,b), Number(a > b));
                 assert.equal(api.ge(a,b), Number(a >= b));
                 check(() => api.add(a,b), a+b);
                 check(() => api.sub(a,b), a-b);
                 check(() => api.mul(a,b), a*b);
                 check(() => api.div(a,b), b ? a/b : -1n);
                 check(() => api.rem(a,b), b ? a%b : -1n);
             }
         }",
    );
}

#[test]
fn implicit_math_dependencies_are_private_even_beside_a_same_named_export() {
    in_engine(
        "fn min(a:i64, b:i64) -> i64 { return math::min(a, b); }",
        "assert.equal(api.min(42n, 50n), 42n);
         assert.deepEqual(Object.keys(api).filter(k => typeof api[k] === 'function'), ['min']);",
    );
}

#[test]
fn wasm_result_contracts_can_observe_a_vector_before_the_caller_reads_it() {
    let src = include_str!("../examples/verified/returned.xeno");
    in_engine(src, "assert.equal(api.main(), 42n);");
    in_engine(
        &src.replace("values, value", "values, 0"),
        "assert.throws(() => api.main(), WebAssembly.RuntimeError);",
    );
}

#[test]
fn wasm_keeps_records_private_and_preserves_old_values_on_field_updates() {
    in_engine(
        include_str!("../examples/verified/counter.xeno"),
        "assert.equal(api.advance, undefined); assert.equal(api.main(), 42n);",
    );
}

#[test]
fn record_initializers_read_each_operand_once_in_source_order_with_vectors() {
    let program = compile(include_str!("../examples/record_io.xeno")).unwrap();
    let mut out = Vec::new();
    program.run_jit(&mut &[2, 39][..], &mut out).unwrap();
    assert_eq!(out, b"42\n");
    check_module(
        include_str!("../examples/record_io.xeno"),
        "
        let data=[2,39];
        const api = new WebAssembly.Instance(mod, {xeno:{read:()=>data.shift()}}).exports;
        assert.equal(api.main(),42n);
        assert.equal(data.length,0);
    ",
    );
}

#[test]
fn nested_immutable_record_values_are_rebuilt_only_along_the_updated_path() {
    in_engine(
        include_str!("../examples/verified/packet.xeno"),
        "assert.equal(api.main(),42n);",
    );
}

fn wide_record() -> String {
    let fields = (0..10_001).map(|i| format!("x{i}:u8,")).collect::<String>();
    format!("struct Huge {{ {fields} }}")
}

#[test]
fn a_layout_query_uses_no_gc_types_even_alongside_a_live_struct() {
    let source = format!(
        "{} struct Small {{ value:i64 }}
        fn main()->i64 {{
            let s = Small {{ value:mem::size_of(Huge) }};
            return s.value;
        }}",
        wide_record()
    );
    in_engine(&source, "assert.equal(api.main(), 10001n);");
}

#[test]
fn oversized_runtime_structs_have_a_diagnostic_before_writing_wasm() {
    let source = format!(
        "{} struct Outer {{ nested:Huge }}
        fn inspect(h:Outer)->i64 {{ return i64(h.nested.x0); }}",
        wide_record()
    );
    let program = compile(&source).unwrap();
    let Err(error) = program.emit_wasm() else {
        panic!("Wasm unexpectedly emitted");
    };
    assert!(
        error.message.contains("Huge") && error.message.contains("10000"),
        "{error:?}"
    );
}

#[test]
fn entry_values_survive_an_exclusive_call_and_the_normal_return_epilogue() {
    in_engine(
        include_str!("../examples/verified/take.xeno"),
        "assert.equal(api.main(), 42n);",
    );
}

#[test]
fn inline_arrays_are_private_to_the_module_even_when_returned_by_a_function() {
    in_engine(
        "fn replace(a:[u64; 3], i:i64) -> [u64; 3] {
            let mut next = a;
            next[i] = u64(0xffffffffffffffff);
            return next;
        }
        fn sample(i:i64)->i64 {
            let a = [u64(0);3];
            let b = replace(a, i);
            assert a[i] == u64(0);
            return i64(b[i] >> 62);
        }
        fn main()->i64 { return sample(1); }",
        "assert.equal(api.main(), 3n);
         assert.equal(api.replace, undefined);
         assert.equal(api.sample(2n), 3n);
         for (const i of [-1n, 3n, 4294967296n])
             assert.throws(() => api.sample(i), WebAssembly.RuntimeError);",
    );
}

#[test]
fn layout_only_arrays_do_not_require_gc_types_in_the_module() {
    let simple = compile("fn main()->i64 {return 42;}")
        .unwrap()
        .emit_wasm()
        .unwrap();
    for src in [
        "fn main()->i64 {return mem::size_of([u8;42]);}",
        "struct Unused { words:[i16;21] } fn main()->i64 {return mem::size_of(Unused);}",
    ] {
        assert_eq!(compile(src).unwrap().emit_wasm().unwrap(), simple);
    }
    in_engine(
        "struct Data { words:[u8;4] } struct Outer { nested:Data }
        fn hidden(x:Outer)->i64 {return 1;}
        fn main()->i64 {return 42;}",
        "assert.equal(api.main(),42n);assert.equal(api.hidden,undefined);",
    );
}

#[test]
fn short_lived_views_reuse_temporary_locals_across_expressions() {
    let checks = "assert (&a[..])[0]==42;".repeat(12_500);
    let source = format!("fn main()->i64 {{ let a=[42]; {checks} return 42; }}");
    in_engine(&source, "assert.equal(api.main(),42n);");
}

#[test]
fn oversized_functions_are_rejected_before_emitting_invalid_modules() {
    let params = (0..1001)
        .map(|i| format!("x{i}:i64"))
        .collect::<Vec<_>>()
        .join(",");
    let locals = (0..49997)
        .map(|i| format!("let x{i}=0;"))
        .collect::<String>();
    for (src, limit) in [
        (format!("fn f({params}) {{return;}}"), "1000 parameters"),
        (format!("fn g(n:i64) {{ {locals} return;}}"), "50000 locals"),
    ] {
        let res = compile(&src).unwrap().emit_wasm();
        let Err(err) = res else {
            panic!("missing diagnostic for {limit}")
        };
        assert!(err.message.contains(limit), "{err:?}");
    }
}

#[test]
fn jit_accepts_only_a_final_success_frame_at_offset_zero() {
    use std::{fs, os::unix::fs::PermissionsExt};
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("program.xeno");
    fs::write(&file, "fn main() { io::write(65); return; }").unwrap();
    let runner = dir.path().join("node");
    fs::write(
        &runner,
        r#"#!/usr/bin/python3
import os, sys
data = sys.stdin.buffer
data.read(int.from_bytes(data.read(4), "little"))
sys.stdout.buffer.write(bytes.fromhex("410000000000" + os.environ["END_FRAME"]))
"#,
    )
    .unwrap();
    fs::set_permissions(&runner, fs::Permissions::from_mode(0o700)).unwrap();
    let probe = |frame: &str| {
        Command::new(env!("CARGO_BIN_EXE_xeno"))
            .arg("run")
            .arg(&file)
            .arg("--jit")
            .env("PATH", dir.path())
            .env("END_FRAME", frame)
            .output()
            .unwrap()
    };
    let done = "020100000000";
    let valid = probe(done);
    assert!(valid.status.success(), "{valid:?}");
    assert_eq!(&valid.stdout, b"A");
    for tail in ["020101000000", "020100000000ff", "020100000000020100000000"] {
        let bad = probe(tail);
        assert!(!bad.status.success(), "{tail}");
        assert_eq!(&bad.stdout, b"A", "{tail}");
        assert!(
            String::from_utf8_lossy(&bad.stderr).contains("invalid response from Wasm JIT"),
            "{bad:?}"
        );
    }
}
