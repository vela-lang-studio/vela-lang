#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn success(out: Output) -> Vec<u8> {
    assert!(
        out.status.success(),
        "status {:?}, output {} / {}",
        out.status,
        String::from_utf8_lossy(&out.stdout[..out.stdout.len().min(512)]),
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

fn run(cwd: &Path, exe: &Path, args: &[&str]) -> Output {
    // Clearing HOME still allows the seed to discover the user's home directory.
    let cache = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    Command::new(exe)
        .args(args)
        .current_dir(cwd)
        .env_clear()
        .env("PATH", "/nonexistent")
        .env("TMPDIR", std::env::temp_dir())
        .env("XDG_CACHE_HOME", cache.path())
        .env("LEAN_NUM_THREADS", "1")
        .output()
        .unwrap()
}

#[test]
fn isolated_tools_get_a_private_cache_home_that_is_removed_after_the_command() {
    use std::{ffi::OsString, os::unix::ffi::OsStringExt};
    let temp = tempfile::tempdir().unwrap();
    let bytes = success(run(
        temp.path(),
        Path::new("/bin/sh"),
        &[
            "-c",
            r#"test -d "$XDG_CACHE_HOME" && printf %s "$XDG_CACHE_HOME""#,
        ],
    ));
    let cache = PathBuf::from(OsString::from_vec(bytes));
    assert!(cache.starts_with(env!("CARGO_TARGET_TMPDIR")));
    assert!(!cache.exists());
}

fn compile_driver(dir: &Path) -> PathBuf {
    let compiler = success(
        Command::new("scripts/bootstrap-native-source.py")
            .arg("--driver")
            .output()
            .unwrap(),
    );
    fs::write(dir.join("compiler.xeno"), compiler).unwrap();
    let seed = env!("CARGO_BIN_EXE_xeno");
    success(
        Command::new(seed)
            .args(["build", "compiler.xeno", "-o", "stage1"])
            .current_dir(dir)
            .output()
            .unwrap(),
    );
    success(run(
        dir,
        &dir.join("stage1"),
        &["build", "compiler.xeno", "-o", "stage2"],
    ));
    let driver = dir.join("stage2");
    fs::remove_file(dir.join("stage1")).unwrap();
    success(run(
        dir,
        &driver,
        &["build", "compiler.xeno", "-o", "stage3"],
    ));
    assert!(fs::read(&driver).unwrap() == fs::read(dir.join("stage3")).unwrap());
    driver
}

fn copy_compiler_resources(dir: &Path) {
    let models = include_str!("../bootstrap/models");
    let headers = include_str!("../bootstrap/headers");
    let resources = models
        .lines()
        .chain(headers.lines())
        .map(|row| row.split_whitespace().nth(2).unwrap());
    for name in resources.chain(["src/backends/x86_64/runtime.S"]) {
        let target = dir.join(name);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::copy(name, target).unwrap();
    }
}

fn copy_project(src: &Path, dst: &Path) {
    fs::create_dir(dst).unwrap();
    for item in fs::read_dir(src).unwrap() {
        let item = item.unwrap();
        let from = item.path();
        let to = dst.join(item.file_name());
        if item.file_type().unwrap().is_file() {
            fs::copy(from, to).unwrap();
        } else if !item.file_name().as_encoded_bytes().starts_with(b".") {
            copy_project(&from, &to);
        }
    }
}

#[test]
fn an_independent_driver_rebuilds_itself_and_a_locked_offline_project() {
    let scratch = tempfile::tempdir().unwrap();
    let dir = scratch.path();
    let driver = compile_driver(dir);
    let root = dir.join("application with space");
    copy_project(Path::new("examples/offline"), &root);
    let lock = fs::read(root.join("Xeno.lock")).unwrap();
    success(run(&root, &driver, &["check", "--locked", "--offline"]));
    success(run(
        &root,
        &driver,
        &["build", "Xeno.toml", "--locked", "--offline", "-o", "demo"],
    ));
    assert_eq!(success(run(&root, &root.join("demo"), &[])), b"42\n");
    success(run(
        dir,
        &driver,
        &["build", "application with space", "-o", "out"],
    ));
    assert!(fs::read(dir.join("out")).unwrap() == fs::read(root.join("demo")).unwrap());
    let user = dir.join("small.xeno");
    fs::write(&user, "fn main()->i64 { return 42; }").unwrap();
    success(run(dir, &driver, &["build", "small.xeno", "-o", "answer"]));
    assert_eq!(success(run(dir, &dir.join("answer"), &[])), b"42\n");
    let binary = fs::read(dir.join("answer")).unwrap();
    for (args, why) in [
        (&["build", "small.xeno", "-o", "answer"][..], "create"),
        (
            &["build", "small.xeno", "-o", "protected.xeno"][..],
            "protect",
        ),
        (&["build", "small.xeno", "-o", "Vela.lock"][..], "protect"),
        (&["build", "small.xeno", "-o", "Xeno.toml"][..], "protect"),
        (&["build", "missing.xeno", "-o", "failed"][..], "read"),
        (
            &["build", "--verified", "small.xeno", "-o", "failed"][..],
            "option",
        ),
        (
            &["build", "--emit", "unknown", "-o", "failed"][..],
            "option",
        ),
    ] {
        let result = run(dir, &driver, args);
        assert!(!result.status.success(), "{args:?}");
        assert!(
            String::from_utf8_lossy(&result.stdout).contains(why),
            "{args:?} {result:?}"
        );
    }
    assert_eq!(binary, fs::read(dir.join("answer")).unwrap());
    fs::write(&user, "fn main()->i64 {42}").unwrap();
    assert!(
        !run(dir, &driver, &["build", "small.xeno", "-o", "failed"])
            .status
            .success()
    );
    assert!(!dir.join("failed").exists());
    let source = root.join("vendor/units/1.2.0/src/lib.xeno");
    fs::write(source, "pub fn changed()->i64 {return 43;}").unwrap();
    let failed = run(&root, &driver, &["build", ".", "-o", "invalid"]);
    assert_eq!(failed.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&failed.stdout).contains("vendor checksum mismatch"),
        "{failed:?}"
    );
    assert_eq!(fs::read(root.join("Xeno.lock")).unwrap(), lock);
    assert!(!root.join("invalid").exists());
    fs::remove_file(root.join("Xeno.lock")).unwrap();
    assert!(!run(&root, &driver, &["check", "--locked"]).status.success());
    assert!(!root.join("Xeno.lock").exists());
}

#[test]
fn driver_distinguishes_source_files_directories_and_the_stdin_protocol() {
    let scratch = tempfile::tempdir().unwrap();
    let dir = scratch.path();
    let driver = compile_driver(dir);
    let source = "fn main()->i64 {return 42;}";
    fs::write(dir.join("input.xeno"), source).unwrap();
    fs::write(dir.join("input"), source).unwrap();
    fs::write(
        dir.join("records.xeno"),
        format!("#!xeno-project-v1\n1\napp {} 0\n{source}\n", source.len()),
    )
    .unwrap();
    for args in [
        &["build", "input.xeno", "-o", "--verified"][..],
        &["build", "input.xeno", "-o", "--locked"],
        &["check", "input.xeno", "--locked"],
        &["check", "input.xeno", "--locked", "--locked"],
        &["build", "records.xeno", "-o", "records"],
        &["check", "records.xeno"],
        &["lock", "input.xeno"],
        &["tree", "input.xeno"],
    ] {
        assert!(!run(dir, &driver, args).status.success(), "{args:?}");
    }
    for name in ["--verified", "--locked", "records", "Xeno.lock"] {
        assert!(!dir.join(name).exists(), "{name}");
    }
    success(run(dir, &driver, &["check", "input", "--offline"]));
    for name in ["includes.xeno", "Xeno.toml"] {
        copy_project(Path::new("examples/offline"), &dir.join(name));
        success(run(dir, &driver, &["check", name, "--locked"]));
        assert!(
            !run(dir, &driver, &["check", name, "--locked", "--locked"])
                .status
                .success()
        );
    }
}

#[test]
fn a_second_generation_driver_resolves_then_reopens_an_offline_graph() {
    let scratch = tempfile::tempdir().unwrap();
    let dir = scratch.path();
    let driver = compile_driver(dir);
    let root = dir.join("offline");
    copy_project(Path::new("examples/offline"), &root);
    let path = root.join("Xeno.lock");
    let expected = fs::read(&path).unwrap();
    fs::remove_file(&path).unwrap();
    for command in ["check", "lock", "tree"] {
        assert!(!run(&root, &driver, &[command, "--locked"]).status.success());
        assert!(!path.exists());
    }
    success(run(
        dir,
        &driver,
        &["lock", "offline/Xeno.toml", "--offline"],
    ));
    assert_eq!(fs::read(&path).unwrap(), expected);
    let stamp = path.metadata().unwrap().modified().unwrap();
    success(run(&root, &driver, &["lock"]));
    let graph = success(run(dir, &driver, &["tree", "offline", "--locked"]));
    assert_eq!(
        graph,
        b"units 1.2.0\nscale 1.0.0 -> units\nanswer 0.1.0 -> scale, units\n"
    );
    assert_eq!(path.metadata().unwrap().modified().unwrap(), stamp);
    success(run(&root, &driver, &["build", "--locked", "-o", "app"]));
    assert_eq!(success(run(&root, &root.join("app"), &[])), b"42\n");
    fs::write(&path, b"invalid lock").unwrap();
    for command in ["tree", "lock", "check"] {
        assert!(!run(&root, &driver, &[command]).status.success());
        assert_eq!(fs::read(&path).unwrap(), b"invalid lock");
    }
    fs::remove_file(&path).unwrap();
    success(run(&root, &driver, &["check"]));
    assert_eq!(fs::read(&path).unwrap(), expected);
}

#[test]
fn the_driver_builds_distinct_application_and_library_objects_for_the_linker() {
    use std::os::unix::fs::PermissionsExt;
    let scratch = tempfile::tempdir().unwrap();
    let dir = scratch.path();
    let driver = compile_driver(dir);
    let root = dir.join("dual");
    copy_project(Path::new("examples/offline"), &root);
    let library = root.join("src/lib.xeno");
    fs::write(&library, "pub fn answer()->i64 {return 42;}").unwrap();
    success(run(&root, &driver, &["check", "--lib", "--locked"]));
    for args in [
        &["build", "--lib", "-o", "bad"][..],
        &["build", "--lib", "--emit", "obj", "-o", "bad"],
        &["build", "--emit", "obj", "--emit", "obj", "-o", "bad"],
        &["build", "--lib", "--lib", "-o", "bad"],
        &["build", "src/main.xeno", "--lib", "-o", "bad"],
        &["tree", "--lib"],
        &["check", "--emit", "obj"],
    ] {
        assert!(!run(&root, &driver, args).status.success(), "{args:?}");
        assert!(!root.join("bad").exists());
    }
    fs::write(&library, include_str!("../examples/ffi/math.xeno")).unwrap();
    success(run(
        &root,
        &driver,
        &[
            "build", "--locked", "--lib", "--emit", "header", "-o", "math.h",
        ],
    ));
    success(
        Command::new(env!("CARGO_BIN_EXE_xeno"))
            .args([
                "build", "--locked", "--lib", "--emit", "header", "-o", "seed.h",
            ])
            .current_dir(&root)
            .output()
            .unwrap(),
    );
    assert_eq!(
        fs::read(root.join("math.h")).unwrap(),
        fs::read(root.join("seed.h")).unwrap()
    );
    success(run(
        &root,
        &driver,
        &["build", "--locked", "--lib", "--emit", "obj", "-o", "lib.o"],
    ));
    success(run(
        &root,
        &driver,
        &["build", "--offline", "--emit", "obj", "-o", "app.o"],
    ));
    for item in ["app.o", "lib.o"] {
        let p = root.join(item);
        let data = fs::read(&p).unwrap();
        assert!(data.starts_with(b"\x7fELF"));
        assert_eq!(&data[16..18], &[1, 0]);
        assert_eq!(p.metadata().unwrap().permissions().mode() & 0o111, 0);
    }
    for (format, name, object) in [
        ("exe", "demo", "app.o"),
        ("shared", "libmath.so", "lib.o"),
        ("static", "libmath.a", "lib.o"),
    ] {
        success(
            Command::new(env!("CARGO_BIN_EXE_xeno"))
                .args(["link", "--emit", format, "-o", name, object])
                .current_dir(&root)
                .output()
                .unwrap(),
        );
    }
    assert_eq!(success(run(&root, &root.join("demo"), &[])), b"42\n");
    fs::write(
        root.join("client.c"),
        "#include \"math.h\"\nint main(void){return v_add(39,3)!=42;}\n",
    )
    .unwrap();
    for lib in ["libmath.a", "libmath.so"] {
        success(
            Command::new(std::env::var_os("CC").unwrap_or_else(|| "cc".into()))
                .args(["client.c", lib, "-Wl,-rpath,$ORIGIN", "-o", "client"])
                .current_dir(&root)
                .output()
                .unwrap(),
        );
        success(run(&root, &root.join("client"), &[]));
    }
}

#[test]
fn an_object_with_a_c_import_requires_explicit_permission_in_the_driver() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let driver = compile_driver(dir);
    fs::write(
        dir.join("app.xeno"),
        include_str!("../examples/ffi/use_host.xeno"),
    )
    .unwrap();
    success(run(dir, &driver, &["check", "app.xeno"]));
    let object = ["build", "app.xeno", "--emit", "obj", "-o", "app.o"];
    let rejected = run(dir, &driver, &object);
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stdout).contains("--allow-ffi"));
    assert!(!dir.join("app.o").exists());
    let mut permitted = object.to_vec();
    permitted.push("--allow-ffi");
    success(run(dir, &driver, &permitted));
    let host = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/ffi/host.c");
    success(
        Command::new(env!("CARGO_BIN_EXE_xeno"))
            .current_dir(dir)
            .args(["link", "--emit", "exe", "-o", "app", "app.o"])
            .arg(host)
            .output()
            .unwrap(),
    );
    assert_eq!(success(run(dir, &dir.join("app"), &[])), b"42\n");
}

#[test]
fn the_second_generation_packs_all_compilers_and_rebuilds_without_host_tools() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let driver = compile_driver(dir);
    copy_project(Path::new("bootstrap"), &dir.join("bootstrap"));
    copy_project(Path::new("std"), &dir.join("std"));
    let targets = dir.join("bootstrap/targets");
    fs::copy(targets.join("c"), targets.join("custom")).unwrap();
    copy_compiler_resources(dir);
    let assembly = Path::new("src/backends/x86_64/runtime.S");
    let scripts = dir.join("scripts");
    let pack = scripts.join("bootstrap-native-source.py");
    fs::copy("scripts/bootstrap-native-source.py", &pack).unwrap();
    let packed = |mode: &str, name: &str| {
        let mut args = vec!["pack"];
        if !mode.is_empty() {
            args.push(mode);
        }
        args.extend(["-o", name]);
        success(run(dir, &driver, &args));
        let mut reference = Command::new(&pack);
        if !mode.is_empty() {
            reference.arg(mode);
        }
        let expected = success(reference.output().unwrap());
        let data = fs::read(dir.join(name)).unwrap();
        assert!(data == expected, "different source bytes for {name}");
    };
    for (mode, name) in [
        ("", "elf.xeno"),
        ("--c", "c.xeno"),
        ("--custom", "custom.xeno"),
        ("--certificate", "models.xeno"),
        ("--verify", "verification.xeno"),
        ("--driver", "repacked.xeno"),
    ] {
        packed(mode, name);
    }
    let model_list = dir.join("bootstrap/models");
    let saved = fs::read_to_string(&model_list).unwrap();
    for extra in [
        "verify utf8_model proof/Loop.lean",
        "verify duplicate src/verification/utf8.smt2",
    ] {
        fs::write(&model_list, format!("{saved}{extra}\n")).unwrap();
        let failed = run(dir, &driver, &["pack", "--verify", "-o", "duplicate.xeno"]);
        assert!(!failed.status.success() && !dir.join("duplicate.xeno").exists());
        assert!(
            !Command::new(&pack)
                .arg("--verify")
                .output()
                .unwrap()
                .status
                .success()
        );
    }
    fs::write(&model_list, saved).unwrap();
    let verification = fs::read_to_string(dir.join("verification.xeno")).unwrap();
    assert!(verification.contains("fn utf8_model() -> str"));
    assert!(verification.contains("(define-sort Text"));
    assert!(!verification.contains("fn lean_model() -> str"));
    let embedded = fs::read_to_string(dir.join("models.xeno")).unwrap();
    assert!(!embedded.contains("fn utf8_model() -> str"));
    success(run(
        dir,
        &driver,
        &["build", "models.xeno", "-o", "certifier"],
    ));
    let proof = Path::new("proof/examples/successor.lean");
    let source = Path::new("proof/examples/successor.xeno");
    let generated = success(
        Command::new(dir.join("certifier"))
            .arg("--object")
            .stdin(fs::File::open(source).unwrap())
            .env_clear()
            .env("PATH", "/nonexistent")
            .output()
            .unwrap(),
    );
    let expected = xeno::certify(
        &fs::read_to_string(source).unwrap(),
        Some(&fs::read_to_string(proof).unwrap()),
    )
    .unwrap();
    assert_eq!(generated, expected.object);
    for part in ["model", "loop", "steps", "prefix", "calls"] {
        assert!(embedded.contains(&format!("fn lean_{part}() -> str")));
    }
    assert!(fs::read(dir.join("c.xeno")).unwrap() == fs::read(dir.join("custom.xeno")).unwrap());
    for invalid in [
        "cli/stream.xeno\u{b}cli/stream.xeno\n",
        "cli/stream.xeno\rcli/stream.xeno\n",
        "cli/stream.xeno\r",
        "cli/../cli/stream.xeno\n",
        "cli//stream.xeno\n",
        "cli/stream.xeno\n\n",
    ] {
        fs::write(targets.join("custom"), invalid).unwrap();
        let initial = Command::new(&pack).arg("--custom").output().unwrap();
        assert!(!initial.status.success(), "host accepted {invalid:?}");
        let result = run(dir, &driver, &["pack", "--custom", "-o", "bad.xeno"]);
        assert!(!result.status.success(), "driver accepted {invalid:?}");
        assert!(!dir.join("bad.xeno").exists());
    }
    success(run(
        dir,
        &driver,
        &["build", "repacked.xeno", "-o", "rebuilt"],
    ));
    assert!(fs::read(&driver).unwrap() == fs::read(dir.join("rebuilt")).unwrap());
    let library = dir.join("std/bytes.xeno");
    let mut text = fs::read(&library).unwrap();
    text.extend_from_slice("// 中文\t\\\"\0\r\n".as_bytes());
    fs::write(&library, text).unwrap();
    packed("--driver", "modified.xeno");
    assert!(
        fs::read(dir.join("modified.xeno")).unwrap()
            != fs::read(dir.join("repacked.xeno")).unwrap()
    );
    // A longer live instruction sequence also moves every later entry.
    let runtime = fs::read_to_string(assembly).unwrap();
    let changed = runtime.replacen(
        "mov byte ptr [rsi], 10",
        "mov byte ptr [rsi], 10\n    add byte ptr [rsi], 23",
        1,
    );
    assert_ne!(runtime, changed);
    fs::write(dir.join(assembly), &changed).unwrap();
    packed("--driver", "reassembled.xeno");
    packed("--native", "native-changed.xeno");
    success(run(
        dir,
        &driver,
        &["build", "reassembled.xeno", "-o", "changed"],
    ));
    let changed_driver = dir.join("changed");
    fs::write(dir.join("sample.xeno"), "fn main()->i64{return 42;}").unwrap();
    success(run(
        dir,
        &changed_driver,
        &["build", "sample.xeno", "-o", "answer"],
    ));
    assert_eq!(success(run(dir, &dir.join("answer"), &[])), b"42!");
    success(run(
        dir,
        &changed_driver,
        &["pack", "--driver", "-o", "self.xeno"],
    ));
    assert!(
        fs::read(dir.join("self.xeno")).unwrap() == fs::read(dir.join("reassembled.xeno")).unwrap()
    );
    let rt = dir.join("src/backends/c/runtime.h");
    let original = fs::read_to_string(&rt).unwrap();
    fs::remove_file(&rt).unwrap();
    let missing = run(dir, &driver, &["bootstrap", "-o", "new-tools"]);
    assert!(!missing.status.success() && !dir.join("new-tools").exists());
    assert!(String::from_utf8_lossy(&missing.stdout).contains("runtime.h"));
    fs::write(&rt, format!("{original}\n/* changed runtime header */\n")).unwrap();
    success(run(dir, &driver, &["bootstrap", "-o", "new-tools"]));
    success(run(
        dir,
        &driver,
        &["build", "new-tools", "--locked", "-o", "new-xeno"],
    ));
    success(run(
        dir,
        &dir.join("new-xeno"),
        &["build", "sample.xeno", "-o", "new-answer"],
    ));
    assert_eq!(success(run(dir, &dir.join("new-answer"), &[])), b"42!");
    success(run(
        dir,
        &dir.join("new-xeno"),
        &["build", "sample.xeno", "--emit", "c", "-o", "sample.c"],
    ));
    assert!(
        fs::read_to_string(dir.join("sample.c"))
            .unwrap()
            .contains("/* changed runtime header */")
    );
    let bad = changed.replacen("add byte ptr [rsi], 23", "unknown_opcode 1", 1);
    let pos = bad.find("unknown_opcode").unwrap();
    fs::write(dir.join(assembly), bad).unwrap();
    let failure = run(dir, &driver, &["pack", "--driver", "-o", "stale.xeno"]);
    assert_eq!(failure.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&failure.stdout),
        format!("#error runtime.S byte {pos} unsupported instruction\n"),
    );
    let failure = run(dir, &driver, &["bootstrap", "-o", "invalid-tools"]);
    assert_eq!(failure.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&failure.stdout),
        format!("#error runtime.S byte {pos} unsupported instruction\n"),
    );
    assert!(!dir.join("invalid-tools").exists());
    assert!(!dir.join("stale.xeno").exists());
    for (body, reason) in [
        ("ret\n", "missing public entry"),
        (".global empty\nempty:\n", "entry outside .text"),
        ("ret\n.global past\npast:\n", "entry outside .text"),
    ] {
        fs::write(
            dir.join(assembly),
            format!(".intel_syntax noprefix\n.text\n{body}"),
        )
        .unwrap();
        let initial = Command::new(&pack).arg("--native").output().unwrap();
        assert!(!initial.status.success());
        let failed = run(dir, &driver, &["pack", "--native", "-o", "empty.xeno"]);
        assert_eq!(failed.status.code(), Some(1));
        assert!(
            String::from_utf8_lossy(&failed.stdout).contains(reason),
            "{failed:?}"
        );
        assert!(!dir.join("empty.xeno").exists());
    }
    for opts in [
        &["--driver", "-o", "stale.xeno"][..],
        &["-o", "stale.xeno"],
        &["--c", "--driver", "-o", "stale.xeno"],
        &["--c", "-o", "c.xeno"],
        &["--c", "-o", "Xeno.toml"],
    ] {
        let mut args = vec!["pack"];
        args.extend_from_slice(opts);
        assert!(!run(dir, &driver, &args).status.success(), "{args:?}");
    }
    assert!(!dir.join("stale.xeno").exists());
    assert!(!dir.join("Xeno.toml").exists());
    packed("--c", "portable.xeno");
    fs::write(dir.join("bootstrap/sources"), "../std/math.xeno\n").unwrap();
    let fail = run(dir, &driver, &["pack", "--c", "-o", "invalid.xeno"]);
    assert!(!fail.status.success());
    assert!(!dir.join("invalid.xeno").exists());
}

#[test]
fn init_matches_the_seed_for_application_library_and_current_directory() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path();
    let driver = compile_driver(path);
    let seed = Path::new(env!("CARGO_BIN_EXE_xeno"));
    for base in ["initial", "new"] {
        fs::create_dir_all(path.join(base).join("current-dir")).unwrap();
    }
    for (args, package, library) in [
        (&["init", "hello-world/"][..], "hello-world", false),
        (
            &["init", "--lib", "one/two/lib-test", "--name", "calc"],
            "one/two/lib-test",
            true,
        ),
        (&["init"], "current-dir", false),
        (&["init", "--name", "chosen", "目录", "--lib"], "目录", true),
    ] {
        for (base, tool) in [("initial", seed), ("new", &driver)] {
            let mut root = path.join(base);
            if args.len() == 1 {
                root = root.join(package);
            }
            success(run(&root, tool, args));
            assert!(!run(&root, tool, args).status.success());
        }
        let entry = if library {
            "src/lib.xeno"
        } else {
            "src/main.xeno"
        };
        for file in ["Xeno.toml", "Xeno.lock", entry] {
            let read = |root: &str| fs::read(path.join(root).join(package).join(file)).unwrap();
            assert_eq!(read("initial"), read("new"), "{args:?} {file}");
        }
        let project = path.join("new").join(package);
        success(run(&project, &driver, &["check", "--locked"]));
        if !library {
            success(run(&project, &driver, &["build", "--locked", "-o", "app"]));
            assert_eq!(success(run(&project, &project.join("app"), &[])), b"42\n");
        }
    }
}

#[test]
fn init_refuses_conflicting_entries_before_publishing_any_source() {
    use std::os::unix::fs::symlink;
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let driver = compile_driver(dir);
    for args in [
        &["init", "bad", "--name", "fn"][..],
        &["init", "bad", "--name"],
        &["init", "bad", "--lib", "--lib"],
        &["init", "bad", "other"],
        &["init", "bad", "--name", "valid", "--name", "again"],
        &["init", "bad", "--locked"],
    ] {
        assert!(!run(dir, &driver, args).status.success(), "{args:?}");
        assert!(!dir.join("bad").exists());
    }
    for (i, entry) in [
        "Xeno.toml",
        "Xeno.lock",
        "src/main.xeno",
        "src/lib.xeno",
        "src",
    ]
    .iter()
    .enumerate()
    {
        let name = format!("example{i}");
        let root = dir.join(&name);
        fs::create_dir_all(root.join(entry).parent().unwrap()).unwrap();
        symlink("missing", root.join(entry)).unwrap();
        assert!(!run(dir, &driver, &["init", &name]).status.success());
        assert!(root.join(entry).is_symlink());
        assert!(!root.join("Xeno.toml").exists());
        assert!(!root.join("Xeno.lock").exists());
        assert!(!root.join("src/main.xeno").exists());
    }
    fs::create_dir(dir.join("target_dir")).unwrap();
    symlink("target_dir", dir.join("alias")).unwrap();
    assert!(!run(dir, &driver, &["init", "alias/sub"]).status.success());
    assert!(!dir.join("target_dir/sub").exists());
}

#[path = "selfhost/diagnostics.rs"]
mod diagnostics;

#[path = "selfhost/edits.rs"]
mod edits;

#[path = "selfhost/link.rs"]
mod link;

#[path = "selfhost/toolchain.rs"]
mod toolchain;
