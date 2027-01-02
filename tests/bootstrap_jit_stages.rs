#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

#[path = "bootstrap_jit/driver.rs"]
mod driver;
use driver::{RUNNER, jit_driver, node, packet};
#[path = "bootstrap_project/stages.rs"]
mod stages;

#[test]
fn both_second_generations_execute_bytes_and_propagate_runtime_contracts() {
    let path = node();
    let success = packet(
        &path,
        include_str!("../examples/verified/packed_frame.xeno"),
        b"",
    );
    let reverse = packet(&path, include_str!("../examples/bytes.xeno"), b"\xff\0abc");
    let fail = "fn main()->i64 ensures result==42; {io::write(255);return 0;}";
    let trap = packet(&path, fail, b"");
    let mut failure = format!("1\n{}\n1\n", fail.find("==").unwrap()).into_bytes();
    failure.extend(b"\xffpostcondition failed");
    let cases: Vec<(&[u8], i32, &[u8])> = vec![
        (&success, 0, b"0\n0\n3\n42\n"),
        (&reverse, 0, b"0\n0\n5\ncba\0\xff"),
        (&trap, 0, &failure),
    ];
    stages::generations(&jit_driver(RUNNER), &cases);
}
