use std::{env, fs, io, process::ExitCode};

const USAGE: &str = "usage: vela <check|run> <file.vela>";

fn main() -> ExitCode {
    match execute() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn execute() -> Result<(), String> {
    let args = env::args_os()
        .skip(1)
        .map(|s| s.into_string().map_err(|_| "expected UTF-8 arguments"))
        .collect::<Result<Vec<_>, _>>()?;
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
        println!("{USAGE}");
        return Ok(());
    }
    let [command, file] = &args[..] else {
        return Err(USAGE.into());
    };
    if !matches!(command.as_str(), "check" | "run") {
        return Err(USAGE.into());
    }
    let source = fs::read_to_string(file).map_err(|err| format!("{file}: {err}"))?;
    let report = |err: vela::Diagnostic| err.render(file, &source);
    let program = vela::compile(&source).map_err(report)?;
    if command == "run" {
        program
            .run(&mut io::stdin().lock(), &mut io::stdout().lock())
            .map_err(report)?;
    }
    Ok(())
}
