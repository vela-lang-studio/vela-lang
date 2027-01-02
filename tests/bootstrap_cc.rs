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
            if matches!(file, "linux_cc.xeno" | "linux_cc_dynamic.xeno") {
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
                .env("LD_RUN_PATH", "/not-for-the-program")
                .env("TMPDIR", self.0.path())
                .args(args),
        )
    }

    fn success(&self, args: &[&str]) {
        let out = self.run(args);
        assert!(out.status.success(), "{args:?} {out:?}");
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
    driver.reject(
        &["/path/cc=other", "compile", "source.c", "out.o"],
        "C compiler path cannot contain '='",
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

#[test]
fn supplied_c_definitions_must_match_the_generated_declarations() {
    let driver = Driver::new();
    fs::write(driver.path("api.h"), "long c_add(long, long);\n").unwrap();
    fs::write(driver.path("local.h"), "#define SUM(x,y) ((x)+(y))\n").unwrap();
    let path = driver.path("C host, x=@arg.c");
    for cc in ["/usr/bin/gcc", "/usr/bin/clang"] {
        driver.reject(
            &[cc, "host", "api.h", "host.o", "file.c"],
            "absolute C source path",
        );
        let args = [cc, "host", "api.h", "host.o", path.to_str().unwrap()];
        fs::write(&path, "int c_add(void){return 42;}").unwrap();
        let out = driver.reject(&args, "C compiler failed");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("c_add"),
            "{out:?}"
        );
        fs::write(
            &path,
            "#include \"local.h\"\nlong c_add(long a,long b){return SUM(a,b);}",
        )
        .unwrap();
        let out = driver.run(&args);
        assert!(out.status.success(), "{out:?}");
        let obj = driver.path("host.o");
        let symbols = Command::new("nm").arg(&obj).output().unwrap();
        assert!(
            symbols.status.success()
                && String::from_utf8_lossy(&symbols.stdout).contains(" T c_add"),
            "{symbols:?}"
        );
        fs::remove_file(obj).unwrap();
    }
}

#[test]
fn link_uses_the_prepared_object_and_preserves_input_paths_as_arguments() {
    let driver = Driver::new();
    fs::write(
        driver.path("main.c"),
        "extern long c_add(long,long); int main(void){return c_add(20,22)!=42;}",
    )
    .unwrap();
    fs::write(driver.path("api.h"), "long c_add(long, long);\n").unwrap();
    let host = std::path::Path::new("examples/ffi/host.c")
        .canonicalize()
        .unwrap();
    let obj = driver.path("host, spaced.o");
    for (cc, ld) in [
        ("/usr/bin/gcc", "/usr/bin/clang"),
        ("/usr/bin/clang", "/usr/bin/gcc"),
    ] {
        driver.success(&[cc, "compile", "main.c", "app.o"]);
        let out = driver.reject(&[ld, "link", "app.o", "bad"], "C linker failed");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("c_add"),
            "{out:?}"
        );
        driver.success(&[
            ld,
            "host",
            "api.h",
            "host, spaced.o",
            host.to_str().unwrap(),
        ]);
        for flag in ["-pie", "-no-pie"] {
            driver.success(&[ld, "link", "app.o", "exe", obj.to_str().unwrap(), flag]);
            let exe = driver.path("exe");
            assert!(child::output(&mut Command::new(&exe)).status.success());
            fs::remove_file(exe).unwrap();
        }
        fs::remove_file(driver.path("app.o")).unwrap();
        fs::remove_file(&obj).unwrap();
    }
}

#[test]
fn an_empty_output_or_shared_library_cannot_pass_for_an_executable() {
    let driver = Driver::new();
    fs::write(driver.path("main.c"), "int main(void){return 0;}").unwrap();
    driver.success(&["", "compile", "main.c", "app.o"]);
    driver.reject(
        &["/usr/bin/true", "link", "app.o", "empty"],
        "executable ELF",
    );
    driver.reject(
        &["", "link", "app.o", "shared", "-shared", "-Wl,-e,main"],
        "executable ELF",
    );
}

#[test]
fn only_the_driver_owned_archive_pulls_every_object_into_the_program() {
    let driver = Driver::new();
    let files = [
        ("main", "int expected; int main(void){return expected!=42;}"),
        (
            "init",
            "extern int expected; __attribute__((constructor)) static void init(void){expected=42;}",
        ),
        (
            "unused",
            "int missing(void); int fallback(void){return missing();}",
        ),
    ];
    for (name, source) in files {
        fs::write(driver.path(&format!("{name}.c")), source).unwrap();
        driver.success(&["", "compile", &format!("{name}.c"), &format!("{name}.o")]);
    }
    for args in [
        &["rcs", "batch.a", "main.o", "init.o"][..],
        &["rcs", "external.a", "unused.o"],
    ] {
        let out = Command::new("ar")
            .current_dir(driver.0.path())
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    }
    let external = driver.path("external.a");
    for cc in ["/usr/bin/gcc", "/usr/bin/clang"] {
        driver.success(&[cc, "link", "batch.a", "app", external.to_str().unwrap()]);
        assert!(
            child::output(&mut Command::new(driver.path("app")))
                .status
                .success()
        );
        fs::remove_file(driver.path("app")).unwrap();
    }
}

// Simulate a tool that wrote a partial result or failed after producing valid bytes.
#[test]
fn tool_success_and_complete_compatible_elf_bytes_are_both_required() {
    let driver = Driver::new();
    fs::write(
        driver.path("tool.c"),
        r#"
        #include <stdio.h>
        #include <stdlib.h>
        #include <unistd.h>
        int main(void) {
            if (getenv("LD_RUN_PATH") || !getenv("TMPDIR")) return 3;
            FILE *in = fopen("reply", "rb");
            if (!in) return 4;
            int c;
            while ((c = fgetc(in)) != EOF) putchar(c);
            return access("fail", F_OK) == 0;
        }
    "#,
    )
    .unwrap();
    driver.success(&["", "compile", "tool.c", "tool.o"]);
    driver.success(&["", "link", "tool.o", "fake compiler"]);
    let path = driver.path("fake compiler");
    let cc = path.to_str().unwrap();
    let link = [cc, "link", "tool.o", "rejected"];
    let compile = [cc, "compile", "tool.c", "rejected"];
    let obj = fs::read(driver.path("tool.o")).unwrap();
    let image = fs::read(&path).unwrap();
    let reply = driver.path("reply");
    fs::write(&reply, &image).unwrap();
    driver.success(&[cc, "link", "tool.o", "copy"]);
    assert_eq!(fs::read(driver.path("copy")).unwrap(), image);
    fs::write(driver.path("fail"), "").unwrap();
    driver.reject(&link, "C linker failed");
    fs::write(&reply, &obj).unwrap();
    driver.reject(&compile, "C compiler failed");
    fs::remove_file(driver.path("fail")).unwrap();
    driver.reject(&link, "executable ELF");
    fs::write(&reply, &image[..image.len() - 1]).unwrap();
    driver.reject(&link, "range");
    for (offset, reason) in [(18, "executable ELF"), (24, "entry"), (32, "range")] {
        let mut broken = image.clone();
        broken[offset..offset + 8].fill(0xff);
        fs::write(&reply, broken).unwrap();
        driver.reject(&link, reason);
    }
}

#[test]
fn a_freestanding_library_needs_a_defined_function_and_cannot_import_weak_symbols() {
    let driver = Driver::new();
    fs::write(driver.path("empty.c"), "extern int declaration(void);").unwrap();
    fs::write(
        driver.path("weak.c"),
        "extern int optional(void) __attribute__((weak)); int f(void) {return optional();}",
    )
    .unwrap();
    for cc in ["/usr/bin/gcc", "/usr/bin/clang"] {
        driver.reject(&[cc, "bare", "empty.c", "empty.o"], "exported function");
        driver.reject(&[cc, "bare", "weak.c", "weak.o"], "undefined symbol");
    }
}

#[path = "bootstrap_cc/dynamic.rs"]
mod dynamic;
