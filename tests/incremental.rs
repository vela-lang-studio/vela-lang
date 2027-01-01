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
