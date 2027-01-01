use std::{
    fs, io,
    os::unix::fs::PermissionsExt,
    process::{Command, Output, Stdio},
    time::Duration,
};
use vela::{NativeTarget, Program};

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
    // A concurrent fork can inherit the writable descriptor until its own exec.
    // Retry only an unstarted executable. Never rerun a program after it starts.
    let mut attempt = 0;
    let child = loop {
        let result = Command::new(&exe)
            .stdin(fs::File::open(&stdin).unwrap())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        match result {
            Err(err) if err.kind() == io::ErrorKind::ExecutableFileBusy && attempt < 6 => {
                std::thread::sleep(Duration::from_millis(1 << attempt));
                attempt += 1;
            }
            other => break other.unwrap(),
        }
    };
    child.wait_with_output().unwrap()
}
