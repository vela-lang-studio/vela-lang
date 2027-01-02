#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::fs::{self, Permissions};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Output, Stdio};
use xeno::compile;

fn execute(source: &str, input: &[u8]) -> Output {
    let mut child = spawn(source, Stdio::piped(), Stdio::piped());
    child.stdin.take().unwrap().write_all(input).unwrap();
    child.wait_with_output().unwrap()
}

fn spawn(source: &str, input: Stdio, output: Stdio) -> std::process::Child {
    static SPAWN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let bytes = compile(source).unwrap().emit_elf().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("program");
    // A concurrent fork can temporarily inherit another test's writable executable.
    let _guard = SPAWN.lock().unwrap();
    fs::write(&path, &bytes).unwrap();
    fs::set_permissions(&path, Permissions::from_mode(0o700)).unwrap();
    Command::new(&path)
        .stdin(input)
        .stdout(output)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

#[test]
fn a_unit_entry_runs_without_an_interpreter_or_dynamic_loader() {
    let source = "fn main() { return; }";
    let bytes = compile(source).unwrap().emit_elf().unwrap();
    assert_eq!(&bytes[..6], b"\x7fELF\x02\x01");
    let out = execute(source, b"");
    assert!(out.status.success(), "{out:?}");
    assert!(out.stdout.is_empty() && out.stderr.is_empty());
}

fn result(source: &str, input: &[u8], expected: &[u8]) {
    let out = execute(source, input);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, expected, "{source}");
    assert!(out.stderr.is_empty(), "{out:?}");
}

#[test]
fn entry_prints_the_full_signed_range() {
    for n in [0, -1, 42, i64::MIN, i64::MAX] {
        result(
            &format!("fn main() -> i64 {{ return {n}; }}"),
            b"",
            format!("{n}\n").as_bytes(),
        );
    }
}

#[test]
fn checked_arithmetic_and_boolean_branches_are_lowered_to_instructions() {
    result(
        "fn main()->i64 {
        if 6 * 7 == 42 && !(1 >= 5 || -1 < -5) && (-17 % 3 == -2 || 1 / 0 == 0) {
            return 44 + -9 / 3 - -1;
        }
        return 0;
    }",
        b"",
        b"42\n",
    );
    for (expr, expected) in [
        ("1 / 0", "division by zero"),
        ("-9223372036854775808 % -1", "integer overflow"),
        ("-(-9223372036854775808)", "integer overflow"),
        ("9223372036854775807 + 1", "integer overflow"),
        ("9223372036854775807 * 2", "integer overflow"),
    ] {
        let source = format!("fn main() -> i64 {{ return {expr}; }}");
        let out = execute(&source, b"");
        assert_eq!(out.status.code(), Some(1), "{expr}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(expected),
            "{out:?}"
        );
    }
}

#[test]
fn bitfield_edits_and_shift_counts_use_all_sixty_four_bits() {
    result(
        include_str!("../examples/verified/bitfield.xeno"),
        b"",
        b"42\n",
    );
    for (op, count) in [("<<", -1), (">>", 64), ("<<", 1 << 32), (">>", i64::MIN)] {
        let source = format!("fn main()->i64 {{ return -3 {op} {count}; }}");
        let pos = source.find(op).unwrap();
        let out = execute(&source, b"");
        assert_eq!(out.status.code(), Some(1), "{source}");
        assert!(out.stdout.is_empty());
        assert_eq!(
            out.stderr,
            format!("error at byte {pos}: shift count out of range\n").as_bytes()
        );
    }
}

#[test]
fn native_frames_keep_arguments_locals_and_contracts_separate() {
    result(include_str!("../examples/count.xeno"), b"", b"42\n");
    result(
        include_str!("../examples/verified/clamp.xeno"),
        b"",
        b"42\n",
    );
    result(
        "fn main() -> i64 { return fib(10); }
        fn fib(n: i64) -> i64 {
            if n < 2 { return n; }
            return fib(n - 1) + fib(n - 2);
        }",
        b"",
        b"55\n",
    );
    let count = include_str!("../examples/count.xeno");
    for (from, to, reason) in [
        ("n >= 0", "n < 0", "precondition"),
        ("result == n", "result != n", "postcondition"),
        ("i <= n", "i < n", "loop invariant"),
        ("assert i == n", "assert i != n", "assertion"),
    ] {
        let out = execute(&count.replace(from, to), b"");
        assert_eq!(out.status.code(), Some(1));
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(reason),
            "{out:?}"
        );
    }
}

#[test]
fn native_byte_streams_and_text_include_embedded_zeros() {
    result(
        r#"fn echo(label: str) {
        io::print(label);
        let mut ch = io::read();
        while ch != -1 {
            io::write(ch);
            ch = io::read();
        }
        io::println("");
        return;
    }
    fn main()->i64 {
        echo("字\0");
        io::println(text::len("字"));
        io::write(text::byte("abc", 2));
        io::print(-2);
        return 42;
    }"#,
        b"a\0\xff",
        b"\xe5\xad\x97\0a\0\xff\n3\nc-242\n",
    );
    for body in [
        "io::write(256);",
        "io::write(-1);",
        "io::write(text::byte(\"\", 0));",
    ] {
        let out = execute(&format!("fn main(){{ {body} return; }}"), b"");
        assert_eq!(out.status.code(), Some(1));
        assert!(!out.stderr.is_empty());
    }
}

#[test]
fn owned_vectors_survive_growth_transfer_and_early_return() {
    result(
        include_str!("../examples/bytes.xeno"),
        b"\x80\0a",
        b"a\0\x80",
    );
    result(
        "fn fill(n:i64, dst:&mut Vec<i64>) {
        let mut i = 0;
        while i < n {
            vec::push(dst, i);
            i = i + 1;
        }
        return;
    }
    fn pass(xs:Vec<i64>) -> Vec<i64> {
        let temp = vec::new();
        if vec::len(&temp) == 0 { return xs; }
        return temp;
    }
    fn main()->i64 {
        let mut data = vec::new();
        fill(100000, &mut data);
        data = pass(data);
        let top = vec::pop(&mut data);
        vec::set(&mut data, 0, 10);
        let mut k = 0;
        while k < 5000 {
            let mut scratch = vec::new();
            vec::push(&mut scratch, k);
            k = k + 1;
        }
        return top + vec::get(&data, 0) + vec::len(&data);
    }",
        b"",
        b"200008\n",
    );
    for body in [
        "let x = vec::pop(&mut v);",
        "let x = vec::get(&v, 0);",
        "vec::push(&mut v, 0); vec::set(&mut v, -1, 0);",
        "vec::push(&mut v, 0); let x = vec::get(&v, 1);",
    ] {
        let out = execute(
            &format!("fn main() {{ let mut v = vec::new(); {body} return; }}"),
            b"",
        );
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("vector"),
            "{out:?}"
        );
    }
}

#[test]
fn the_private_calling_convention_cannot_stand_in_for_a_c_abi() {
    for decl in [
        r#"extern "C" fn c_noop();"#,
        r#"pub extern "C" fn v_noop() { return; }"#,
    ] {
        let source = format!("{decl} fn main() {{ return; }}");
        let result = compile(&source).unwrap().emit_elf();
        assert!(matches!(result, Err(e) if e.message.contains("C ABI")));
    }
}

#[test]
fn native_io_errors_report_the_failing_byte_offset() {
    let read = "fn main() -> i64 { return io::read(); }";
    let out = spawn(read, fs::File::open(".").unwrap().into(), Stdio::piped())
        .wait_with_output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        String::from_utf8(out.stderr).unwrap(),
        format!(
            "error at byte {}: input error\n",
            read.find("io::read").unwrap()
        )
    );
    for call in ["io::write(7)", "io::print(42)", "io::println(\"x\")"] {
        let source = format!("fn main() {{ {call}; return; }}");
        let full = fs::OpenOptions::new()
            .write(true)
            .open("/dev/full")
            .unwrap();
        let out = spawn(&source, Stdio::null(), full.into())
            .wait_with_output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1));
        assert_eq!(
            String::from_utf8(out.stderr).unwrap(),
            format!(
                "error at byte {}: output error\n",
                source.find(call).unwrap()
            )
        );
    }
}

#[test]
fn narrowing_checks_the_result_of_sign_or_zero_extension() {
    for (ty, lo, hi) in [
        ("i8", -128, 127),
        ("u8", 0, 255),
        ("i16", -32768, 32767),
        ("u16", 0, 65535),
        ("i32", -2147483648, 2147483647),
        ("u32", 0, 4294967295i64),
    ] {
        for n in [lo, hi, lo - 1, hi + 1] {
            let source = format!("fn main()->i64 {{ return i64({ty}({n})); }}");
            if (lo..=hi).contains(&n) {
                result(&source, b"", format!("{n}\n").as_bytes());
            } else {
                let output = execute(&source, b"");
                assert_eq!(output.status.code(), Some(1), "{source}");
                let pos = source.find(ty).unwrap();
                assert_eq!(
                    output.stderr,
                    format!("error at byte {pos}: integer overflow\n").as_bytes()
                );
            }
        }
    }
}

#[test]
fn narrow_arithmetic_reports_the_overflowing_operator() {
    for (expr, op) in [
        ("-i8(-128)", "-"),
        ("u8(255) + u8(1)", "+"),
        ("u16(0) - u16(1)", "-"),
        ("i16(256) * i16(128)", "*"),
        ("i32(-2147483648) / i32(-1)", "/"),
        ("i8(-128) % i8(-1)", "%"),
    ] {
        let source = format!("fn main() {{ let v = i64({expr}); return; }}");
        let out = execute(&source, b"");
        let pos = source.find(op).unwrap();
        assert_eq!(out.status.code(), Some(1), "{source}");
        assert_eq!(
            out.stderr,
            format!("error at byte {pos}: integer overflow\n").as_bytes()
        );
    }
}

#[test]
fn fixed_width_shifts_discard_high_bits_and_check_counts_before_shifting() {
    result(include_str!("../examples/integers.xeno"), b"", b"42\n");
    result(
        "fn main()->i64 { return i64(i8(1) << 7 >> 2); }",
        b"",
        b"-32\n",
    );
    for expr in ["i8(1) << 8", "u16(1) >> 16", "u32(1) << 32"] {
        let source = format!("fn main() {{ let v = {expr}; return; }}");
        let output = execute(&source, b"");
        assert_eq!(output.status.code(), Some(1), "{source}");
        let pos = source.find(['<', '>']).unwrap();
        assert_eq!(
            output.stderr,
            format!("error at byte {pos}: shift count out of range\n").as_bytes()
        );
    }
}

#[test]
fn unsigned_operations_use_the_high_bit_for_magnitude() {
    result(
        "fn main()->i64 {
        let hi = u64(1) << 63;
        let max = ~u64(0);
        assert hi > u64(0) && hi >= u64(1);
        assert u64(0) < hi && hi <= max;
        assert hi - u64(1) + u64(1) == hi;
        assert hi * u64(1) == hi;
        assert max / hi == u64(1) && u64(0) % max == u64(0);
        assert max >> 1 == u64(9223372036854775807);
        return i64(max % hi);
    }",
        b"",
        b"9223372036854775807\n",
    );
    for expr in [
        "u64(-1)",
        "i64(~u64(0))",
        "i8(~u64(0))",
        "-u64(1)",
        "u64(0) - u64(1)",
        "~u64(0) + u64(1)",
        "u64(2) * (u64(1) << 63)",
    ] {
        let source = format!("fn main() {{ let n = {expr}; return; }}");
        let out = execute(&source, b"");
        assert_eq!(out.status.code(), Some(1), "{source}");
        assert!(
            String::from_utf8_lossy(&out.stderr).ends_with("integer overflow\n"),
            "{out:?}"
        );
    }
}

#[test]
fn result_contracts_borrow_the_return_slot_without_consuming_it() {
    let src = include_str!("../examples/verified/returned.xeno");
    let got = execute(src, b"");
    assert!(got.status.success(), "{got:?}");
    assert_eq!(got.stdout, b"42\n");
    let bad = execute(&src.replace("values, value", "values, 0"), b"");
    assert_eq!(bad.status.code(), Some(1), "{bad:?}");
    assert!(
        String::from_utf8_lossy(&bad.stderr).contains("postcondition failed"),
        "{bad:?}"
    );
}

#[test]
fn a_direct_elf_returns_records_into_the_caller_and_copies_mutable_slots() {
    result(
        include_str!("../examples/verified/counter.xeno"),
        b"",
        b"42\n",
    );
    result(
        include_str!("../examples/record_io.xeno"),
        &[2, 39],
        b"42\n",
    );
}

#[test]
fn packed_field_loads_extend_at_the_declared_width_and_return_to_the_right_frame() {
    result(
        "struct All { a:i8,b:u8,c:i16,d:u16,e:i32,f:u32,g:i64,h:u64 }
        fn build() -> All {
            return All { a:i8(-128), b:u8(255), c:i16(-32768), d:u16(65535),
                e:i32(-2147483648), f:u32(4294967295), g:-9223372036854775808,
                h:~u64(0) };
        }
        fn step(x:All,n:i64,y:All)->All
            ensures result.a == x.a;
            ensures result.h == x.h;
        {
            if n == 0 { return x; }
            let mut z=x;
            z.g=z.g+1;
            return step(z,n-1,y);
        }
        fn main() -> i64 {
            let mut base=build();
            let mut before = base;
            let mut n=0;
            while n<20000 {
                before = base;
                base = step(base,2,build());
                n=n+1;
            }
            assert before.g + 2 == base.g;
            assert base.g == -9223372036854775808 + 40000;
            assert base.a==i8(-128) && base.b==u8(255);
            assert base.c==i16(-32768) && base.d==u16(65535);
            assert base.e==i32(-2147483648) && base.f==u32(4294967295);
            assert base.h==~u64(0);
            return 42;
        }",
        b"",
        b"42\n",
    );
}

#[test]
fn a_nested_record_copy_keeps_padding_and_sibling_offsets() {
    result(
        include_str!("../examples/verified/packet.xeno"),
        b"",
        b"42\n",
    );
}

#[test]
fn entry_values_survive_an_exclusive_call_and_the_normal_return_epilogue() {
    result(include_str!("../examples/verified/take.xeno"), b"", b"42\n");
}
