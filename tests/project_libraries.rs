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
    let out = vela(dir, args);
    assert!(out.status.success(), "{args:?}: {out:?}");
    out
}

fn rejected(dir: &Path, args: &[&str], reason: &str) {
    let out = vela(dir, args);
    assert_eq!(out.status.code(), Some(1), "{args:?}: {out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains(reason),
        "{args:?}: {out:?}"
    );
}

fn init_calc(root: &Path) {
    ok(root, &["init", "--lib", "units"]);
    ok(root, &["init", "--lib", "calc"]);
    ok(
        root,
        &["add", "units", "--path", "../units", "--project", "calc"],
    );
}

#[test]
fn a_new_locked_library_is_ready_to_use_as_a_path_dependency() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    ok(root, &["init", "--lib", "my-lib"]);
    assert!(!root.join("my-lib/src/main.vela").exists());
    assert_eq!(
        ok(root, &["tree", "my-lib", "--locked"]).stdout,
        b"my_lib 0.1.0\n"
    );

    ok(root, &["init", "app"]);
    let app = root.join("app");
    ok(&app, &["add", "my_lib", "--path", "../my-lib"]);
    fs::write(
        app.join("src/main.vela"),
        "fn main() -> i64 { return my_lib::answer(); }",
    )
    .unwrap();
    assert_eq!(ok(&app, &["run", "--locked", "--offline"]).stdout, b"42\n");
}

#[test]
fn an_existing_library_can_manage_and_verify_its_own_locked_graph() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let lib = root.join("calc");
    fs::create_dir_all(lib.join("src")).unwrap();
    fs::write(
        lib.join("Vela.toml"),
        "[package]\nname='calc'\nversion='1.2.0'\n",
    )
    .unwrap();
    fs::write(
        lib.join("src/lib.vela"),
        "pub fn total() -> i64 ensures result == 43; { return units::answer() + 1; }",
    )
    .unwrap();
    ok(root, &["init", "base", "--lib", "--name", "units"]);
    ok(&lib, &["lock"]);
    let original = fs::read(lib.join("Vela.lock")).unwrap();
    ok(&lib, &["add", "units", "--path", "../base", "--offline"]);
    assert_eq!(
        ok(&lib, &["tree", "--locked"]).stdout,
        b"units 0.1.0\ncalc 1.2.0 -> units\n"
    );
    ok(&lib, &["check", "--locked"]);
    let proof = ok(root, &["verify", "calc/Vela.toml", "--total", "--locked"]);
    assert!(String::from_utf8_lossy(&proof.stdout).contains("total correctness"));
    ok(&lib, &["remove", "units"]);
    assert_eq!(fs::read(lib.join("Vela.lock")).unwrap(), original);
}

#[test]
fn changing_an_application_to_a_library_never_reuses_its_cached_entry() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    ok(root, &["init", "demo"]);
    let build = ["build", "demo", "--locked", "--emit", "wasm"];
    ok(root, &build);
    fs::rename(
        root.join("demo/src/main.vela"),
        root.join("demo/src/lib.vela"),
    )
    .unwrap();
    rejected(
        root,
        &build,
        "src/lib.vela:1:4: error: a library cannot define main",
    );
}

#[test]
fn commands_requiring_main_reject_a_library_before_opening_outputs() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    init_calc(root);
    for args in [
        &["run", "calc", "--locked"][..],
        &["run", "calc", "--jit"],
        &["build", "calc"],
        &["build", "calc", "--release"],
        &["build", "calc", "--verified"],
    ] {
        rejected(
            root,
            args,
            "calc/src/lib.vela: an application with main is required",
        );
    }
    assert!(!root.join("calc/.vela").exists());
    assert!(!root.join(".test-cache").exists());
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn a_c_caller_can_link_a_verified_library_including_its_dependency() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    init_calc(root);
    fs::write(
        root.join("calc/src/lib.vela"),
        r#"pub extern "C" fn calc_answer() -> i64 ensures result == 42; { return units::answer(); }"#,
    ).unwrap();
    ok(root, &["build", "calc", "--locked", "--emit", "header"]);
    fs::write(
        root.join("client.c"),
        "#include \"calc.vela.h\"\nint main(void) { return calc_answer() == 42 ? 0 : 1; }\n",
    )
    .unwrap();
    for (target, name) in [
        ("obj", "calc.o"),
        ("freestanding", "calc.bare.o"),
        ("c", "calc.c"),
    ] {
        ok(
            root,
            &["build", "calc", "--locked", "--total", "--emit", target],
        );
        let link = Command::new("cc")
            .current_dir(root)
            .args(["-std=c11", "-Icalc/.vela", "client.c", "-o", "client"])
            .arg(root.join("calc/.vela").join(name))
            .output()
            .unwrap();
        assert!(link.status.success(), "{link:?}");
        assert!(
            Command::new(root.join("client"))
                .status()
                .unwrap()
                .success()
        );
    }
}

#[test]
fn wasm_exports_only_public_scalar_functions_of_the_root_library() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    init_calc(root);
    fs::write(
        root.join("calc/src/lib.vela"),
        "pub fn at_most(x: i64) -> i64 { return math::min(helper(), x); }
         fn helper() -> i64 { return units::answer(); }
         pub fn text_length(s: str) -> i64 { return text::len(s); }
         pub fn ready() -> bool { return true; }",
    )
    .unwrap();
    ok(
        root,
        &["build", "calc", "--locked", "--total", "--emit", "wasm"],
    );
    let run = Command::new("node")
        .current_dir(root)
        .args(["-e", r#"
            const assert = require('node:assert/strict');
            const bytes = require('node:fs').readFileSync('calc/.vela/calc.wasm');
            const mod = new WebAssembly.Module(bytes);
            const api = new WebAssembly.Instance(mod).exports;
            const names = WebAssembly.Module.exports(mod).filter(e => e.kind === 'function').map(e => e.name);
            assert.deepEqual(names.sort(), ['at_most', 'ready']);
            assert.equal(api.at_most(77n), 42n);
            assert.equal(api.at_most(-3n), -3n);
            assert.equal(api.ready(), 1);
        "#])
        .output().unwrap();
    assert!(run.status.success(), "{run:?}");
}

#[test]
fn missing_program_entries_are_diagnosed_at_the_library_root() {
    use vela::NativeTarget;
    use vela::project::{LockMode, resolve};
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    init_calc(root);
    let project = resolve(&root.join("calc/Vela.toml"), LockMode::Locked).unwrap();
    let program = project.compile().unwrap();
    for (target, reason) in [
        (NativeTarget::Executable, "missing main function"),
        (
            NativeTarget::Object,
            "an object requires at least one exported C function",
        ),
    ] {
        let error = project.render(&program.emit_c(target).unwrap_err());
        assert!(
            error.contains(&format!("calc/src/lib.vela:1:1: error: {reason}")),
            "{error}"
        );
    }
}

#[test]
fn a_missing_root_names_both_possible_sources_without_changing_the_lock() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    ok(root, &["init", "--lib", "calc"]);
    let lock = root.join("calc/Vela.lock");
    let original = fs::read(&lock).unwrap();
    fs::remove_file(root.join("calc/src/lib.vela")).unwrap();
    rejected(
        root,
        &["update", "calc"],
        "expected src/main.vela or src/lib.vela",
    );
    assert_eq!(fs::read(&lock).unwrap(), original);
}

#[test]
fn project_verification_names_the_selected_entry_even_if_both_files_exist() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    ok(root, &["init", "--lib", "dual"]);
    let check = ["verify", "dual", "--locked", "--total"];
    let proof = ok(root, &check);
    assert!(
        String::from_utf8_lossy(&proof.stdout).contains("dual/src/lib.vela"),
        "{proof:?}"
    );
    fs::write(
        root.join("dual/src/lib.vela"),
        "pub fn broken()->i64 ensures result==2; {return 1;}",
    )
    .unwrap();
    fs::write(
        root.join("dual/src/main.vela"),
        "fn main()->i64 ensures result==1; {return 1;}",
    )
    .unwrap();
    let proof = ok(root, &check);
    let summary = String::from_utf8_lossy(&proof.stdout);
    assert!(
        summary.contains("dual/src/main.vela") && !summary.contains("lib.vela"),
        "{summary}"
    );
    let build = ok(root, &["build", "dual", "--verified", "--emit", "wasm"]);
    assert!(String::from_utf8_lossy(&build.stderr).contains("dual/src/main.vela"));
    fs::remove_file(root.join("dual/src/main.vela")).unwrap();
    rejected(root, &check, "dual/src/lib.vela");
}

#[test]
fn generated_library_headers_cannot_hide_the_standard_headers_they_use() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    for name in ["stdint", "stddef"] {
        ok(root, &["init", "--lib", name]);
        fs::write(
            root.join(name).join("src/lib.vela"),
            r#"pub struct Pair { word:u16 }
            pub extern "C" fn v_get(p:Pair)->u16 {return p.word;}"#,
        )
        .unwrap();
        ok(root, &["build", name, "--locked", "--emit", "header"]);
        let dir = root.join(name).join(".vela");
        assert!(!dir.join(format!("{name}.h")).exists());
        fs::write(
            root.join("client.c"),
            format!("#include \"{name}.vela.h\"\nuint16_t (*check)(struct Pair)=v_get;\n"),
        )
        .unwrap();
        let cc = std::env::var_os("CC").unwrap_or_else(|| "cc".into());
        let out = Command::new(cc)
            .current_dir(root)
            .args(["-std=c11", "-I"])
            .arg(dir)
            .args(["-fsyntax-only", "client.c"])
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    }
}

#[test]
fn a_dual_project_can_select_and_verify_the_library_with_the_same_dependency_lock() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    init_calc(root);
    let lock = root.join("calc/Vela.lock");
    let before = fs::read(&lock).unwrap();
    let lib = root.join("calc/src/lib.vela");
    fs::write(
        &lib,
        "pub fn get()->i64 ensures result==41; {return units::answer();}",
    )
    .unwrap();
    fs::write(
        root.join("calc/src/main.vela"),
        "fn main()->i64 { return 7; }",
    )
    .unwrap();
    ok(root, &["check", "calc", "--lib", "--locked"]);
    ok(root, &["verify", "calc", "--total", "--locked"]);
    rejected(
        root,
        &["verify", "calc/Vela.toml", "--total", "--lib", "--locked"],
        "postcondition",
    );
    fs::write(
        &lib,
        "pub fn get()->i64 ensures result==42; {return units::answer();}",
    )
    .unwrap();
    let build = ["build", "calc", "--emit", "wasm", "--locked", "--total"];
    for (i, is_lib) in [false, true, false, true].into_iter().enumerate() {
        let mut args = build.to_vec();
        if is_lib {
            args.push("--lib");
        }
        let out = ok(root, &args);
        let diag = String::from_utf8_lossy(&out.stderr);
        let entry = if is_lib {
            "src/lib.vela"
        } else {
            "src/main.vela"
        };
        assert!(diag.contains(entry), "{diag}");
        assert_eq!(diag.contains("cached "), i >= 2, "{diag}");
        let expr = if is_lib {
            "api.get() === 42n && !api.main"
        } else {
            "api.main() === 7n && !api.get"
        };
        let probe=Command::new("node").current_dir(root).arg("-e").arg(format!(
            "const mod=new WebAssembly.Module(require('fs').readFileSync('calc/.vela/calc.wasm'));const api=new WebAssembly.Instance(mod).exports;if(!({expr})) process.exit(1);"
        )).output().unwrap();
        assert!(probe.status.success(), "{diag}: {probe:?}");
    }
    assert_eq!(before, fs::read(lock).unwrap());
}

#[test]
fn explicit_library_selection_never_falls_back_or_changes_the_manifest() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    ok(root, &["init", "app"]);
    let manifest = root.join("app/Vela.toml");
    let before = fs::read(&manifest).unwrap();
    for command in ["check", "build", "verify"] {
        rejected(root, &[command, "app", "--lib"], "app/src/lib.vela");
        rejected(
            root,
            &[command, "app/src/main.vela", "--lib"],
            "--lib requires a project",
        );
        rejected(root, &[command, "app", "--lib", "--lib"], "--lib");
    }
    rejected(root, &["run", "app", "--lib"], "--lib");
    assert!(!root.join("app/.vela").exists());
    assert_eq!(fs::read(&manifest).unwrap(), before);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("main.vela", root.join("app/src/lib.vela")).unwrap();
        rejected(root, &["check", "app", "--lib"], "symlink");
    }
}
