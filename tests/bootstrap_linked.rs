#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::{Command, Output},
    sync::OnceLock,
};
use tempfile::TempDir;

#[path = "support/child.rs"]
mod child;

#[path = "bootstrap_linked/image.rs"]
mod image;

struct Session(TempDir);

impl Session {
    fn path(&self, file: &str) -> PathBuf {
        self.0.path().join(file)
    }

    fn new() -> Self {
        static DRIVER: OnceLock<Vec<u8>> = OnceLock::new();
        static OBJECT: OnceLock<Vec<u8>> = OnceLock::new();
        let s = Self(tempfile::tempdir().unwrap());
        let driver = DRIVER.get_or_init(|| {
            let mut source = String::new();
            for file in include_str!("../bootstrap/linker/sources").lines() {
                source.push_str(&fs::read_to_string(format!("bootstrap/linker/{file}")).unwrap());
                source.push('\n');
            }
            source.push_str(include_str!("bootstrap_linked/driver.xeno"));
            let program =
                xeno::compile(&source).unwrap_or_else(|e| panic!("{}", e.render("link", &source)));
            program.emit_elf().unwrap()
        });
        fs::write(s.path("check"), driver).unwrap();
        fs::set_permissions(s.path("check"), fs::Permissions::from_mode(0o700)).unwrap();
        let object = OBJECT.get_or_init(|| {
            xeno::certify(
                include_str!("../proof/examples/successor.xeno"),
                Some(include_str!("../proof/examples/successor.lean")),
            )
            .unwrap()
            .object
        });
        fs::write(s.path("successor.o"), object).unwrap();
        fs::write(
            s.path("caller.c"),
            include_str!("../proof/examples/caller.c"),
        )
        .unwrap();
        s
    }

    fn cc(&self, args: &[&str]) {
        let output = child::output(
            Command::new(std::env::var_os("CC").unwrap_or_else(|| "cc".into()))
                .current_dir(self.0.path())
                .args(args),
        );
        assert!(output.status.success(), "{args:?}: {output:?}");
    }

    fn run(&self, program: &str, args: &[&str]) -> Output {
        child::output(
            Command::new(self.path(program))
                .current_dir(self.0.path())
                .env_clear()
                .env("PATH", "/nonexistent")
                .args(args),
        )
    }

    fn reject(&self, image: &[u8], reason: &str) {
        fs::write(self.path("changed"), image).unwrap();
        let result = self.run("check", &["successor.o", "changed"]);
        assert_eq!(result.status.code(), Some(1), "{reason}: {result:?}");
        assert_eq!(
            String::from_utf8_lossy(&result.stdout),
            format!("#error link {reason}\n")
        );
    }

    fn check(&self, image: &str) {
        let output = self.run("check", &["successor.o", image]);
        assert!(output.status.success(), "{image}: {output:?}");
        let object = fs::read(self.path("successor.o")).unwrap();
        let size = image::word(&object, image::word(&object, 40) + 96);
        assert!(size > 0);
        assert_eq!(output.stdout, format!("{size}\n").as_bytes());
    }
}

#[test]
fn checks_the_function_in_a_linked_c_program() {
    let s = Session::new();
    s.cc(&["-no-pie", "caller.c", "successor.o", "-o", "caller"]);
    s.check("caller");
    assert!(s.run("caller", &[]).status.success());
}

#[test]
fn checks_a_pie_without_exporting_the_function() {
    let s = Session::new();
    s.cc(&["-fPIE", "-pie", "caller.c", "successor.o", "-o", "pie"]);
    s.check("pie");
    assert!(s.run("pie", &[]).status.success());
}

#[test]
fn checks_c_and_xeno_shared_libraries_consumed_from_c() {
    let s = Session::new();
    s.cc(&["-shared", "successor.o", "-o", "libcc.so"]);
    let result = s.run("check", &["successor.o", "libxeno.so", "build"]);
    assert!(result.status.success(), "{result:?}");
    for library in ["libcc.so", "libxeno.so"] {
        s.check(library);
        s.cc(&["caller.c", library, "-Wl,-rpath,$ORIGIN", "-o", "client"]);
        let client = s.run("client", &[]);
        assert!(client.status.success(), "{library}: {client:?}");
    }
}

#[test]
fn rejects_a_client_that_only_imports_the_function() {
    let s = Session::new();
    s.cc(&["-shared", "successor.o", "-o", "libcc.so"]);
    s.cc(&["caller.c", "libcc.so", "-Wl,-rpath,$ORIGIN", "-o", "client"]);
    assert!(s.run("client", &[]).status.success());
    s.reject(
        &fs::read(s.path("client")).unwrap(),
        "expected a defined strong ELF function",
    );
}
