use std::{
    io,
    process::{Command, Output, Stdio},
    time::Duration,
};

pub fn output(command: &mut Command) -> Output {
    // A concurrent fork can inherit a writable descriptor until its own exec.
    // Retry only an unstarted executable. Never rerun a program after it starts.
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut attempt = 0;
    let child = loop {
        match command.spawn() {
            Err(err) if err.kind() == io::ErrorKind::ExecutableFileBusy && attempt < 6 => {
                std::thread::sleep(Duration::from_millis(1 << attempt));
                attempt += 1;
            }
            other => break other.unwrap(),
        }
    };
    child.wait_with_output().unwrap()
}
