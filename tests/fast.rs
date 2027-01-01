#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::fs::{self, Permissions};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use vela::compile;

fn execute(source: &str, input: &[u8]) -> Output {
    static SPAWN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let bytes = compile(source).unwrap().emit_elf().unwrap();
    let dir = std::env::temp_dir().join(format!(
        "vela-fast-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("program");
    // A concurrent fork can temporarily inherit another test's writable executable.
    let guard = SPAWN.lock().unwrap();
    fs::write(&path, &bytes).unwrap();
    fs::set_permissions(&path, Permissions::from_mode(0o700)).unwrap();
    let mut child = Command::new(&path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(guard);
    child.stdin.take().unwrap().write_all(input).unwrap();
    let out = child.wait_with_output().unwrap();
    fs::remove_dir_all(dir).unwrap();
    out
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
fn native_frames_keep_arguments_locals_and_contracts_separate() {
    result(include_str!("../examples/count.vela"), b"", b"42\n");
    result(
        include_str!("../examples/verified/clamp.vela"),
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
    let count = include_str!("../examples/count.vela");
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
