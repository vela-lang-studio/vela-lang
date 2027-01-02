use std::io::{self, Write};
use vela::project::{Project, ProjectTest};

fn failure(test: &ProjectTest<'_>, err: vela::Diagnostic) -> String {
    format!(
        "test {} failed\n{}",
        test.path().display(),
        test.render(&err)
    )
}

#[derive(Default)]
pub struct Options {
    verified: bool,
    total: bool,
}

impl Options {
    pub fn option(&mut self, flag: &str) -> Result<(), String> {
        match flag {
            "--verified" if !self.verified => self.verified = true,
            "--total" if !self.total => self.total = true,
            _ => return Err(format!("unexpected test option '{flag}'")),
        }
        Ok(())
    }

    pub fn run(&self, project: &Project) -> Result<(), String> {
        let tests = project.tests()?;
        let mut programs = Vec::with_capacity(tests.len());
        for test in &tests {
            let program = test.compile().map_err(|e| failure(test, e))?;
            let summary = if self.verified || self.total {
                let (_, summary) =
                    super::verify_program(&program, self.total).map_err(|e| failure(test, e))?;
                format!(" {summary}")
            } else {
                String::new()
            };
            programs.push((program, summary));
        }
        let mut output = io::stdout().lock();
        let mut report = io::stderr().lock();
        if project.app().is_library() {
            writeln!(report, "testing with {}", project.app().path.display())
        } else {
            writeln!(report, "testing without the application entry")
        }
        .map_err(|e| e.to_string())?;
        for (test, (program, summary)) in tests.iter().zip(programs) {
            program
                .run(&mut io::empty(), &mut output)
                .map_err(|e| failure(test, e))?;
            output.flush().map_err(|e| e.to_string())?;
            writeln!(report, "ok {}{summary}", test.path().display()).map_err(|e| e.to_string())?;
        }
        writeln!(report, "{} passed", tests.len()).map_err(|e| e.to_string())
    }
}
