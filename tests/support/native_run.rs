#[path = "child.rs"]
mod child;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    process::{Command, Output},
};
use xeno::{NativeTarget, Program};

pub fn execute(program: &Program, direct: bool, input: &[u8]) -> Output {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("program");
    let stdin = dir.path().join("input");
    fs::write(&stdin, input).unwrap();
    if direct {
        fs::write(&exe, program.emit_elf().unwrap()).unwrap();
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o700)).unwrap();
    } else {
        program
            .build_native(NativeTarget::Executable, &exe, &[])
            .unwrap();
    }
    child::output(Command::new(exe).stdin(fs::File::open(stdin).unwrap()))
}
