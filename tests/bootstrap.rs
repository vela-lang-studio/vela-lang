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
        self.reject_bytes(source.as_bytes(), reason);
    }

    fn reject_bytes(&self, source: &[u8], reason: &str) {
        let out = self.run("stage1", source);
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

    let output = session.program(include_str!("../examples/count.vela"), b"");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"42\n");
    let output = session.program(
        "fn main(){
        let mut i=0;
        while i<1 invariant i>=0; invariant i==0; {i=i+1;}
        return;
    }",
        b"",
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("loop invariant failed"));
    session.reject(
        "fn main(){while true invariant io::read()>0; {} return;}",
        "calls are not allowed",
    );

    let output = session.program(include_str!("../examples/verified/clamp.vela"), b"");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"42\n");
    let output = session.program(
        "fn test(x:bool)->i64 ensures result>0; {
            if x {return 0;} return 1;
        }
        fn main()->i64 {return test(true);}",
        b"",
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("postcondition failed"));
    session.reject("fn main() ensures result; {return;}", "expected identifier");
    session.reject(
        "fn main() ensures ok; {let ok=true; return;}",
        "unknown local",
    );

    let output = session.program(
        "fn f(x:i64)->i64 requires x>0; {return 1/x;}
        fn main()->i64 {return f(0);}",
        b"",
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("precondition failed"));
    session.reject(
        "fn main() requires io::read()>0; {return;}",
        "calls are not allowed",
    );
    session.reject("fn main() requires 1; {return;}", "expected boolean");
    #[cfg(target_os = "linux")]
    {
        let output = session.program("fn main(){io::print(123);return;}", b"");
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, b"123");
        let full = fs::OpenOptions::new()
            .write(true)
            .open("/dev/full")
            .unwrap();
        let flush = Command::new(session.0.join("program"))
            .stdout(full)
            .output()
            .unwrap();
        assert_eq!(flush.status.code(), Some(1), "{flush:?}");
        assert!(String::from_utf8_lossy(&flush.stderr).contains("output error"));
    }

    session.reject(
        "fn main(){
        let x=vec::new();
        while vec::len(&x)==0 {let y=x;}
        return;
    }",
        "previous iteration",
    );
    session.reject(
        "fn main()->i64{
        let mut x=vec::new(); let a=x;
        while false {x=vec::new();}
        return vec::len(&x);
    }",
        "moved vector",
    );
    session.reject(
        "fn consume(v:Vec<i64>)->bool{return false;}
        fn main()->i64 {let x=vec::new();assert true || consume(x);return vec::len(&x);}",
        "moved vector",
    );
    let output = session.program(
        "fn main()->i64 {
        let mut x=vec::new();let mut i=0;
        while i<2 {let moved=x;x=vec::new();vec::push(&mut x,i);i=i+1;}
        return vec::get(&x,0);
    }",
        b"",
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"1\n");

    let output = session.program(
        "fn select(a:Vec<i64>, b:bool)->Vec<i64> {
            if b { return a; }
            let mut t=a;
            vec::push(&mut t, 1);
            return t;
        }
        fn main()->i64 {
            let mut x=select(vec::new(), false);
            if vec::len(&x)==1 { let p=x; x=select(p,true); }
            else { let p=x; x=select(p,false); }
            return vec::len(&x);
        }",
        b"",
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"1\n");
    session.reject(
        "fn main()->i64 {
        let mut x=vec::new(); if true {let p=x;} else {x=vec::new();} return vec::len(&x);
    }",
        "moved vector",
    );

    let output = session.program(
        "fn append(xs:&mut Vec<i64>, n:i64) {
            vec::push(xs,n); vec::set(xs,0,n+1); return;
        }
        fn size(xs:Vec<i64>)->i64 {return vec::len(&xs);}
        fn main()->i64 {
            let mut x:Vec<i64>=vec::new();
            append(&mut x,40);
            let mut y=x;
            x=vec::new();
            append(&mut x,0);
            return vec::pop(&mut y) + size(x);
        }",
        b"",
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"42\n");
    session.reject(
        "fn main(){let x=vec::new();let y=x;let z=x;return;}",
        "moved vector",
    );
    session.reject(
        "fn main(){let x=vec::new();let y=&x;return;}",
        "store a borrow",
    );
    session.reject(
        "fn bad(x:&Vec<i64>)->&Vec<i64>{return x;} fn main(){return;}",
        "return a borrow",
    );
    session.reject(
        "fn main(){let x=vec::new();vec::push(&mut x,0);return;}",
        "mutable vector",
    );
    session.reject(
        "fn main(){let mut x=vec::new();vec::push(&mut x,vec::len(&x));return;}",
        "conflicting borrow",
    );
    session.reject(
        "fn f(x:&Vec<i64>,y:Vec<i64>){return;}
        fn main(){let x=vec::new();f(&x,x);return;}",
        "conflicting borrow",
    );

    let bytes = [0, 255, 128, 2, 17, 0, 41, 12, 255, 4, 2, 3, 4, 5, 6, 7, 8];
    let output = session.program(include_str!("../examples/bytes.vela"), &bytes);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, bytes.into_iter().rev().collect::<Vec<_>>());
    for bytes in [
        b"\xc0\x80".as_slice(),
        b"\xed\xa0\x80",
        b"\xf4\x90\x80\x80",
        b"\xf0",
        b"\x80",
    ] {
        let mut source = b"fn main(){return;} // ".to_vec();
        source.extend(bytes);
        session.reject_bytes(&source, "invalid UTF-8");
    }

    let output = session.program(
        r#"
        fn message()->str { return "π\0\n\r\t\"\\} //"; }
        fn echo(text_value:str) {
            io::println(text_value);
            io::println(text::len(text_value));
            io::print(text::byte(text_value, 1));
            return;
        }
        fn main(){echo(message()); return;}"#,
        b"",
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, "π\0\n\r\t\"\\} //\n12\n128".as_bytes());
    session.reject(
        r#"fn main(){io::print("\q"); return;}"#,
        "unknown string escape",
    );
    session.reject(r#"fn main(){io::print("); return;}"#, "unterminated string");
    session.reject(
        r#"fn main(){assert "a" == "a"; return;}"#,
        "invalid comparison",
    );

    let output = session.program(
        "fn pair(a:i64,b:i64)->i64 {
            io::write(b); io::write(a); return a*10+b;
        }
        fn main(){
            io::print(pair(io::read(), io::read()));
            io::println(io::read());
            return;
        }",
        b"AB",
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"BA716-1\n");
    session.reject("fn main(){io::print(true);return;}", "invalid arguments");
    session.reject("fn main(){io::write();return;}", "invalid arguments");
    session.reject("fn main(){io::bad();return;}", "unknown builtin");

    let output = session.program(
        "fn require(x:i64){assert x>0; return;}
        fn main(){ require(1); require(-1); return; }",
        b"",
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("assertion failed"));
    session.reject("fn main(){assert 0;return;}", "expected boolean");
    session.reject("fn main()->i64{main();return 0;}", "unused value");

    let output = session.program(
        "fn odd(x:i64)->bool {
        if x == 0 { return false; } else {return !odd(x - 1);}
    }
    fn main()->i64 {
        let mut n=1;
        let mut total=0;
        while n <= 7 {
            if odd(n) { let part=n; total=total+part; }
            else { let part=2*n; total=total-part; }
            n=n+1;
        }
        return total;
    }",
        b"",
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"-8\n");
    session.reject("fn main(){ if true { return; } }", "explicit return");
    session.reject("fn main(){ while true { return; } }", "explicit return");
    session.reject("fn main(){ if 1 { return; } return; }", "expected boolean");
    session.reject(
        "fn main()->i64{ if true {let x=1;} return x; }",
        "unknown local",
    );
    session.reject(
        "fn main(){ let x=2; if true {let x=1;} return; }",
        "duplicate local",
    );
    session.reject(
        "fn main(){ if true {return;} else {return;} return;}",
        "unreachable",
    );
    session.reject(
        &format!(
            "fn main(){{{}return;{}}}",
            "if true {".repeat(65),
            "}".repeat(65)
        ),
        "block nesting",
    );

    let output = session.program(
        "fn main()->i64 {
        let mut n:i64=3;
        let step=2;
        n=n*step;
        return n;
    }",
        b"",
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"6\n");
    session.reject("fn main(){let x=2; x=3; return;}", "immutable");
    session.reject("fn main(){let mut x=1; x=true; return;}", "assignment type");
    session.reject("fn main(){let x:i64=false; return;}", "binding type");
    session.reject("fn main(){let x=main(); return;}", "cannot bind");
    session.reject("fn main(){return; let x=1;}", "unreachable");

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
