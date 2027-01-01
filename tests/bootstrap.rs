use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use vela::NativeTarget;

struct Session(PathBuf);

impl Drop for Session {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

impl Session {
    fn compile_c(&self, source: &[u8], binary: &str, optimization: &str) {
        let path = self.0.join("unit.c");
        fs::write(&path, source).unwrap();
        let output = Command::new(std::env::var_os("CC").unwrap_or_else(|| "cc".into()))
            .args(["-std=c11", "-I", "src/native", optimization])
            .arg(&path)
            .arg("-o")
            .arg(self.0.join(binary))
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }

    fn run(&self, binary: &str, input: &[u8]) -> Output {
        let path = self.0.join("input");
        fs::write(&path, input).unwrap();
        Command::new(self.0.join(binary))
            .stdin(Stdio::from(fs::File::open(path).unwrap()))
            .output()
            .unwrap()
    }

    fn program(&self, source: &str, input: &[u8]) -> Output {
        let c = self.run("stage1", source.as_bytes());
        assert!(c.status.success(), "{c:?}");
        self.compile_c(&c.stdout, "program", "-O3");
        self.run("program", input)
    }

    fn reject(&self, source: &str, reason: &str) {
        let out = self.run("stage1", source.as_bytes());
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(
            text.lines()
                .any(|line| line.starts_with("#error byte ") && line.contains(reason)),
            "{out:?}"
        );
    }
}

#[test]
fn compiles_independent_programs() {
    let dir = std::env::temp_dir().join(format!("vela-bootstrap-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let session = Session(dir);
    let file = "bootstrap/velac.vela";
    let source = fs::read_to_string(file).unwrap();
    let compiler = vela::compile(&source).unwrap_or_else(|d| panic!("{}", d.render(file, &source)));
    session.compile_c(
        &compiler
            .emit_c(NativeTarget::Executable)
            .unwrap()
            .into_bytes(),
        "stage1",
        "-O0",
    );

    let output = session.program("// answer\nfn main() -> i64 { return 0042; }", b"");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"42\n");

    let output = session.program("fn main(){ return; }", b"");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"");
    session.reject("fn main() { return }", "expected ;");
    session.reject("fn main() -> i64 { 1; }", "explicit return");
    session.reject("fn main() { }", "explicit return");
}
