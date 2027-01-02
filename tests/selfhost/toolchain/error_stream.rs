use super::{fs, run, success, tools};

#[test]
fn the_error_stream_requires_a_single_integer_and_returns_a_boolean() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let compiler = tools(dir);
    let program = "fn main() -> i64 { if io::write_err(65) { return 42; } return 1; }";
    let path = dir.join("stream.xeno");
    fs::write(&path, program).unwrap();
    success(run(dir, &compiler, &["check", "stream.xeno"]));
    for bad in ["", "65, 66", "true", "u8(65)"] {
        fs::write(&path, program.replace("65", bad)).unwrap();
        let rejected = run(dir, &compiler, &["check", "stream.xeno"]);
        assert_eq!(rejected.status.code(), Some(1), "{bad:?} {rejected:?}");
    }
}

fn check_stream(compiler: &std::path::Path, dir: &std::path::Path, application: &[&str]) {
    use std::process::Command;
    let source = "fn main() -> i64 {
        io::write(65);
        assert io::write_err(0);
        assert io::write_err(255);
        assert io::write_err(10);
        return 42;
    }";
    fs::write(dir.join("mixed.xeno"), source).unwrap();
    let execute = |tool: &std::path::Path, args: &[&str]| {
        Command::new(tool)
            .current_dir(dir)
            .args(args)
            .env_remove("XENO_CACHE_DIR")
            .output()
            .unwrap()
    };
    for &mode in application {
        let result = match mode {
            "run" => execute(compiler, &["run", "mixed.xeno"]),
            "jit" => execute(compiler, &["run", "mixed.xeno", "--jit"]),
            _ => {
                let mut args = vec!["build", "mixed.xeno", "-o", mode];
                if mode == "optimized" {
                    args.push("--release");
                }
                success(execute(compiler, &args));
                execute(&dir.join(mode), &[])
            }
        };
        assert_eq!(result.status.code(), Some(0), "{mode}: {result:?}");
        assert_eq!(result.stdout, b"A42\n", "{mode}");
        assert_eq!(result.stderr, [0, 255, 10], "{mode}");
    }
}

#[test]
fn the_seed_keeps_binary_errors_out_of_the_program_result() {
    let work = tempfile::tempdir().unwrap();
    check_stream(
        std::path::Path::new(env!("CARGO_BIN_EXE_xeno")),
        work.path(),
        &["run", "native", "optimized", "jit"],
    );
}

#[test]
fn the_rebuilt_tool_keeps_binary_errors_out_of_the_program_result() {
    let work = tempfile::tempdir().unwrap();
    let compiler = tools(work.path());
    check_stream(
        &compiler,
        work.path(),
        &["run", "native", "optimized", "jit"],
    );
}
