#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};
use tempfile::TempDir;

#[path = "support/child.rs"]
mod child;

struct Driver(TempDir);

impl Driver {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut source = String::new();
        for file in include_str!("../bootstrap/linker/sources").lines() {
            source.push_str(&fs::read_to_string(format!("bootstrap/linker/{file}")).unwrap());
            source.push('\n');
        }
        for file in include_str!("../bootstrap/cli/toolchain/sources").lines() {
            if file == "linux_cc.xeno" {
                source.push_str(
                    &fs::read_to_string(format!("bootstrap/cli/toolchain/{file}")).unwrap(),
                );
            }
        }
        source.push_str(include_str!("bootstrap_cc/driver.xeno"));
        let compiler =
            xeno::compile(&source).unwrap_or_else(|e| panic!("{}", e.render("cc", &source)));
        let image = compiler.emit_elf().unwrap();
        let exe = dir.path().join("driver");
        fs::write(&exe, image).unwrap();
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o700)).unwrap();
        Self(dir)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn run(&self, args: &[&str]) -> Output {
        child::output(
            Command::new(self.path("driver"))
                .current_dir(self.0.path())
                .env_clear()
                .env("PATH", "/nonexistent")
                .env("TMPDIR", self.0.path())
                .args(args),
        )
    }

    fn reject(&self, args: &[&str], reason: &str) -> Output {
        let result = self.run(args);
        let message = String::from_utf8_lossy(&result.stdout);
        assert_eq!(result.status.code(), Some(1), "{args:?} {result:?}");
        assert!(
            message.starts_with("#error ") && message.contains(reason),
            "{result:?}"
        );
        assert!(!self.path(args[3]).exists(), "{args:?}");
        result
    }
}

#[test]
fn compile_reports_the_c_diagnostic_without_publishing_an_object() {
    let driver = Driver::new();
    fs::write(driver.path("invalid.c"), "int broken(;").unwrap();
    let out = driver.reject(
        &["", "compile", "invalid.c", "program.o"],
        "C compiler failed",
    );
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("error:"),
        "{out:?}"
    );
}

#[test]
fn the_compiler_path_is_explicit_and_does_not_use_path_lookup() {
    let driver = Driver::new();
    fs::write(driver.path("source.c"), "int main(void){return 0;}").unwrap();
    driver.reject(
        &["gcc", "compile", "source.c", "out.o"],
        "absolute C compiler path",
    );
}

#[test]
fn a_successful_tool_must_return_a_real_object() {
    let driver = Driver::new();
    fs::write(
        driver.path("main.c"),
        "#warning diagnostic\nint main(void){return 0;}",
    )
    .unwrap();
    for compiler in ["/usr/bin/true", "/usr/bin/echo"] {
        driver.reject(&[compiler, "compile", "main.c", "out.o"], "relocatable ELF");
    }
    for compiler in ["", "/usr/bin/gcc", "/usr/bin/clang"] {
        let out = driver.run(&[compiler, "compile", "main.c", "out.o"]);
        assert!(
            out.status.success() && String::from_utf8_lossy(&out.stderr).contains("diagnostic"),
            "{out:?}"
        );
        let path = driver.path("out.o");
        let symbols = Command::new("nm").arg(&path).output().unwrap();
        assert!(
            symbols.status.success()
                && String::from_utf8_lossy(&symbols.stdout).contains(" T main"),
            "{symbols:?}"
        );
        fs::remove_file(path).unwrap();
    }
}

#[test]
fn freestanding_objects_reject_undefined_symbols_and_link_without_libc() {
    let driver = Driver::new();
    fs::write(
        driver.path("external.c"),
        "extern int missing(void);int f(void){return missing();}",
    )
    .unwrap();
    fs::write(
        driver.path("sum.c"),
        r#"
        #if __STDC_HOSTED__
        #error "expected freestanding compilation"
        #endif
        long v_add(long x, long y) {return x+y;}
    "#,
    )
    .unwrap();
    let entry = std::path::Path::new("examples/ffi/entry_x86_64_linux.s")
        .canonicalize()
        .unwrap();
    for compiler in ["/usr/bin/gcc", "/usr/bin/clang"] {
        driver.reject(
            &[compiler, "bare", "external.c", "bare.o"],
            "undefined symbol",
        );
        let out = driver.run(&[compiler, "bare", "sum.c", "bare.o"]);
        assert!(out.status.success(), "{out:?}");
        let symbols = Command::new("nm")
            .arg("-u")
            .arg(driver.path("bare.o"))
            .output()
            .unwrap();
        assert!(
            symbols.status.success() && symbols.stdout.is_empty(),
            "{symbols:?}"
        );
        let linked = Command::new(compiler)
            .current_dir(driver.0.path())
            .args(["-nostdlib", "-static"])
            .arg(&entry)
            .args(["bare.o", "-o", "bare"])
            .output()
            .unwrap();
        assert!(linked.status.success(), "{linked:?}");
        assert!(
            child::output(&mut Command::new(driver.path("bare")))
                .status
                .success()
        );
        fs::remove_file(driver.path("bare.o")).unwrap();
    }
}
