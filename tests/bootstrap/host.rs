#![cfg(all(target_os = "linux", target_arch = "x86_64"))]
use super::{Format, Session};
use std::process::Command;

#[test]
fn both_compilers_forward_owned_arguments_and_reject_wrong_indexes() {
    for format in [Format::Elf, Format::C] {
        let session = Session::bootstrap(format);
        session.compile_program(
            "fn main()->i64 {
            assert env::count()==3;
            let empty=env::arg(0);
            assert vec::len(&empty)==0;
            let mut data=env::arg(1);
            assert vec::len(&data)==8192;
            assert vec::get(&data,8191)==u8(80);
            vec::push(&mut data,u8(42));
            io::write(65);
            let word=env::arg(2);
            assert vec::len(&word)==3;
            return i64(vec::pop(&mut data));
        }",
        );
        let output = Command::new(session.work.path().join("program"))
            .env("PATH", "/nonexistent")
            .args(["", &"P".repeat(8192), "文"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, b"A42\n");
        session.trap(
            "fn main(){let a=env::arg(-1);return;}",
            "argument index out of bounds",
        );
        session.reject_at_seed_offset("fn main(){let a=env::arg(true);return;}", "expected i64");
    }
}
