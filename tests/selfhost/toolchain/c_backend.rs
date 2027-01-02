use super::{Command, Path, copy_project, executable, fs, run, success, tools};

fn linked(dir: &Path, sources: &[&str]) -> Vec<u8> {
    let cc = std::env::var_os("CC").unwrap_or_else(|| "cc".into());
    success(
        Command::new(cc)
            .args(["-std=c11", "-O2"])
            .args(sources)
            .args(["-o", "program"])
            .current_dir(dir)
            .output()
            .unwrap(),
    );
    success(run(dir, &dir.join("program"), &[]))
}

#[test]
fn emitted_c_compiles_after_moving_the_tool_away_from_its_sources() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let tool = tools(root);
    let dir = root.join("separate folder");
    fs::create_dir(&dir).unwrap();
    let compiler = dir.join("xeno");
    fs::rename(tool, &compiler).unwrap();
    fs::remove_dir_all(root.join("tools")).unwrap();
    copy_project(Path::new("examples/offline"), &dir.join("demo"));
    let solver = executable("z3");
    let args = [
        "build",
        "demo",
        "--locked",
        "--offline",
        "--total",
        "--solver",
        solver.to_str().unwrap(),
        "--emit",
        "c",
        "-o",
        "app.c",
    ];
    let report = success(run(&dir, &compiler, &args));
    assert!(String::from_utf8_lossy(&report).contains("total correctness"));
    assert_eq!(linked(&dir, &["app.c"]), b"42\n");
    let before = fs::read(dir.join("app.c")).unwrap();
    assert!(!run(&dir, &compiler, &args).status.success());
    assert_eq!(fs::read(dir.join("app.c")).unwrap(), before);
    fs::write(
        dir.join("host.xeno"),
        r#"fn main()->i64 {
        let arg=env::arg(0);
        assert process::write_stderr(&arg);
        return env::count();
    }"#,
    )
    .unwrap();
    success(run(
        &dir,
        &compiler,
        &["build", "host.xeno", "--emit", "c", "-o", "host.c"],
    ));
    fs::write(dir.join("host.xeno"), "fn main()->i64 {return 0;}").unwrap();
    success(
        Command::new(std::env::var_os("CC").unwrap_or_else(|| "cc".into()))
            .args(["-std=c11", "host.c", "-o", "host"])
            .current_dir(&dir)
            .output()
            .unwrap(),
    );
    let result = run(&dir, &dir.join("host"), &["xeno"]);
    assert_eq!(result.stderr, b"xeno");
    assert_eq!(success(result), b"1\n");
}

#[test]
fn a_selected_library_exposes_its_checked_c_abi_with_explicit_permission_for_imports() {
    let scratch = tempfile::tempdir().unwrap();
    let dir = scratch.path();
    let compiler = tools(dir);
    success(run(dir, &compiler, &["init", "--lib", "net"]));
    fs::write(dir.join("net/src/main.xeno"), "fn main()->i64 {return 21;}").unwrap();
    for name in ["buffers", "arrays"] {
        fs::copy(
            format!("examples/ffi/{name}.xeno"),
            dir.join("net/src/lib.xeno"),
        )
        .unwrap();
        fs::copy(format!("examples/ffi/{name}.c"), dir.join("client.c")).unwrap();
        let args = [
            "build", "net", "--locked", "--lib", "--emit", "c", "-o", "net.c",
        ];
        let denied = run(dir, &compiler, &args);
        assert!(!denied.status.success());
        assert!(
            String::from_utf8_lossy(&denied.stdout).contains("--allow-ffi"),
            "{denied:?}"
        );
        assert!(!dir.join("net.c").exists());
        success(run(dir, &compiler, &[&args[..], &["--allow-ffi"]].concat()));
        success(run(
            dir,
            &compiler,
            &[
                "build",
                "net",
                "--lib",
                "--locked",
                "--emit",
                "header",
                "-o",
                &format!("{name}.h"),
            ],
        ));
        assert!(linked(dir, &["net.c", "client.c"]).is_empty());
        fs::remove_file(dir.join("net.c")).unwrap();
    }
    success(run(
        dir,
        &compiler,
        &["build", "net", "--locked", "--emit", "c", "-o", "app.c"],
    ));
    assert_eq!(linked(dir, &["app.c"]), b"21\n");
    fs::remove_file(dir.join("net/src/main.xeno")).unwrap();
    fs::copy("examples/ffi/math.xeno", dir.join("net/src/lib.xeno")).unwrap();
    success(run(
        dir,
        &compiler,
        &["build", "net", "--locked", "--emit", "c", "-o", "exports.c"],
    ));
    fs::write(dir.join("client.c"),"#include <stdint.h>\nint64_t v_add(int64_t,int64_t);int main(void){return v_add(40,2)!=42;}").unwrap();
    assert!(linked(dir, &["exports.c", "client.c"]).is_empty());
}

#[test]
fn c_output_cannot_skip_entry_checks_contracts_or_link_input_validation() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let compiler = tools(dir);
    let solver = executable("z3");
    let source = dir.join("input.xeno");
    let out = dir.join("result.c");
    let base = ["build", "input.xeno", "--emit", "c", "-o", "result.c"];
    for (input, extra) in [
        (r#"pub extern "C" fn f()->i64 {return 42;}"#, &[][..]),
        ("fn main()->i64 {return true;}", &[]),
        (
            "fn main()->i64 ensures result==1; {return 0;}",
            &["--verified", "--solver", solver.to_str().unwrap()],
        ),
        ("fn main(){return;}", &["--allow-ffi", "--link", "extra.o"]),
        ("fn main(){return;}", &["--emit", "wasm"]),
    ] {
        fs::write(&source, input).unwrap();
        let args = [&base[..], extra].concat();
        let failed = run(dir, &compiler, &args);
        assert!(
            !failed.status.success() && !out.exists(),
            "{args:?} {failed:?}"
        );
        let mut seed = Command::new(env!("CARGO_BIN_EXE_xeno"));
        seed.current_dir(dir).args(base);
        if extra.starts_with(&["--verified"]) {
            assert!(String::from_utf8_lossy(&failed.stdout).contains("counterexample"));
            seed.arg("--verified");
        } else {
            seed.args(extra);
        }
        let rejected = seed.output().unwrap();
        assert!(
            !rejected.status.success() && !out.exists(),
            "{args:?} {rejected:?}"
        );
    }
    fs::copy("examples/ffi/use_host.xeno", &source).unwrap();
    fs::copy("examples/ffi/host.c", dir.join("host.c")).unwrap();
    assert!(!run(dir, &compiler, &base).status.success() && !out.exists());
    success(run(dir, &compiler, &[&base[..], &["--allow-ffi"]].concat()));
    assert_eq!(linked(dir, &["result.c", "host.c"]), b"42\n");
}
