#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use tempfile::TempDir;

fn success(cmd: &mut Command) -> Vec<u8> {
    let result = cmd.output().unwrap();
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
        Command::new(self.path(exe))
            .env("PATH", "/nonexistent")
            .stdin(Stdio::from(fs::File::open(path).unwrap()))
            .output()
            .unwrap()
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

#[test]
fn linked_application_runs_after_self_hosted_compilation() {
    let session = Session::bootstrap();
    let object = session.object("fn main()->i64{return 42;}", "main.o");
    let sections = success(Command::new("readelf").args(["-SW"]).arg(&object));
    for name in [".text", ".symtab", ".strtab", ".note.GNU-stack"] {
        assert!(String::from_utf8_lossy(&sections).contains(name));
    }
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
