use std::path::Path;
use std::{env, fs, io, io::Write, process::ExitCode};
use vela::project::{self, LockMode};

const USAGE: &str = "usage: vela init [dir] [--name NAME]
       vela <check|run> <file.vela>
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
    if args[0] == "init" {
        return init(&args[1..]);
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

fn init(args: &[String]) -> Result<(), String> {
    let (mut name, mut dir) = (None, None);
    let mut args = args.iter().map(String::as_str);
    while let Some(arg) = args.next() {
        match arg {
            "--name" if name.is_none() => name = Some(args.next().ok_or(USAGE)?),
            path if !path.starts_with('-') && dir.is_none() => dir = Some(Path::new(path)),
            _ => return Err(USAGE.into()),
        }
    }
    let root = dir.unwrap_or_else(|| Path::new("."));
    let absolute = std::path::absolute(root).map_err(|e| e.to_string())?;
    let fallback = absolute
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .replace('-', "_");
    project::init(root, name.unwrap_or(&fallback))?;
    project::resolve(&root.join("Vela.toml"), LockMode::Default)?;
    Ok(())
}
