use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn vela(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vela"))
        .args(args)
        .current_dir(dir)
        .env("VELA_CACHE_DIR", dir.join(".test-cache"))
        .output()
        .unwrap()
}

fn ok(dir: &Path, args: &[&str]) -> Output {
    let result = vela(dir, args);
    assert!(result.status.success(), "{args:?}: {result:?}");
    result
}

#[test]
fn init_creates_a_locked_project_without_overwriting_existing_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    ok(root, &["init", "test-app"]);
    let project = root.join("test-app");
    let name = fs::read_to_string(project.join("Vela.toml")).unwrap();
    assert!(name.contains("name = \"test_app\""), "{name}");
    assert!(project.join("Vela.lock").is_file());
    let entry = project.join("src/main.vela");
    assert!(fs::read_to_string(&entry).unwrap().contains("return 42;"));
    fs::write(&entry, "preserve").unwrap();
    assert!(!vela(root, &["init", "test-app"]).status.success());
    assert_eq!(fs::read_to_string(entry).unwrap(), "preserve");
    ok(root, &["init", "--name", "custom", "folder"]);
    assert!(
        fs::read_to_string(root.join("folder/Vela.toml"))
            .unwrap()
            .contains("name = \"custom\"")
    );
}
#[test]
fn commands_resolve_a_project_from_the_current_directory_directory_or_manifest() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    ok(root, &["init", "demo"]);
    let project = root.join("demo");
    ok(root, &["check", "demo", "--locked"]);
    assert_eq!(ok(&project, &["run"]).stdout, b"42\n");
    ok(
        root,
        &[
            "verify",
            "--locked",
            "demo/Vela.toml",
            "--emit-smt",
            "demo.smt2",
        ],
    );
    assert!(root.join("demo.smt2").is_file());
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"));
    assert_eq!(
        ok(repo, &["run", "examples/offline", "--offline", "--locked"]).stdout,
        b"42\n"
    );
    fs::write(project.join("src/main.vela"), "fn main(){ return }").unwrap();
    let out = vela(&project, &["check", "--locked"]);
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("src/main.vela:1:"),
        "{out:?}"
    );
    assert!(
        !vela(&project, &["check", "src/main.vela", "--locked"])
            .status
            .success()
    );
}

#[test]
fn lock_tree_and_update_manage_a_real_offline_graph() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    ok(root, &["init", "demo"]);
    let app = root.join("demo");
    let manifest = app.join("Vela.toml");
    let mut text = fs::read_to_string(&manifest).unwrap();
    text.push_str("bits = '^1.0'\n");
    fs::write(manifest, text).unwrap();
    let add = |v: &str| {
        let vendor = app.join("vendor/bits").join(v);
        fs::create_dir_all(vendor.join("src")).unwrap();
        fs::write(
            vendor.join("Vela.toml"),
            format!("[package]\nname='bits'\nversion='{v}'\n"),
        )
        .unwrap();
        fs::write(
            vendor.join("src/lib.vela"),
            "pub fn answer()->i64 { return 42; }",
        )
        .unwrap();
    };
    add("1.0.0");
    assert!(!vela(&app, &["tree", "--locked"]).status.success());
    ok(&app, &["lock"]);
    add("1.1.0");
    let tree = || String::from_utf8(ok(&app, &["tree", "--locked"]).stdout).unwrap();
    assert_eq!(tree(), "bits 1.0.0\ndemo 0.1.0 -> bits\n");
    ok(&app, &["update", "--offline"]);
    assert_eq!(tree(), "bits 1.1.0\ndemo 0.1.0 -> bits\n");
    assert!(!vela(&app, &["update", "--locked"]).status.success());
    assert!(!vela(&app, &["lock", "src/main.vela"]).status.success());
}

#[test]
fn jit_runs_project_code_and_never_silently_falls_back() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"));
    let args = ["run", "--jit", "--locked", "examples/offline"];
    assert_eq!(ok(repo, &args).stdout, b"42\n");
    let out = Command::new(env!("CARGO_BIN_EXE_vela"))
        .current_dir(repo)
        .env("PATH", "")
        .args(args)
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.starts_with("error: Node.js Wasm JIT"), "{err}");
    assert!(!err.contains("units/1.2.0"));
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn build_writes_a_runnable_program_and_preserves_inputs_on_failure() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let src = dir.join("answer.vela");
    let file = dir.join("answer");
    let run = || Command::new(&file).output().unwrap().stdout;
    let source = "fn main()->i64 { return 42; }";
    fs::write(&src, source).unwrap();
    ok(dir, &["build", "answer.vela", "-o", "answer"]);
    assert_eq!(run(), b"42\n");
    assert!(
        !vela(dir, &["build", "answer.vela", "-o", "./answer.vela"])
            .status
            .success()
    );
    assert_eq!(fs::read_to_string(&src).unwrap(), source);
    let other = dir.join("also.vela");
    fs::write(&other, "preserve").unwrap();
    std::os::unix::fs::symlink(&other, dir.join("symlink")).unwrap();
    for output in ["also.vela", "symlink", "Vela.toml", "Vela.lock"] {
        assert!(
            !vela(dir, &["build", "answer.vela", "-o", output])
                .status
                .success(),
            "{output}"
        );
    }
    assert_eq!(fs::read_to_string(&other).unwrap(), "preserve");
    fs::write(&src, "fn main()->i64 { return 99; }").unwrap();
    ok(dir, &["build", "answer.vela", "-o", "answer"]);
    assert_eq!(run(), b"99\n");
    fs::write(&src, "not a program").unwrap();
    assert!(
        !vela(dir, &["build", "answer.vela", "-o", "answer"])
            .status
            .success()
    );
    assert_eq!(run(), b"99\n");
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn project_build_reuses_real_machine_code_until_a_dependency_changes() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    ok(dir, &["init", "demo"]);
    let root = dir.join("demo");
    let lib = root.join("scale");
    fs::create_dir_all(lib.join("src")).unwrap();
    fs::write(
        lib.join("Vela.toml"),
        "[package]\nname='scale'\nversion='1.0.0'",
    )
    .unwrap();
    fs::write(
        root.join("Vela.toml"),
        "[package]\nname='demo'\nversion='1.0.0'\n[dependencies]\nscale={path='scale'}",
    )
    .unwrap();
    fs::write(
        root.join("src/main.vela"),
        "fn main()->i64{return scale::answer();}",
    )
    .unwrap();
    let edit = |n| {
        fs::write(
            lib.join("src/lib.vela"),
            format!("pub fn answer()->i64{{return {n};}}"),
        )
        .unwrap()
    };
    let build = |status: &str, expected: &[u8]| {
        let out = ok(dir, &["build", "demo"]);
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(status),
            "{out:?}"
        );
        let output = Command::new(root.join(".vela/demo")).output().unwrap();
        assert_eq!(output.stdout, expected);
    };
    edit(42);
    build("built ", b"42\n");
    fs::remove_file(root.join(".vela/demo")).unwrap();
    build("cached ", b"42\n");
    edit(43);
    build("built ", b"43\n");
    edit(42);
    build("cached ", b"42\n");
}

#[test]
fn wasm_builds_and_runs_in_an_independent_process_for_files_and_projects() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    ok(dir, &["init", "demo"]);
    let run = |path: &str| {
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/wasm.cjs");
        let bytes = fs::read(dir.join(path)).unwrap();
        assert!(bytes.starts_with(b"\0asm"));
        let out = Command::new("node")
            .arg(script)
            .arg(dir.join(path))
            .output()
            .unwrap();
        assert_eq!(out.stdout, b"42\n");
    };
    ok(
        dir,
        &[
            "build",
            "demo/src/main.vela",
            "--target",
            "wasm",
            "-o",
            "answer.wasm",
        ],
    );
    run("answer.wasm");
    for status in ["built", "cached"] {
        let out = ok(dir, &["build", "--emit", "wasm", "demo", "--locked"]);
        assert!(
            String::from_utf8_lossy(&out.stderr).starts_with(status),
            "{out:?}"
        );
        run("demo/.vela/demo.wasm");
    }
    assert!(
        !vela(
            dir,
            &["build", "--emit", "wasm", "demo", "--target", "wasm"]
        )
        .status
        .success()
    );
}

#[test]
fn release_builds_and_c_linkage_require_explicit_trust() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    for (file, data) in [
        ("app.vela", include_str!("../examples/ffi/use_host.vela")),
        ("host.c", include_str!("../examples/ffi/host.c")),
        ("demo.vela", include_str!("../examples/count.vela")),
    ] {
        fs::write(dir.join(file), data).unwrap();
    }
    let answer = || Command::new(dir.join("app")).output().unwrap().stdout;
    ok(dir, &["build", "demo.vela", "--release", "-o", "app"]);
    assert_eq!(answer(), b"42\n");
    let args = [
        "build",
        "app.vela",
        "--release",
        "-o",
        "app",
        "--link",
        "host.c",
    ];
    let err = vela(dir, &args);
    assert!(!err.status.success());
    assert!(String::from_utf8_lossy(&err.stderr).contains("--allow-ffi"));
    let mut trusted = args.to_vec();
    trusted.push("--allow-ffi");
    ok(dir, &trusted);
    assert_eq!(answer(), b"42\n");
    let mut invalid = trusted.clone();
    invalid[4] = "host.c";
    assert!(!vela(dir, &invalid).status.success());
    assert!(
        fs::read_to_string(dir.join("host.c"))
            .unwrap()
            .contains("c_add")
    );
    fs::write(dir.join("host.c"), "int c_add(void) {return 7;}").unwrap();
    assert!(!vela(dir, &trusted).status.success());
    assert_eq!(answer(), b"42\n");
    assert!(
        !vela(dir, &["build", "app.vela", "--emit", "wasm", "--release"])
            .status
            .success()
    );
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn c_callers_and_independent_entries_link_the_emitted_objects() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(
        dir.join("add.vela"),
        include_str!("../examples/ffi/math.vela"),
    )
    .unwrap();
    fs::write(
        dir.join("caller.c"),
        include_str!("../examples/ffi/caller.c"),
    )
    .unwrap();
    fs::write(
        dir.join("entry.s"),
        include_str!("../examples/ffi/entry_x86_64_linux.s"),
    )
    .unwrap();
    fs::write(
        dir.join("demo.vela"),
        include_str!("../examples/count.vela"),
    )
    .unwrap();
    for (mode, name) in [
        ("header", "vela_math.h"),
        ("obj", "add.o"),
        ("freestanding", "bare.o"),
    ] {
        ok(dir, &["build", "add.vela", "--emit", mode, "-o", name]);
    }
    ok(dir, &["build", "demo.vela", "--emit", "c", "-o", "demo.c"]);
    for (args, exe) in [
        (vec!["caller.c", "add.o", "-o", "call"], "call"),
        (
            vec!["-nostdlib", "-static", "entry.s", "bare.o", "-o", "bare"],
            "bare",
        ),
        (vec!["demo.c", "-o", "demo"], "demo"),
    ] {
        let linked = Command::new("cc")
            .current_dir(dir)
            .args(args)
            .output()
            .unwrap();
        assert!(linked.status.success(), "{linked:?}");
        let out = Command::new(dir.join(exe)).output().unwrap();
        assert!(out.status.success(), "{out:?}");
        if exe != "bare" {
            assert_eq!(out.stdout, b"42\n");
        }
    }
    let nm = Command::new("nm")
        .arg("-u")
        .arg(dir.join("bare.o"))
        .output()
        .unwrap();
    assert!(nm.status.success() && nm.stdout.is_empty());
}

#[test]
fn verified_builds_discharge_ir_obligations_even_on_cache_hits() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    ok(dir, &["init", "demo"]);
    let args = ["build", "--verified", "--emit", "wasm", "demo", "--locked"];
    let out = ok(dir, &args);
    assert!(String::from_utf8_lossy(&out.stderr).contains("verified scalar IR"));
    let artifact = dir.join("demo/.vela/demo.wasm");
    let previous = fs::read(&artifact).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_vela"))
        .current_dir(dir)
        .env("VELA_CACHE_DIR", dir.join(".test-cache"))
        .env("PATH", "")
        .args(args)
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr).starts_with("error: cannot run z3"),
        "{out:?}"
    );
    fs::write(
        dir.join("demo/src/main.vela"),
        "fn main()->i64 ensures result == 43; { return 42; }",
    )
    .unwrap();
    let out = vela(dir, &args);
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("counterexample"),
        "{out:?}"
    );
    assert_eq!(fs::read(&artifact).unwrap(), previous);
}

#[test]
fn a_missing_smt_output_path_cannot_consume_a_lock_option() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    ok(dir, &["init", "demo"]);
    let lock = dir.join("demo/Vela.lock");
    fs::remove_file(&lock).unwrap();
    let out = vela(dir, &["verify", "demo", "--emit-smt", "--locked"]);
    assert!(!out.status.success(), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("--emit-smt"));
    assert!(!lock.exists());
    assert!(!dir.join("--locked").exists());
}

#[test]
fn invalid_link_modes_fail_before_creating_project_files() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    ok(dir, &["init", "demo"]);
    let lock = dir.join("demo/Vela.lock");
    fs::remove_file(&lock).unwrap();
    for args in [
        &["build", "demo", "--link", "host.c"][..],
        &["build", "demo", "--release", "--link", "host.c"],
        &[
            "build",
            "demo",
            "--release",
            "--allow-ffi",
            "--link",
            "host.c",
            "--verified",
        ],
    ] {
        let out = vela(dir, args);
        assert!(!out.status.success(), "{out:?}");
        assert!(!lock.exists(), "{args:?}");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn reporting_errors_do_not_panic_or_invalidate_published_output() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    ok(dir, &["init", "demo"]);
    for (args, stdout, code) in [
        (&["tree", "demo"][..], true, 1),
        (&["verify", "demo"], true, 1),
        (&["--help"], true, 1),
        (&["check", "absent.vela"], false, 1),
        (&["build", "demo", "--verified", "--emit", "wasm"], false, 0),
    ] {
        let full = fs::OpenOptions::new()
            .write(true)
            .open("/dev/full")
            .unwrap();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_vela"));
        cmd.current_dir(dir)
            .env("VELA_CACHE_DIR", dir.join(".test-cache"))
            .args(args);
        if stdout {
            cmd.stdout(full);
        } else {
            cmd.stderr(full);
        }
        let out = cmd.output().unwrap();
        assert_eq!(out.status.code(), Some(code), "{args:?} {out:?}");
    }
    assert!(dir.join("demo/.vela/demo.wasm").is_file());
}

#[test]
#[cfg(target_os = "linux")]
fn freestanding_publication_rejects_host_references_introduced_by_the_toolchain() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::write(
        root.join("math.vela"),
        include_str!("../examples/ffi/math.vela"),
    )
    .unwrap();
    fs::write(
        root.join("host.h"),
        "extern void host_trace(void); void trace(void) { host_trace(); }",
    )
    .unwrap();
    let cc = root.join("trace-cc");
    fs::write(&cc, "#!/bin/sh\nexec cc -include host.h \"$@\"\n").unwrap();
    fs::set_permissions(&cc, fs::Permissions::from_mode(0o700)).unwrap();
    let out = root.join("bare.o");
    fs::write(&out, b"existing output").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_vela"))
        .current_dir(root)
        .env("CC", cc)
        .args([
            "build",
            "math.vela",
            "--emit",
            "freestanding",
            "-o",
            "bare.o",
        ])
        .output()
        .unwrap();
    let err = String::from_utf8(result.stderr).unwrap();
    assert!(
        !result.status.success() && err.contains("host_trace"),
        "{err}"
    );
    assert_eq!(fs::read(out).unwrap(), b"existing output");
}
