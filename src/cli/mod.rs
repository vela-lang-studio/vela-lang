mod build;
mod evidence;
mod input;
mod link;
mod output;
mod test;
use input::Input;
use std::{io, io::Write, path::Path};
use xeno::project::{Entry, LockMode};

const USAGE: &str = "usage: xeno init [dir] [--name NAME] [--lib]
       xeno add NAME --path DIR [--version REQ] [--project PATH] [--offline]
       xeno add (NAME@REQ | NAME --version REQ) [--project PATH] [--offline]
       xeno remove NAME [--project PATH] [--offline]
       xeno <lock|update|tree> [project]
       xeno check [input] [--lib]
       xeno build [input] [--lib] [--verified] [--total] [--release | --emit wasm|obj|shared|static|freestanding|c|header] [-o FILE] [--allow-ffi --link PATH ...]
       xeno build FILE --emit certified-obj [-o OBJ] [--proof PROOF] [--emit-lean LEAN]
       xeno link --emit exe|shared -o FILE INPUT...
       xeno link --emit static -o FILE OBJECT...
       xeno run [input] [--jit] [-- ARG ...]
       xeno test [project] [--jit | --native] [--verified] [--total] [--locked] [--offline]
       xeno verify [input] [--lib] [--total] [--emit-smt FILE]
       xeno verify FILE --object OBJ [--proof PROOF]
       xeno --version
input: file.xeno, project directory, or Xeno.toml (default: current directory)
projects: --locked requires an up-to-date lock file, --offline is always in effect";

fn value<'a>(flag: &str, flags: &mut impl Iterator<Item = &'a str>) -> Result<&'a str, String> {
    flags
        .next()
        .filter(|s| !s.is_empty() && !s.starts_with('-'))
        .ok_or_else(|| format!("missing value for {flag}"))
}

pub fn execute(args: &[String]) -> Result<(), String> {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
        return writeln!(io::stdout().lock(), "{USAGE}").map_err(|err| err.to_string());
    }
    let command = args[0].as_str();
    match command {
        "--version" | "-V" if args.len() == 1 => {
            return writeln!(io::stdout().lock(), "xeno {}", env!("CARGO_PKG_VERSION"))
                .map_err(|err| err.to_string());
        }
        "link" => return link::run(&args[1..]),
        "init" => return input::init(&args[1..]),
        "add" | "remove" => return input::dependency(command, &args[1..]),
        "build" | "check" | "run" | "test" | "verify" | "lock" | "update" | "tree" => {}
        _ => return Err(USAGE.into()),
    }
    let (mut path, mut smt) = (None, None);
    let mut object = None;
    let mut total = false;
    let mut evidence = evidence::Evidence::default();
    let mut build = build::Options::default();
    let mut tests = test::Options::default();
    let mut jit = false;
    let mut entry = Entry::Auto;
    let mut mode = if command == "update" {
        LockMode::Update
    } else {
        LockMode::Default
    };
    let mut program_args = Vec::new();
    let mut flags = args[1..].iter().map(String::as_str);
    while let Some(flag) = flags.next() {
        match flag {
            "--" if command == "run" => {
                program_args.extend(flags.map(str::as_bytes));
                break;
            }
            "--locked" if mode == LockMode::Default => mode = LockMode::Locked,
            "--offline" => (),
            "--lib" if entry == Entry::Auto && matches!(command, "check" | "build" | "verify") => {
                entry = Entry::Library;
            }
            option if command == "build" && option.starts_with('-') => {
                build.option(option, &mut flags)?
            }
            option if command == "test" && option.starts_with('-') => tests.option(option)?,
            "--jit" if command == "run" && !jit => jit = true,
            "--total" if command == "verify" && !total => total = true,
            "--proof" if command == "verify" => evidence.option(flag, &mut flags)?,
            "--object" if command == "verify" && object.is_none() => {
                object = Some(value(flag, &mut flags)?)
            }
            "--emit-smt" if command == "verify" && smt.is_none() => {
                smt = Some(value(flag, &mut flags)?)
            }
            file if !file.starts_with('-') && path.is_none() => path = Some(file),
            _ => return Err(format!("unexpected argument '{flag}'\n{USAGE}")),
        }
    }
    let path = path.unwrap_or(".");
    if command == "test" {
        let manifest = input::manifest(Path::new(path))
            .ok_or("test requires a project directory or Xeno.toml")?;
        return tests.run(&Entry::PreferLibrary.resolve(&manifest, mode)?);
    }
    build.validate(path)?;
    evidence.validate(object.is_some(), path)?;
    if object.is_some() && (smt.is_some() || total) {
        return Err("--object cannot be combined with --emit-smt or --total".into());
    }
    let input = Input::open(path, mode, entry)?;
    if matches!(command, "lock" | "tree" | "update") {
        let Input::Project(p) = &input else {
            return Err("expected a project directory or Xeno.toml".into());
        };
        if command == "tree" {
            for package in p.packages() {
                let deps = if package.dependencies.is_empty() {
                    String::new()
                } else {
                    format!(" -> {}", package.dependencies.join(", "))
                };
                writeln!(
                    io::stdout().lock(),
                    "{} {}{deps}",
                    package.name,
                    package.version
                )
                .map_err(|err| err.to_string())?;
            }
        }
        return Ok(());
    }
    if command == "build" {
        return build.run(&input);
    }
    if let Some(file) = object {
        return evidence.verify(&input, file);
    }
    if command == "run" {
        input.require_application()?;
    }
    let report = |err| input.render(err);
    let program = input.compile()?;
    if command == "verify" {
        let (proof, summary) = verify_ir(&input, &program, total)?;
        if let Some(path) = smt {
            let path = Path::new(path);
            output::destination(&input, path)?;
            output::new_evidence(path, proof.smt2.as_bytes())?;
        }
        writeln!(io::stdout().lock(), "{summary}").map_err(|err| err.to_string())?;
    } else if command == "run" {
        run(
            &program,
            jit,
            &mut io::stdin().lock(),
            &program_args,
            report,
        )?;
    }
    Ok(())
}

fn run(
    program: &xeno::Program,
    jit: bool,
    input: &mut dyn io::Read,
    args: &[&[u8]],
    report: impl FnOnce(xeno::Diagnostic) -> String,
) -> Result<(), String> {
    let mut output = io::stdout().lock();
    if jit {
        if !args.is_empty() {
            return Err("JIT does not support program arguments".into());
        }
        program.run_jit(input, &mut output).map_err(report)?;
    } else {
        program
            .run_with_args(input, &mut output, args)
            .map_err(report)?;
    }
    output.flush().map_err(|err| err.to_string())
}

fn verify_ir(
    input: &Input<'_>,
    program: &xeno::Program,
    total: bool,
) -> Result<(xeno::Verification, String), String> {
    let (proof, mut summary) = verify_program(program, total).map_err(|err| input.render(err))?;
    if let Input::Project(p) = input {
        summary.push_str(&format!(" from {}", p.app().path.display()));
    }
    Ok((proof, summary))
}

fn verify_program(
    program: &xeno::Program,
    total: bool,
) -> Result<(xeno::Verification, String), xeno::Diagnostic> {
    let (proof, scope) = if total {
        (program.verify_total()?, "total")
    } else {
        (program.verify()?, "partial")
    };
    let summary = format!(
        "verified {}, {} queries ({scope} correctness)",
        proof.scope(),
        proof.obligations
    );
    Ok((proof, summary))
}
