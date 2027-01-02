use std::io::{self, Write};
use vela::project::Project;

pub fn run(project: &Project) -> Result<(), String> {
    let tests = project.tests()?;
    let mut output = io::stdout().lock();
    let mut report = io::stderr().lock();
    for test in &tests {
        let program = test.compile().map_err(|e| test.render(&e))?;
        program
            .run(&mut io::empty(), &mut output)
            .map_err(|e| test.render(&e))?;
        output.flush().map_err(|e| e.to_string())?;
        writeln!(report, "ok {}", test.path().display()).map_err(|e| e.to_string())?;
    }
    writeln!(report, "{} passed", tests.len()).map_err(|e| e.to_string())
}
