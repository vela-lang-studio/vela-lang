use std::{env, fs, io, io::Write, process::ExitCode};

const USAGE: &str = "usage: vela <check|run> <file.vela>
       vela verify <file.vela> [--emit-smt <file.smt2>]";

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
    let [command, file, options @ ..] = &args[..] else {
        return Err(USAGE.into());
    };
    let smt = match (command.as_str(), options) {
        ("check" | "run" | "verify", []) => None,
        ("verify", [flag, path]) if flag == "--emit-smt" => Some(path),
        _ => return Err(USAGE.into()),
    };
    let source = fs::read_to_string(file).map_err(|err| format!("{file}: {err}"))?;
    let report = |err: vela::Diagnostic| err.render(file, &source);
    let program = vela::compile(&source).map_err(report)?;
    if command == "verify" {
        let proof = program.verify().map_err(report)?;
        if let Some(path) = smt {
            fs::File::create_new(path)
                .and_then(|mut file| file.write_all(proof.smt2.as_bytes()))
                .map_err(|e| format!("{path}: {e}"))?;
        }
        println!(
            "verified scalar IR, {} queries (partial correctness)",
            proof.obligations
        );
    } else if command == "run" {
        program
            .run(&mut io::stdin().lock(), &mut io::stdout().lock())
            .map_err(report)?;
    }
    Ok(())
}
