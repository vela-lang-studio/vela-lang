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

    session.reject(
        &format!(
            "fn main()->i64 {{return {}1{};}}",
            "(".repeat(130),
            ")".repeat(130)
        ),
        "expression complexity",
    );

    let output = session.program(
        "fn value(b:bool)->i64 { return 77; }
      fn main()->i64 {return value((!false == true || 1 / 0 != 0) && (4 < 3 && 1 % 0 >= 0));}",
        b"",
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"77\n");
    session.reject("fn main()->bool{return true;}", "main must");
    session.reject(
        "fn b()->bool{return true || 1;} fn main(){return;}",
        "expected boolean",
    );
    session.reject("fn main()->i64{return false;}", "return type mismatch");
    session.reject(
        "fn main()->i64{return f(42);} fn f(b:bool)->i64{return 0;}",
        "argument type mismatch",
    );

    session.reject(
        "fn u(){return;} fn main()->i64{return u() + 1;}",
        "expected integer operands",
    );
    for (expr, reason) in [
        ("9223372036854775807 + 1", "integer overflow"),
        ("-9223372036854775808 - 1", "integer overflow"),
        ("9223372036854775807 * 2", "integer overflow"),
        ("--9223372036854775808", "integer overflow"),
        ("-9223372036854775808 / -1", "integer overflow"),
        ("-9223372036854775808 % -1", "integer overflow"),
        ("123 / 0", "division by zero"),
        ("123 % 0", "division by zero"),
    ] {
        let output = session.program(&format!("fn main()->i64{{return {expr};}}"), b"");
        assert_eq!(output.status.code(), Some(1), "{expr} {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(reason),
            "{expr} {output:?}"
        );
    }

    let output = session.program("fn main()->i64 {return -009223372036854775808;}", b"");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"-9223372036854775808\n");
    session.reject(
        "fn main()->i64 {return 9223372036854775808;}",
        "integer out of range",
    );
    session.reject(
        "fn main()->i64 {return -9223372036854775809;}",
        "integer out of range",
    );

    let output = session.program(
        "fn main()->i64 {return 1 + (7 * 9 - 6) / -4 % 5 - -(1+3);}",
        b"",
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"1\n");

    session.reject("fn main() -> i64 { return missing; }", "unknown local");
    session.reject(
        "fn main() { return; } fn main(){return;}",
        "duplicate function",
    );
    session.reject(
        "fn main() { return; } fn f(a:i64,a:i64){return;}",
        "duplicate local",
    );
    session.reject(
        "fn main() -> i64 { return main(1); }",
        "wrong argument count",
    );
    session.reject(
        "fn return() { return; } fn main() {return;}",
        "expected identifier",
    );

    let output = session.program(
        "fn main() -> i64 { return first(first(23,1), 0); }
        fn first(x:i64,y:i64)->i64 { return x; }",
        b"",
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"23\n");

    let output = session.program("fn main(){ return; }", b"");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"");
    session.reject("fn main() { return }", "expected ;");
    session.reject("fn main() -> i64 { 1; }", "explicit return");
    session.reject("fn main() { }", "explicit return");
}
