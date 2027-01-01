#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use vela::project::{LockMode, resolve};

fn package(root: &Path, name: &str, deps: &str, src: &str) {
    let path = root.join(name);
    fs::create_dir_all(path.join("src")).unwrap();
    fs::write(
        path.join("Vela.toml"),
        format!("[package]\nname='{name}'\nversion='1.0.0'\n[dependencies]\n{deps}"),
    )
    .unwrap();
    let file = if name == "app" { "main" } else { "lib" };
    fs::write(path.join(format!("src/{file}.vela")), src).unwrap();
}

fn command(root: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_vela"));
    command
        .current_dir(root)
        .env("VELA_CACHE_DIR", root.join("cache"))
        .args(["build", "app"]);
    command
}

fn build(root: &Path, compiled: usize, reused: usize) -> Output {
    let output = command(root).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let report = format!("ELF packages compiled={compiled} reused={reused}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(&report),
        "{output:?}"
    );
    let file = root.join("app/.vela/app");
    let project = resolve(&root.join("app/Vela.toml"), LockMode::Locked).unwrap();
    let clean = project.compile().unwrap().emit_elf().unwrap();
    assert_eq!(fs::read(&file).unwrap(), clean);
    Command::new(file).output().unwrap()
}

#[test]
fn editing_a_shared_library_reuses_both_callers_and_the_application() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    package(root, "shared", "", "pub fn base() -> i64 { return 21; }");
    for name in ["left", "right"] {
        package(
            root,
            name,
            "shared={path='../shared'}",
            "pub fn value() -> i64 { return shared::base(); }",
        );
    }
    package(
        root,
        "app",
        "left={path='../left'}\nright={path='../right'}",
        "fn main() -> i64 { return left::value() + right::value(); }",
    );
    assert_eq!(build(root, 4, 0).stdout, b"42\n");
    package(root, "shared", "", "pub fn base() -> i64 { return 22; }");
    assert_eq!(build(root, 1, 3).stdout, b"44\n");
}

#[test]
fn a_changed_layout_relocates_calls_runtime_branches_and_source_positions() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let first = "pub fn value()->i64 { return 1; }";
    let second = "fn other()->i64 { return 10; } pub fn value()->i64 { return other() - 10; }";
    let app = "fn main()->i64 { return 42 / lib::value(); }";
    package(root, "lib", "", first);
    package(root, "app", "lib={path='../lib'}", app);
    assert_eq!(build(root, 2, 0).stdout, b"42\n");
    package(root, "lib", "", second);
    let output = build(root, 1, 1);
    assert_eq!(output.status.code(), Some(1));
    let position = second.len() + 1 + app.find('/').unwrap();
    assert_eq!(
        output.stderr,
        format!("error at byte {position}: division by zero\n").as_bytes()
    );
}

#[test]
fn changing_the_selected_standard_library_functions_moves_literals_and_runtime_calls() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    package(
        root,
        "lib",
        "",
        r#"pub fn value()->i64 { io::print("old"); return math::abs(-42); }"#,
    );
    let app = r#"fn main() -> i64 {
        io::print("前\0");
        let mut v = vec::new();
        vec::push(&mut v, lib::value());
        io::print("!");
        return math::min(vec::pop(&mut v), 100);
    }"#;
    package(root, "app", "lib={path='../lib'}", app);
    assert_eq!(build(root, 2, 0).stdout, "前\0old!42\n".as_bytes());
    package(
        root,
        "lib",
        "",
        r#"pub fn value()->i64 { io::print("new value"); return mem::align_up(33, 8); }"#,
    );
    assert_eq!(build(root, 1, 1).stdout, "前\0new value!40\n".as_bytes());
}

#[test]
fn projects_require_explicit_trust_for_c_imports_before_elf_codegen() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    package(
        root,
        "app",
        "",
        r#"extern "C" fn add(); fn main() { add(); return; }"#,
    );
    let out = command(root).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("--allow-ffi"),
        "{out:?}"
    );
    let out = command(root).arg("--allow-ffi").output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("C ABI"),
        "{out:?}"
    );
}

#[test]
fn an_unchanged_import_signature_reuses_previously_checked_function_bodies() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    package(root, "lib", "", "pub fn answer()->i64 { return 42; }");
    package(
        root,
        "app",
        "lib={path='../lib'}",
        "fn main()->i64 { return call(); } fn call()->i64 { return lib::answer(); }",
    );
    let initial = command(root).output().unwrap();
    assert!(initial.status.success(), "{initial:?}");
    assert!(
        String::from_utf8_lossy(&initial.stderr).contains("checked_functions=3"),
        "{initial:?}"
    );
    package(root, "lib", "", "pub fn answer()->i64 { return 43; }");
    let edited = command(root).arg("--locked").output().unwrap();
    assert!(edited.status.success(), "{edited:?}");
    assert!(
        String::from_utf8_lossy(&edited.stderr).contains("checked_functions=1"),
        "{edited:?}"
    );
    let output = Command::new(root.join("app/.vela/app")).output().unwrap();
    assert_eq!(output.stdout, b"43\n");
}

#[test]
fn changed_bindings_and_ownership_cannot_reuse_previously_valid_callers() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let original = "pub fn answer()->i64 { return 42; }";
    package(root, "lib", "", original);
    let main = "fn unused(){ let x = lib::answer(); let y = x; let z = x; return; } fn main()->i64 { return 7; }";
    package(root, "app", "lib={path='../lib'}", main);
    assert_eq!(build(root, 2, 0).stdout, b"7\n");
    let published = root.join("app/.vela/app");
    let previous = fs::read(&published).unwrap();
    for (library, error) in [
        (
            "pub fn renamed()->i64 { return 42; }",
            "unknown function 'lib::answer'",
        ),
        (
            "fn answer()->i64 { return 42; }",
            "'lib::answer' is private",
        ),
        (
            "pub fn answer(x:i64)->i64 { return x; }",
            "expects 1 arguments",
        ),
        (
            "pub fn answer()->Vec<i64> { return vec::new(); }",
            "use of moved vector 'x'",
        ),
    ] {
        package(root, "lib", "", library);
        let out = command(root).arg("--locked").output().unwrap();
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        let diagnostic = String::from_utf8_lossy(&out.stderr);
        assert!(
            diagnostic.contains("app/src/main.vela:1:") && diagnostic.contains(error),
            "{out:?}"
        );
        assert_eq!(fs::read(&published).unwrap(), previous);
    }
    package(root, "lib", "", original);
    package(root, "app", "", main);
    let out = command(root).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("not a direct dependency"),
        "{out:?}"
    );
    assert_eq!(fs::read(&published).unwrap(), previous);
}

#[test]
fn writable_package_code_is_discarded_even_if_its_bytes_match() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    package(root, "lib", "", "pub fn x()->i64 { return 42; }");
    package(
        root,
        "app",
        "lib={path='../lib'}",
        "fn main()->i64 { return lib::x(); }",
    );
    assert_eq!(build(root, 2, 0).stdout, b"42\n");
    for file in fs::read_dir(root.join("cache")).unwrap() {
        let path = file.unwrap().path();
        if path.is_file() {
            fs::set_permissions(path, fs::Permissions::from_mode(0o666)).unwrap();
        }
    }
    package(root, "lib", "", "pub fn x()->i64 { return 43; }");
    assert_eq!(build(root, 2, 0).stdout, b"43\n");
}

#[test]
fn a_damaged_or_symlinked_fragment_cannot_supply_machine_code() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let app = "fn main()->i64 { return lib::x(); }";
    package(root, "lib", "", "pub fn x()->i64 { return 42; }");
    package(root, "app", "lib={path='../lib'}", app);
    assert_eq!(build(root, 2, 0).stdout, b"42\n");
    let fragments = || {
        fs::read_dir(root.join("cache"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.is_file())
            .collect::<Vec<_>>()
    };
    for path in fragments() {
        fs::write(path, b"truncated").unwrap();
    }
    package(root, "lib", "", "pub fn x()->i64 { return 43; }");
    assert_eq!(build(root, 2, 0).stdout, b"43\n");
    package(root, "lib", "", "pub fn x()->i64 { return 44; }");
    assert_eq!(build(root, 1, 1).stdout, b"44\n");
    let links = fragments();
    let other = root.join("untouched");
    fs::write(&other, b"keep").unwrap();
    for path in &links {
        fs::remove_file(path).unwrap();
        std::os::unix::fs::symlink(&other, path).unwrap();
    }
    package(root, "lib", "", "pub fn x()->i64 { return 45; }");
    assert_eq!(build(root, 2, 0).stdout, b"45\n");
    assert_eq!(fs::read(other).unwrap(), b"keep");
    assert!(links.iter().all(|p| p.is_symlink()));
}
