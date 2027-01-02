use std::io::{self, Write};
use xeno::project::{Project, ProjectTest};

fn failure(test: &ProjectTest<'_>, err: xeno::Diagnostic) -> String {
    format!(
        "test {} failed\n{}",
        test.path().display(),
        test.render(&err)
    )
}

#[derive(Default, PartialEq)]
enum Engine {
    #[default]
    Interpreter,
    Jit,
    #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
    Native,
}

#[derive(Default)]
pub struct Options {
    verified: bool,
    total: bool,
    engine: Engine,
}

impl Options {
    pub fn option(&mut self, flag: &str) -> Result<(), String> {
        match flag {
            "--verified" if !self.verified => self.verified = true,
            "--total" if !self.total => self.total = true,
            "--jit" if self.engine == Engine::Interpreter => self.engine = Engine::Jit,
            #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
            "--native" if self.engine == Engine::Interpreter => self.engine = Engine::Native,
            #[cfg(not(all(target_arch = "x86_64", target_os = "linux")))]
            "--native" => return Err("native tests require Linux x86-64".into()),
            _ => return Err(format!("unexpected test option '{flag}'")),
        }
        Ok(())
    }

    pub fn run(&self, project: &Project) -> Result<(), String> {
        let tests = project.tests()?;
        let count = tests.len();
        let mut programs = Vec::with_capacity(count);
        for test in tests {
            let program = test.compile().map_err(|e| failure(&test, e))?;
            let summary = if self.verified || self.total {
                let (_, summary) =
                    super::verify_program(&program, self.total).map_err(|e| failure(&test, e))?;
                format!(" {summary}")
            } else {
                String::new()
            };
            program
                .check_execution_abi(self.engine == Engine::Interpreter)
                .map_err(|e| failure(&test, e))?;
            programs.push((test, program, summary));
        }
        let mut report = io::stderr().lock();
        if project.app().is_library() {
            writeln!(report, "testing with {}", project.app().path.display())
        } else {
            writeln!(report, "testing without the application entry")
        }
        .map_err(|e| e.to_string())?;
        for (test, program, summary) in programs {
            match self.engine {
                #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
                Engine::Native => native(&test, &program)?,
                Engine::Interpreter | Engine::Jit => {
                    super::run(
                        &program,
                        self.engine == Engine::Jit,
                        &mut io::empty(),
                        &[],
                        |e| failure(&test, e),
                    )?;
                }
            }
            writeln!(report, "ok {}{summary}", test.path().display()).map_err(|e| e.to_string())?;
        }
        writeln!(report, "{count} passed").map_err(|e| e.to_string())
    }
}

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
fn native(test: &ProjectTest<'_>, program: &xeno::Program) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    use std::process::{Command, Stdio};
    let bytes = program.emit_elf().map_err(|e| failure(test, e))?;
    let report = |e| format!("native test {}: {e}", test.path().display());
    let dir = tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()
        .map_err(report)?;
    let path = dir.path().join("test");
    super::build::write_elf(&path, bytes)?;
    let result = Command::new(path)
        .stdin(Stdio::null())
        .stdout(Stdio::inherit())
        .output()
        .map_err(report)?;
    if result.status.success() {
        return Ok(());
    }
    let message = String::from_utf8_lossy(&result.stderr);
    if let Some((offset, reason)) = message
        .trim_end()
        .strip_prefix("error at byte ")
        .and_then(|s| s.split_once(": "))
        && let Ok(at) = offset.parse()
    {
        return Err(failure(
            test,
            xeno::Diagnostic {
                offset: Some(at),
                message: reason.into(),
            },
        ));
    }
    Err(format!(
        "native test {} failed ({}): {message}",
        test.path().display(),
        result.status
    ))
}
