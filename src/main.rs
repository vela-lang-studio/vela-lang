mod cli;
use std::{env, io::Write, process::ExitCode};

fn main() -> ExitCode {
    match execute() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(std::io::stderr().lock(), "{error}");
            ExitCode::FAILURE
        }
    }
}

fn execute() -> Result<(), String> {
    let mut argv = env::args_os().skip(1);
    let mut args = Vec::new();
    for arg in argv.by_ref() {
        if arg == "--" && args.first().is_some_and(|command| command == "run") {
            break;
        }
        args.push(arg.into_string().map_err(|_| "expected UTF-8 arguments")?);
    }
    let program_args: Vec<_> = argv.collect();
    let bytes: Vec<_> = program_args
        .iter()
        .map(|arg| arg.as_encoded_bytes())
        .collect();
    cli::execute(&args, &bytes)
}
