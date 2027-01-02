use super::{ProcessMode, Value};
use rustix::fs::{MemfdFlags, SealFlags, fcntl_add_seals, memfd_create};
use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Read, Seek, Write};
use std::os::fd::AsRawFd;
use std::os::unix::{
    ffi::OsStrExt,
    process::{CommandExt, ExitStatusExt},
};
use std::process::Command;

pub(super) fn variable(args: &[Value]) -> bool {
    let name: Vec<_> = args[0].elements().iter().map(|&b| b as u8).collect();
    if name.is_empty() || name.contains(&0) || name.contains(&b'=') {
        return false;
    }
    let Some(value) = std::env::var_os(OsStr::from_bytes(&name)) else {
        return false;
    };
    *args[1].vector().borrow_mut() = value.as_bytes().iter().copied().map(i64::from).collect();
    true
}

pub(super) fn image(out: &Value) -> bool {
    let Ok(bytes) = std::fs::read("/proc/self/exe") else {
        return false;
    };
    *out.vector().borrow_mut() = bytes.into_iter().map(i64::from).collect();
    true
}

pub(super) fn write_stderr(arg: &Value) -> bool {
    let bytes = arg.elements().iter().map(|&n| n as u8).collect::<Vec<_>>();
    write_errors(&bytes)
}

pub(super) fn write_errors(mut pending: &[u8]) -> bool {
    // std::io::Stderr reports success on EBADF.
    let stderr = io::stderr();
    while !pending.is_empty() {
        match rustix::io::write(&stderr, pending) {
            Err(rustix::io::Errno::INTR) => continue,
            Err(_) | Ok(0) => return false,
            Ok(written) => pending = &pending[written..],
        }
    }
    true
}

pub(super) fn run(args: &[Value], mode: ProcessMode) -> i64 {
    execute(&args[0].elements(), &args[1].elements(), &args[2], mode)
        .unwrap_or_else(|error| -i64::from(error.raw_os_error().unwrap_or(5)))
}

fn anonymous_file() -> io::Result<File> {
    Ok(memfd_create(c"xeno", MemfdFlags::CLOEXEC)?.into())
}

// The child reopens the parent's sealed inputs by name. No descriptor
// needs to survive exec, including during other concurrent launches.
fn file_argument(data: &mut &[u8]) -> io::Result<File> {
    let invalid = || io::Error::from_raw_os_error(22);
    let (size, remaining) = data.split_first_chunk::<8>().ok_or_else(invalid)?;
    let size = usize::try_from(u64::from_le_bytes(*size)).map_err(|_| invalid())?;
    let (bytes, rest) = remaining.split_at_checked(size).ok_or_else(invalid)?;
    let mut file = File::from(memfd_create(
        c"xeno",
        MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING,
    )?);
    file.write_all(bytes)?;
    fcntl_add_seals(
        &file,
        SealFlags::SEAL | SealFlags::SHRINK | SealFlags::GROW | SealFlags::WRITE,
    )?;
    *data = rest;
    Ok(file)
}

fn path_command(
    encoded: &[u8],
    mut payload: Option<&[u8]>,
    files: &mut Vec<File>,
) -> io::Result<Command> {
    let invalid = || io::Error::from_raw_os_error(22);
    let mut args = encoded
        .strip_suffix(&[0])
        .ok_or_else(invalid)?
        .split(|&n| n == 0);
    let program = args
        .next()
        .filter(|path| path.contains(&b'/'))
        .ok_or_else(invalid)?;
    let mut command = Command::new(OsStr::from_bytes(program));
    for arg in args {
        if arg.is_empty()
            && let Some(data) = &mut payload
        {
            let file = file_argument(data)?;
            command.arg(format!(
                "/proc/{}/fd/{}",
                std::process::id(),
                file.as_raw_fd()
            ));
            files.push(file);
        } else {
            command.arg(OsStr::from_bytes(arg));
        }
    }
    if payload.is_some_and(|bytes| !bytes.is_empty()) {
        return Err(invalid());
    }
    Ok(command)
}

// Files let the child produce any amount of output before consuming its input.
fn execute(source: &[i64], input: &[i64], output: &Value, mode: ProcessMode) -> io::Result<i64> {
    let encoded = source.iter().map(|&n| n as u8).collect::<Vec<_>>();
    let input = input.iter().map(|&n| n as u8).collect::<Vec<_>>();
    let mut files = Vec::new();
    let mut image;
    let mut command = if mode == ProcessMode::Image {
        if encoded.len() < 64 || !encoded.starts_with(b"\x7fELF\x02\x01\x01") {
            return Err(io::Error::from_raw_os_error(8));
        }
        image = anonymous_file()?;
        // An embedding host may have closed standard descriptors after startup.
        // Child stream redirection must not replace the file used for exec.
        if image.as_raw_fd() < 3 {
            image = rustix::io::fcntl_dupfd_cloexec(&image, 3)?.into();
        }
        image.write_all(&encoded)?;
        let mut command = Command::new(format!("/proc/self/fd/{}", image.as_raw_fd()));
        command.arg0("xeno-test");
        command
    } else {
        path_command(
            &encoded,
            (mode == ProcessMode::Files).then_some(input.as_slice()),
            &mut files,
        )?
    };
    let mut stdin = anonymous_file()?;
    if mode != ProcessMode::Files {
        stdin.write_all(&input)?;
        stdin.rewind()?;
    }
    drop(input);
    let mut stdout = anonymous_file()?;
    command.stdin(stdin).stdout(stdout.try_clone()?);
    let stderr = (mode == ProcessMode::Quiet)
        .then(anonymous_file)
        .transpose()?;
    if let Some(file) = &stderr {
        command.stderr(file.try_clone()?);
    }
    let status = command.status()?;
    drop(files);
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
