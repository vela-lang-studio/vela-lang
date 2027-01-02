#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use tempfile::TempDir;

#[path = "bootstrap_object/abi.rs"]
mod abi;
#[path = "bootstrap_object/buffers.rs"]
mod buffers;
#[path = "support/child.rs"]
mod child;
#[path = "bootstrap_object/codegen.rs"]
mod codegen;
#[path = "bootstrap_object/division.rs"]
mod division;
#[path = "support/linked_image.rs"]
mod linked_image;
#[path = "bootstrap_object/linking.rs"]
mod linking;

fn success(cmd: &mut Command) -> Vec<u8> {
    let result = child::output(cmd);
    assert!(result.status.success(), "{cmd:?}\n{result:?}");
    result.stdout
}

fn compiler() -> Command {
    Command::new(std::env::var_os("CC").unwrap_or_else(|| "cc".into()))
}

struct Session {
    work: TempDir,
}

impl Session {
    fn path(&self, name: &str) -> PathBuf {
        self.work.path().join(name)
    }

    fn invoke(&self, exe: &str, input: &[u8]) -> Output {
        let path = self.path("input");
        fs::write(&path, input).unwrap();
        child::output(
            Command::new(self.path(exe))
                .env("PATH", "/nonexistent")
                .stdin(Stdio::from(fs::File::open(path).unwrap())),
        )
    }

    fn bootstrap() -> Self {
        let session = Self {
            work: tempfile::tempdir().unwrap(),
        };
        let packed = success(&mut Command::new("scripts/bootstrap-native-source.py"));
        let source = String::from_utf8(packed).unwrap();
        let compiler = session.path("compiler.xeno");
        fs::write(&compiler, &source).unwrap();
        success(
            Command::new(env!("CARGO_BIN_EXE_xeno"))
                .arg("build")
                .arg(compiler)
                .arg("-o")
                .arg(session.path("stage1")),
        );
        let stream = include_str!("../bootstrap/cli/stream.xeno");
        assert!(source.contains(stream));
        let objects = source.replace(
            stream,
            "fn main(){let image=compile_object(read_source());publish_image(&image);return;}",
        );
        fs::write(session.path("objects.xeno"), &objects).unwrap();
        let stage2 = session.invoke("stage1", objects.as_bytes());
        fs::remove_file(session.path("stage1")).unwrap();
        assert!(stage2.status.success(), "{stage2:?}");
        let tool = session.path("xenoc-obj");
        fs::write(&tool, stage2.stdout).unwrap();
        fs::set_permissions(&tool, fs::Permissions::from_mode(0o700)).unwrap();
        session
    }

    fn object(&self, source: &str, name: &str) -> PathBuf {
        let output = self.invoke("xenoc-obj", source.as_bytes());
        assert!(output.status.success(), "{output:?}");
        assert!(output.stdout.starts_with(b"\x7fELF\x02\x01\x01"));
        assert_eq!(
            &output.stdout[16..20],
            &[1, 0, 62, 0],
            "expected x86-64 ET_REL"
        );
        let path = self.path(name);
        fs::write(&path, output.stdout).unwrap();
        path
    }

    fn client(&self, source: &str, client: &str) -> PathBuf {
        let obj = self.object(source, "unit.o");
        let header = xeno::compile(source).unwrap().c_header();
        fs::write(self.path("api.h"), header).unwrap();
        fs::write(
            self.path("client.c"),
            format!("#include \"api.h\"\n{client}"),
        )
        .unwrap();
        success(
            compiler()
                .args([
                    "-std=c11",
                    "-O3",
                    "-Wall",
                    "-Wextra",
                    "-Werror",
                    "-pedantic-errors",
                ])
                .arg(self.path("client.c"))
                .arg(&obj)
                .arg("-o")
                .arg(self.path("program")),
        );
        obj
    }

    fn link(&self, object: &Path, flags: &[&str]) {
        success(
            compiler()
                .args(flags)
                .arg(object)
                .arg("-o")
                .arg(self.path("program")),
        );
    }
}

fn ffi_example(session: &Session, name: &str) {
    let xeno = fs::read_to_string(format!("examples/ffi/{name}.xeno")).unwrap();
    let client = fs::read_to_string(format!("examples/ffi/{name}.c")).unwrap();
    session.client(
        &xeno,
        client
            .strip_prefix(&format!("#include \"{name}.h\""))
            .unwrap(),
    );
    let run = session.invoke("program", b"");
    assert!(run.status.success(), "{name}: {run:?}");
    assert!(
        run.stderr.is_empty() && run.stdout.is_empty(),
        "{name}: {run:?}"
    );
}

#[test]
fn linked_application_runs_after_self_hosted_compilation() {
    let session = Session::bootstrap();
    let object = session.object("fn main()->i64{return 42;}", "main.o");
    let sections = success(Command::new("readelf").args(["-SW"]).arg(&object));
    for name in [".text", ".symtab", ".strtab", ".note.GNU-stack"] {
        assert!(String::from_utf8_lossy(&sections).contains(name));
    }
    assert!(!String::from_utf8_lossy(&sections).contains(".bss"));
    for mode in ["-pie", "-no-pie", "-static"] {
        session.link(&object, &[mode]);
        let run = session.invoke("program", b"");
        assert!(run.status.success(), "{mode}: {run:?}");
        assert_eq!(run.stdout, b"42\n");
        assert!(run.stderr.is_empty());
    }
}

#[test]
fn linked_entry_preserves_arguments_and_returns_to_the_host() {
    let session = Session::bootstrap();
    let object = session.object(
        r#"fn main()->i64 {
        let path=env::arg(1);
        return env::count()+i64(vec::get(&path,1));
    }"#,
        "args.o",
    );
    session.link(&object, &["-pie"]);
    let run = success(Command::new(session.path("program")).args(["alpha", "A("]));
    assert_eq!(run, b"42\n");
}

#[test]
fn process_alone_keeps_the_entry_environment_in_an_application_object() {
    let session = Session::bootstrap();
    let object = session.object(
        r#"fn main()->i64 {
            let command="/usr/bin/printenv\0XENO_TEST\0";
            let mut args=vec::new(u8);
            let mut i=0;
            while i<text::len(command) {
                vec::push(&mut args,u8(text::byte(command,i)));
                i=i+1;
            }
            let input=vec::new(u8);
            let mut output=vec::new(u8);
            assert process::run_quiet(&args,&input,&mut output)==0;
            assert vec::len(&output)==2;
            return i64(vec::get(&output,0));
        }"#,
        "process.o",
    );
    for flag in ["-pie", "-no-pie", "-static"] {
        session.link(&object, &[flag]);
        let run = success(
            Command::new(session.path("program"))
                .env_clear()
                .env("XENO_TEST", "*"),
        );
        assert_eq!(run, b"42\n");
    }
}

#[test]
fn an_application_object_can_run_a_linked_image_without_an_argument_or_file_call() {
    let session = Session::bootstrap();
    let object = session.object(linked_image::RUNNER, "image.o");
    let image = linked_image::guest();
    let diagnostic = xeno::compile(
        "fn main()->i64{let mut a=vec::new(u8);vec::push(&mut a,u8(255));
         assert process::write_stderr(&a);return 42;}",
    )
    .unwrap()
    .emit_elf()
    .unwrap();
    for flag in ["-pie", "-no-pie", "-static"] {
        session.link(&object, &[flag]);
        let out = session.invoke("program", &image);
        assert!(out.status.success(), "{out:?}");
        assert_eq!(out.stdout, b"\xff-1\n0\n");
        assert!(out.stderr.is_empty(), "{out:?}");
        let out = session.invoke("program", &diagnostic);
        assert!(out.status.success(), "{out:?}");
        assert_eq!(out.stdout, b"42\n0\n");
        assert_eq!(out.stderr, b"\xff");
    }
}

#[test]
fn linked_object_compiler_reproduces_its_own_object_without_tools() {
    let session = Session::bootstrap();
    let source = fs::read_to_string(session.path("objects.xeno")).unwrap();
    let object = session.object(&source, "compiler.o");
    session.link(&object, &["-pie"]);
    let rebuilt = session.invoke("program", source.as_bytes());
    assert!(rebuilt.status.success(), "{rebuilt:?}");
    assert!(
        rebuilt.stdout == fs::read(&object).unwrap(),
        "object fixed point differs"
    );
    fs::write(&object, rebuilt.stdout).unwrap();
    session.link(&object, &["-static"]);
    let example = include_str!("../examples/verified/vector_window.xeno");
    let output = session.invoke("program", example.as_bytes());
    assert!(output.status.success(), "{output:?}");
    fs::write(&object, output.stdout).unwrap();
    session.link(&object, &["-pie"]);
    let run = session.invoke("program", b"");
    assert!(run.status.success(), "{run:?}");
    assert_eq!(run.stdout, b"42\n");
}

#[test]
fn callbacks_recover_program_arguments_when_the_host_uses_r12() {
    let session = Session::bootstrap();
    let app = session.object(
        r#"
        extern "C" fn call_back()->i64;
        pub extern "C" fn args_value()->i64 {
            if env::count()==0 {return -1;}
            let first=env::arg(0);
            return env::count()+i64(vec::get(&first,0));
        }
        fn main()->i64 {
            assert args_value()==42;
            return call_back();
        }"#,
        "args.o",
    );
    let relocs =
        String::from_utf8(success(Command::new("readelf").args(["-Wr"]).arg(&app))).unwrap();
    assert_eq!(relocs.matches("R_X86_64_PC32").count(), 2, "{relocs}");
    assert_eq!(relocs.matches(".bss - 4").count(), 2, "{relocs}");
    assert!(
        relocs.contains("R_X86_64_PLT32") && relocs.contains("call_back - 4"),
        "{relocs}"
    );
    // The ABI permits the host to reuse r12 between its own save and restore.
    let host = session.path("host.S");
    fs::write(
        &host,
        r#"
        .text
        .global call_back
        call_back:
            push %r12
            lea empty(%rip), %r12
            call args_value
            lea empty(%rip), %rcx
            cmp %rcx, %r12
            je saved
            mov $-2, %rax
        saved:
            pop %r12
            ret
        empty:
            .quad 0
        .section .note.GNU-stack,"",@progbits
        "#,
    )
    .unwrap();
    for flag in ["-pie", "-no-pie", "-static"] {
        session.link(&app, &[flag, host.to_str().unwrap()]);
        let run = success(Command::new(session.path("program")).args(["(", "extra"]));
        assert_eq!(run, b"42\n");
    }
}

#[test]
fn host_arguments_survive_nested_calls_with_hidden_results_and_buffers() {
    let session = Session::bootstrap();
    let app = session.object(
        r#"
        pub struct Packet { data:[u8;17] }
        extern "C" fn call_back()->i64;
        pub extern "C" fn receive(#[ptr_len] out:&mut [u8], #[ptr_len] input:&[u8])->Packet {
            let arg=env::arg(0);
            out[1]=vec::get(&arg,0);
            let mut result_buffer=Packet { data:[u8(0);17] };
            result_buffer.data[16]=out[1]+input[0];
            return result_buffer;
        }
        fn main()->i64 {return call_back()+env::count();}"#,
        "args.o",
    );
    let host = session.path("host.c");
    fs::write(
        &host,
        r#"
        #include <stdint.h>
        #include <stddef.h>
        struct Packet { uint8_t data[17]; };
        extern struct Packet receive(uint8_t *,size_t,const uint8_t *,size_t);
        int64_t call_back(void) {
            uint8_t out[3]={0};
            uint8_t in[1]={1};
            struct Packet p=receive(out,3,in,1);
            if (out[1]!=40) return -1;
            return p.data[16];
        }"#,
    )
    .unwrap();
    session.link(&app, &["-pie", host.to_str().unwrap()]);
    let run = success(Command::new(session.path("program")).arg("("));
    assert_eq!(run, b"42\n");
    let err = session.invoke("program", b"");
    assert_eq!(err.status.code(), Some(1), "{err:?}");
    assert!(String::from_utf8_lossy(&err.stderr).contains("argument index out of bounds"));
}

#[test]
fn linked_locks_need_program_state_even_without_arguments() {
    let session = Session::bootstrap();
    let object = session.object(
        "fn main()->i64 {
            let mut path=vec::new(u8);
            vec::push(&mut path,u8(46));
            assert fs::lock(&path,false);
            assert !fs::lock(&path,true);
            assert fs::unlock();
            return 42;
        }",
        "locks.o",
    );
    session.link(&object, &["-pie"]);
    assert_eq!(
        success(Command::new(session.path("program")).current_dir(session.path("."))),
        b"42\n"
    );
}
