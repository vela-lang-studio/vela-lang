use super::{Command, Path, copy_project, executable, fs, run, success, tools};
use std::os::unix::fs::PermissionsExt;

fn wrapper(dir: &Path, body: &str) {
    let cc = dir.join("host cc");
    fs::write(
        &cc,
        format!("#!/bin/sh\nset -eu\nprintf '%s\\n' \"$*\" >> calls\n{body}\n"),
    )
    .unwrap();
    fs::set_permissions(cc, fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn optimized_builds_verify_then_compile_and_link_the_same_snapshot() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let tool = tools(dir);
    copy_project(Path::new("examples/offline"), &dir.join("demo"));
    let cc = executable(&std::env::var("CC").unwrap_or_else(|_| "cc".into()));
    let solver = executable("z3");
    wrapper(
        dir,
        &format!(
            r#"
test -d "$TMPDIR"
printf '%s\n' 'fn main()->i64 {{return 8;}}' > demo/src/main.xeno
exec "{}" "$@""#,
            cc.display()
        ),
    );
    let host = dir.join("host cc");
    let args = [
        "build",
        "demo",
        "--locked",
        "--offline",
        "--release",
        "--cc",
        host.to_str().unwrap(),
        "--total",
        "--solver",
        solver.to_str().unwrap(),
    ];
    let report = success(run(dir, &tool, &args));
    assert!(String::from_utf8_lossy(&report).contains("total correctness"));
    let binary = dir.join("demo/.xeno/answer");
    assert_eq!(success(run(dir, &binary, &[])), b"42\n");
    let calls = fs::read_to_string(dir.join("calls")).unwrap();
    let calls = calls.lines().collect::<Vec<_>>();
    assert_eq!(calls.len(), 2);
    assert!(calls[0].contains("-O3") && calls[0].contains(" -c "));
    assert!(calls[1].contains("/proc/self/fd/0") && !calls[1].contains(" -c "));
    fs::remove_file(dir.join("calls")).unwrap();
    fs::write(
        dir.join("demo/src/main.xeno"),
        "fn main()->i64 ensures result==0;{return 1;}",
    )
    .unwrap();
    let bad = run(dir, &tool, &args);
    assert!(
        !bad.status.success() && String::from_utf8_lossy(&bad.stdout).contains("counterexample")
    );
    assert!(!dir.join("calls").exists());
    assert_eq!(success(run(dir, &binary, &[])), b"42\n");
    fs::write(dir.join("app.xeno"), "fn main()->i64{return 17;}").unwrap();
    success(run(
        dir,
        &tool,
        &["build", "app.xeno", "--release", "-o", "explicit"],
    ));
    assert_eq!(success(run(dir, &dir.join("explicit"), &[])), b"17\n");
    let minimal = dir.join("stage2");
    assert!(
        !run(
            dir,
            &minimal,
            &["build", "app.xeno", "--release", "-o", "bad"]
        )
        .status
        .success()
    );
    assert!(!dir.join("bad").exists());
}

fn cc(dir: &Path, args: &[&str]) {
    success(
        Command::new(std::env::var_os("CC").unwrap_or_else(|| "cc".into()))
            .current_dir(dir)
            .args(args)
            .output()
            .unwrap(),
    );
}

fn ffi_client(dir: &Path) {
    let source = ["math", "use_host"]
        .map(|file| fs::read_to_string(format!("examples/ffi/{file}.xeno")).unwrap())
        .join("\n");
    fs::write(dir.join("app.xeno"), source).unwrap();
    fs::write(
        dir.join("local.h"),
        "#include <stdint.h>\nint64_t v_add(int64_t,int64_t);\n",
    )
    .unwrap();
    fs::write(
        dir.join("impl, x=1.c"),
        "#include \"local.h\"\nint64_t c_add(int64_t x,int64_t y){return v_add(x,y);}\n",
    )
    .unwrap();
}

#[test]
fn release_imports_need_both_permission_and_an_explicit_implementation_before_cc_runs() {
    let scratch = tempfile::tempdir().unwrap();
    let dir = scratch.path();
    let driver = tools(dir);
    ffi_client(dir);
    wrapper(dir, "exit 1");
    let cc = dir.join("host cc");
    let mut args = vec![
        "build",
        "app.xeno",
        "--release",
        "--cc",
        cc.to_str().unwrap(),
    ];
    for expected in [
        "C imports require --allow-ffi",
        "C imports require an explicit trusted link input",
    ] {
        let result = run(dir, &driver, &args);
        assert!(
            !result.status.success() && String::from_utf8_lossy(&result.stdout).contains(expected),
            "{result:?}"
        );
        assert!(!dir.join("calls").exists());
        assert!(!dir.join(".xeno/app").exists());
        args.push("--allow-ffi");
    }
}

#[test]
fn release_links_callbacks_from_source_object_and_indexed_archive() {
    let scratch = tempfile::tempdir().unwrap();
    let dir = scratch.path();
    let driver = tools(dir);
    ffi_client(dir);
    cc(dir, &["-c", "impl, x=1.c", "-o", "impl.o"]);
    fs::write(
        dir.join("dead.c"),
        "extern void missing(void);void dead(void){missing();}",
    )
    .unwrap();
    cc(dir, &["-c", "dead.c", "-o", "dead.o"]);
    success(
        Command::new("ar")
            .current_dir(dir)
            .args(["rcs", "lib host.a", "impl.o", "dead.o"])
            .output()
            .unwrap(),
    );
    let compiler = executable(&std::env::var("CC").unwrap_or_else(|_| "cc".into()));
    for input in ["impl, x=1.c", "impl.o", "lib host.a"] {
        let args = [
            "build",
            "app.xeno",
            "--release",
            "--allow-ffi",
            "--link",
            input,
            "--cc",
            compiler.to_str().unwrap(),
        ];
        success(run(dir, &driver, &args));
        assert_eq!(success(run(dir, &dir.join(".xeno/app"), &[])), b"42\n");
    }
    fs::write(dir.join("bad.c"), "int c_add(int x, int y){return x+y;}").unwrap();
    let failure = run(
        dir,
        &driver,
        &[
            "build",
            "app.xeno",
            "--release",
            "--allow-ffi",
            "--link",
            "bad.c",
        ],
    );
    assert!(
        !failure.status.success() && String::from_utf8_lossy(&failure.stderr).contains("c_add"),
        "{failure:?}"
    );
    assert_eq!(success(run(dir, &dir.join(".xeno/app"), &[])), b"42\n");
}

#[test]
fn a_moved_optimized_application_still_finds_its_exact_shared_callback() {
    let scratch = tempfile::tempdir().unwrap();
    let dir = scratch.path();
    let driver = tools(dir);
    ffi_client(dir);
    fs::create_dir_all(dir.join("layout/lib, x=1")).unwrap();
    fs::create_dir(dir.join("layout/bin")).unwrap();
    let lib = "layout/lib, x=1/lib host.so.3.4";
    cc(dir, &["-fPIC", "-shared", "impl, x=1.c", "-o", lib]);
    let args = [
        "build",
        "app.xeno",
        "--release",
        "--allow-ffi",
        "--link",
        lib,
        "-o",
        "layout/bin/app",
    ];
    for name in ["libc.so.6", "libgcc_s.so.1"] {
        let shadow = dir.join("layout/lib, x=1").join(name);
        fs::write(&shadow, b"").unwrap();
        assert!(!run(dir, &driver, &args).status.success());
        assert!(!dir.join("layout/bin/app").exists());
        fs::remove_file(shadow).unwrap();
    }
    success(run(dir, &driver, &args));
    fs::rename(dir.join("layout"), dir.join("moved")).unwrap();
    let result = dir.join("moved/bin/app");
    let image = String::from_utf8(success(
        Command::new("readelf")
            .args(["-dW"])
            .arg(&result)
            .output()
            .unwrap(),
    ))
    .unwrap();
    assert!(
        image.contains("$ORIGIN/../lib, x=1")
            && image.contains("[lib host.so.3.4]")
            && !image.contains(dir.to_str().unwrap()),
        "{image}"
    );
    assert_eq!(success(run(dir, &result, &[])), b"42\n");
}

#[test]
fn weak_definitions_keep_their_input_order_across_compiled_and_source_files() {
    let scratch = tempfile::tempdir().unwrap();
    let dir = scratch.path();
    let driver = tools(dir);
    fs::write(
        dir.join("app.xeno"),
        r#"extern "C" fn c_value()->i64;
        fn main()->i64{return c_value();}"#,
    )
    .unwrap();
    for (name, value) in [("first", 42), ("last", 17)] {
        let source = format!("{name}.c");
        fs::write(dir.join(&source),format!("#include <stdint.h>\n__attribute__((weak)) int64_t c_value(void){{return {value};}}\n")).unwrap();
        cc(dir, &["-c", &source]);
    }
    let compiler = executable(&std::env::var("CC").unwrap_or_else(|_| "cc".into()));
    for (first, second) in [
        ("first.o", "last.c"),
        ("first.c", "last.o"),
        ("first.o", "last.o"),
        ("first.c", "last.c"),
    ] {
        success(run(
            dir,
            &driver,
            &[
                "build",
                "app.xeno",
                "--release",
                "--allow-ffi",
                "--cc",
                compiler.to_str().unwrap(),
                "--link",
                first,
                "--link",
                second,
            ],
        ));
        assert_eq!(
            success(run(dir, &dir.join(".xeno/app"), &[])),
            b"42\n",
            "{first}, {second}"
        );
    }
}

#[test]
fn a_new_executable_cannot_shadow_its_own_runtime_library() {
    let scratch = tempfile::tempdir().unwrap();
    let dir = scratch.path();
    let driver = tools(dir);
    ffi_client(dir);
    fs::create_dir(dir.join("lib")).unwrap();
    fs::create_dir(dir.join("bin")).unwrap();
    cc(
        dir,
        &["-fPIC", "-shared", "impl, x=1.c", "-o", "lib/libhost.so"],
    );
    for name in ["libc.so.6", "libgcc_s.so.1"] {
        let invoke = |path: &str| {
            run(
                dir,
                &driver,
                &[
                    "build",
                    "app.xeno",
                    "--release",
                    "--allow-ffi",
                    "--link",
                    "lib/libhost.so",
                    "-o",
                    path,
                ],
            )
        };
        let conflict = format!("bin/../lib/{name}");
        let rejected = invoke(&conflict);
        assert!(
            !rejected.status.success() && !dir.join(&conflict).exists(),
            "{rejected:?}"
        );
        let valid = format!("bin/{name}");
        success(invoke(&valid));
        assert_eq!(success(run(dir, &dir.join(&valid), &[])), b"42\n");
    }
}
