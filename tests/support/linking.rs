use std::path::Path;
use std::process::{Command, Output};

pub fn xeno(dir: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xeno"));
    cmd.current_dir(dir)
        .env("XENO_CACHE_DIR", dir.join(".cache"));
    cmd
}

pub fn ok(cmd: &mut Command) -> Output {
    let output = cmd.output().unwrap();
    assert!(
        output.status.success(),
        "{cmd:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

pub fn cc(dir: &Path) -> Command {
    let mut cmd = Command::new(std::env::var_os("CC").unwrap_or_else(|| "cc".into()));
    cmd.current_dir(dir);
    cmd
}

pub fn text(dir: &Path, tool: &str, args: &[&str]) -> String {
    String::from_utf8(ok(Command::new(tool).current_dir(dir).args(args)).stdout).unwrap()
}

pub fn fails(cmd: &mut Command, message: &str) {
    let output = cmd.output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{cmd:?}: {stderr}");
    assert!(stderr.contains(message), "{cmd:?}: {stderr}");
}

pub fn run_isolated(path: &Path) -> Vec<u8> {
    ok(Command::new(path)
        .current_dir("/")
        .env_remove("LD_LIBRARY_PATH")
        .env_remove("LD_PRELOAD"))
    .stdout
}
