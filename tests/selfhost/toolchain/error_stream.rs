use super::{Command, Path, fs, run, success, tools};

#[test]
fn the_error_stream_requires_a_single_integer_and_returns_a_boolean() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let compiler = tools(dir);
    let program = "fn main() -> i64 { if io::write_err(65) { return 42; } return 1; }";
    let path = dir.join("stream.xeno");
    for tool in [Path::new(env!("CARGO_BIN_EXE_xeno")), &compiler] {
        fs::write(&path, program).unwrap();
        success(run(dir, tool, &["check", "stream.xeno"]));
        for bad in ["", "65, 66", "true", "u8(65)"] {
            fs::write(&path, program.replace("65", bad)).unwrap();
            let rejected = run(dir, tool, &["check", "stream.xeno"]);
            assert_eq!(rejected.status.code(), Some(1), "{bad:?} {rejected:?}");
        }
    }
}

#[test]
fn diagnostic_output_cannot_receive_a_proof_or_enter_a_pure_context() {
    let work = tempfile::tempdir().unwrap();
    let dir = work.path();
    let compiler = tools(dir);
    for tool in [Path::new(env!("CARGO_BIN_EXE_xeno")), &compiler] {
        for (source, args, reason) in [
            (
                "fn main()->i64 ensures io::write_err(65); { return 42; }",
                &["check", "guest.xeno"][..],
                "calls are not allowed in contracts",
            ),
            (
                "fn main()->i64 ensures result == 42; { if io::write_err(65){ return 42; } return 0; }",
                &["verify", "guest.xeno", "--emit-smt", "proof.smt2"],
                "in verification",
            ),
            (
                "pub extern \"C\" fn send(x:i64)->i64{if io::write_err(x){return 1;}return 0;}",
                &[
                    "build",
                    "guest.xeno",
                    "--emit",
                    "freestanding",
                    "-o",
                    "guest.o",
                ],
                "cannot use host IO",
            ),
        ] {
            fs::write(dir.join("guest.xeno"), source).unwrap();
            let rejected = run(dir, tool, args);
            assert!(!rejected.status.success(), "{rejected:?}");
            assert!(
                [&rejected.stdout, &rejected.stderr]
                    .iter()
                    .any(|s| String::from_utf8_lossy(s).contains(reason)),
                "{rejected:?}"
            );
            assert!(!dir.join("guest.o").exists() && !dir.join("proof.smt2").exists());
        }
    }
}

fn check_stream(compiler: &Path, dir: &Path) {
    let source = "fn byte(n:i64)->i64 {
        if n == 1 {return -1;}
        if n == 2 {return 256;}
        if n == 3 {return -9223372036854775808;}
        if n == 4 {return 9223372036854775807;}
        return 0;
    }
    fn main() -> i64 {
        let n = io::read();
        let zero = io::write_err(byte(n));
        let high = io::write_err(255);
        let line = io::write_err(10);
        io::write(65);
        if zero && high && line {return 42;}
        assert !zero && !high && !line;
        return 0;
    }";
    fs::write(dir.join("mixed.xeno"), source).unwrap();
    for mode in ["run", "native", "optimized", "jit"] {
        let mut runner = Command::new(compiler);
        if mode == "run" || mode == "jit" {
            runner.args(["run", "mixed.xeno"]);
            if mode == "jit" {
                runner.arg("--jit");
            }
        } else {
            let mut build = Command::new(compiler);
            build
                .current_dir(dir)
                .args(["build", "mixed.xeno", "-o", mode]);
            if mode == "optimized" {
                build.arg("--release");
            }
            success(build.output().unwrap());
            runner = Command::new(dir.join(mode));
        }
        runner.current_dir(dir);
        for case in 0..=5 {
            let input = dir.join("input");
            fs::write(&input, [case]).unwrap();
            runner.stdin(fs::File::open(&input).unwrap());
            if case == 5 {
                runner.stderr(
                    fs::OpenOptions::new()
                        .write(true)
                        .open("/dev/full")
                        .unwrap(),
                );
            }
            let result = runner.output().unwrap();
            match case {
                0 => {
                    assert_eq!(result.stderr, [0, 255, 10], "{mode}: {result:?}");
                    assert_eq!(success(result), b"A42\n", "{mode}");
                }
                5 => assert_eq!(success(result), b"A0\n", "{mode}"),
                _ => {
                    assert!(!result.status.success(), "{mode}: {result:?}");
                    let message = format!(
                        "{}{}",
                        String::from_utf8_lossy(&result.stdout),
                        String::from_utf8_lossy(&result.stderr)
                    );
                    assert!(message.contains("byte out of range"), "{mode}: {result:?}");
                    let pos = source.find("io::write_err").unwrap();
                    assert!(
                        message.contains(&format!("byte {pos}"))
                            || message.contains("mixed.xeno:10:20"),
                        "{mode}: {message:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn the_seed_keeps_binary_errors_out_of_the_program_result() {
    let work = tempfile::tempdir().unwrap();
    check_stream(Path::new(env!("CARGO_BIN_EXE_xeno")), work.path());
}

#[test]
fn the_rebuilt_tool_keeps_binary_errors_out_of_the_program_result() {
    let work = tempfile::tempdir().unwrap();
    let compiler = tools(work.path());
    check_stream(&compiler, work.path());
}
