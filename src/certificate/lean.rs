use super::Diagnostic;
use std::{io, path::Path, process::Output};

// Counting refines execution independently of the base translation theorem.
const LOOP_RESULTS: &[&str] = &[
    "Xeno.Loop.countCorrect",
    "Xeno.Loop.countBound",
    "Xeno.Loop.returnWithCount",
    "Xeno.Loop.countStable",
];

fn approved(line: &str, name: &str) -> bool {
    let Some(report) = line.strip_prefix(&format!("'{name}' ")) else {
        return false;
    };
    report == "does not depend on any axioms"
        || report
            .strip_prefix("depends on axioms: [")
            .and_then(|names| names.strip_suffix(']'))
            .is_some_and(|names| {
                names
                    .split(',')
                    .all(|n| matches!(n.trim(), "propext" | "Quot.sound" | "Classical.choice"))
            })
}

pub(super) fn check(source: &mut String, counted: bool) -> Result<(), Diagnostic> {
    use std::fmt::Write;
    let mut names = std::iter::once("Xeno.object_correct")
        .chain(if counted { LOOP_RESULTS } else { &[] }.iter().copied());
    for name in names.clone() {
        writeln!(source, "#print axioms {name}").unwrap();
    }
    let fail = |e: std::io::Error| Diagnostic::tool(format!("cannot check Lean certificate: {e}"));
    let dir = tempfile::tempdir().map_err(fail)?;
    std::fs::write(dir.path().join("Xeno.lean"), source).map_err(fail)?;
    let output = run(dir.path()).map_err(fail)?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut lines = stdout.lines();
    let clean = names.all(|name| lines.next().is_some_and(|line| approved(line, name)))
        && lines.next().is_none();
    if !output.status.success() || !output.stderr.is_empty() || !clean {
        return Err(Diagnostic::tool(format!(
            "Lean certificate rejected: {stdout}{}",
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    Ok(())
}

#[cfg(not(unix))]
fn run(_: &Path) -> io::Result<Output> {
    Err(io::Error::other(
        "certificate checking requires a Unix host",
    ))
}

#[cfg(unix)]
fn run(dir: &Path) -> io::Result<Output> {
    use rustix::process::{Pid, Signal, kill_process_group};
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};

    let mut child = Command::new("lean")
        .current_dir(dir)
        .args(["-DwarningAsError=true", "Xeno.lean"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()?;
    let output = collect(&mut child);
    if output.is_err() {
        // A helper may still own a pipe after its parent has exited. The group
        // leader remains unreaped until both pipes are closed.
        if let Some(group) = Pid::from_raw(child.id() as i32).filter(|id| id.as_raw_pid() > 1) {
            let _ = kill_process_group(group, Signal::KILL);
        }
        let _ = child.kill();
        let _ = child.wait();
    }
    output
}

#[cfg(unix)]
fn collect(child: &mut std::process::Child) -> io::Result<Output> {
    use rustix::io::ioctl_fionbio;
    use std::time::{Duration, Instant};

    fn drain(input: &mut impl io::Read, result: &mut Vec<u8>) -> io::Result<bool> {
        let mut block = [0; 8192];
        loop {
            match input.read(&mut block) {
                Ok(0) => return Ok(true),
                Ok(n) if result.len() + n > 65536 => {
                    return Err(io::Error::other("Lean output limit exceeded"));
                }
                Ok(n) => result.extend_from_slice(&block[..n]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(false),
                Err(e) => return Err(e),
            }
        }
    }

    let mut out = child.stdout.take().unwrap();
    let mut err = child.stderr.take().unwrap();
    ioctl_fionbio(&out, true)?;
    ioctl_fionbio(&err, true)?;
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        let finished = drain(&mut out, &mut stdout)?;
        if drain(&mut err, &mut stderr)?
            && finished
            && let Some(status) = child.try_wait()?
        {
            return Ok(Output {
                status,
                stdout,
                stderr,
            });
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Err(io::Error::new(
        io::ErrorKind::TimedOut,
        "Lean timeout after 30 seconds",
    ))
}
