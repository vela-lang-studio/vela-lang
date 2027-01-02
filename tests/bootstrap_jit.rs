#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::io::Write;
use std::process::{Command, Stdio};

const RUNNER: &str = include_str!("../scripts/wasm.cjs");

#[test]
fn buffered_runner_reads_raw_bytes_and_repeats_eof_with_positioned_output() {
    let source = "fn main()->i64 {
        io::write(io::read());
        io::write(io::read());
        assert io::read()==-1;
        return io::read();
    }";
    let module = xeno::compile(source).unwrap().emit_wasm().unwrap();
    let mut child = Command::new("node")
        .env_remove("NODE_OPTIONS")
        .args(["--liftoff-only", "-e", RUNNER, "--", "xeno-buffer", "3"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    input
        .write_all(&(module.len() as u32).to_le_bytes())
        .unwrap();
    input.write_all(&module).unwrap();
    input.write_all(b"\0\xff").unwrap();
    drop(input);
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    let mut expected = Vec::new();
    for (code, pos) in [
        (0u16, source.find("io::write").unwrap()),
        (255, source.rfind("io::write").unwrap()),
        (45, 3),
        (49, 3),
        (10, 3),
        (258, 0),
    ] {
        expected.extend(code.to_le_bytes());
        expected.extend((pos as u32).to_le_bytes());
    }
    assert_eq!(out.stdout, expected);
}
