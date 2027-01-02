use super::Value;
use rustix::fs::{MemfdFlags, memfd_create};
use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Read, Seek, Write};
use std::os::unix::{ffi::OsStrExt, process::ExitStatusExt};
use std::process::Command;

pub(super) fn run(args: &[Value], quiet: bool) -> i64 {
    execute(&args[0].elements(), &args[1].elements(), &args[2], quiet)
        .unwrap_or_else(|error| -i64::from(error.raw_os_error().unwrap_or(5)))
}

fn anonymous_file() -> io::Result<File> {
    Ok(memfd_create(c"xeno", MemfdFlags::CLOEXEC)?.into())
}

// Files let the child produce any amount of output before consuming its input.
fn execute(argv: &[i64], input: &[i64], output: &Value, quiet: bool) -> io::Result<i64> {
    let invalid = || io::Error::from_raw_os_error(22);
    let encoded = argv.iter().map(|&n| n as u8).collect::<Vec<_>>();
    let mut args = encoded
        .strip_suffix(&[0])
        .ok_or_else(invalid)?
        .split(|&n| n == 0);
    let program = args
        .next()
        .filter(|path| path.contains(&b'/'))
        .ok_or_else(invalid)?;
    let mut stdin = anonymous_file()?;
    stdin.write_all(&input.iter().map(|&n| n as u8).collect::<Vec<_>>())?;
    stdin.rewind()?;
    let mut stdout = anonymous_file()?;
    let mut command = Command::new(OsStr::from_bytes(program));
    command
        .args(args.map(OsStr::from_bytes))
        .stdin(stdin)
        .stdout(stdout.try_clone()?);
    let stderr = quiet.then(anonymous_file).transpose()?;
    if let Some(file) = &stderr {
        command.stderr(file.try_clone()?);
    }
    let status = command.status()?;
    if let Some(file) = stderr
        && file.metadata()?.len() != 0
    {
        return Ok(-4096); // Outside Linux's negative errno range.
    }
    let code = status
        .code()
        .unwrap_or_else(|| 256 + status.signal().unwrap());
    stdout.rewind()?;
    let mut bytes = Vec::new();
    stdout.read_to_end(&mut bytes)?;
    *output.vector().borrow_mut() = bytes.into_iter().map(i64::from).collect();
    Ok(i64::from(code))
}
