use super::Session;
use std::fmt::Write;
use std::fs;
use std::path::Path;
use xeno::project::{self, LockMode, Project};

fn bundle(project: &Project) -> String {
    let packages = project.packages();
    let mut input = format!("#!xeno-project-v1\n{}\n", packages.len());
    for p in packages {
        write!(
            input,
            "{} {} {}",
            p.name,
            p.source.len(),
            p.dependencies.len()
        )
        .unwrap();
        for dep in &p.dependencies {
            let i = packages.iter().position(|q| &q.name == dep).unwrap();
            write!(input, " {i}").unwrap();
        }
        write!(input, "\n{}\n", p.source).unwrap();
    }
    input
}

fn packages(base: &str, calc: &str, main: &str) -> Project {
    let tmp = tempfile::tempdir().unwrap();
    for (name, deps, source) in [
        ("base", "", base),
        ("calc", "base = { path = '../base' }", calc),
        ("app", "calc = { path = 'calc' }", main),
    ] {
        let (dir, entry) = if name == "app" {
            (tmp.path().to_owned(), "main")
        } else {
            (tmp.path().join(name), "lib")
        };
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(
            dir.join("Xeno.toml"),
            format!("[package]\nname='{name}'\nversion='1.0.0'\n[dependencies]\n{deps}\n"),
        )
        .unwrap();
        fs::write(dir.join(format!("src/{entry}.xeno")), source).unwrap();
    }
    project::resolve(&tmp.path().join("Xeno.toml"), LockMode::Default).unwrap()
}

fn run(session: &Session, project: &Project, input: &[u8]) -> std::process::Output {
    let source = bundle(project);
    let program = project
        .compile()
        .unwrap_or_else(|err| panic!("{}", project.render(&err)));
    let output = session.run("stage2", source.as_bytes());
    assert!(output.status.success(), "{output:?}");
    session.install(&output.stdout, "program");
    session.compare(&source, &program, input)
}

fn reject(session: &Session, project: &Project, why: &str) {
    let pos = project.compile().unwrap_err().offset.unwrap();
    session.reject_bytes(
        bundle(project).as_bytes(),
        &format!("#error byte {pos} {why}"),
    );
}

pub(super) fn c_symbols(session: &Session) {
    let separate = packages(
        r#"pub extern "C" fn Aa()->i64{return 40;}"#,
        r#"pub extern "C" fn BB()->i64{return base::Aa()+2;}"#,
        "fn main()->i64{return calc::BB();}",
    );
    assert_eq!(run(session, &separate, b"").stdout, b"42\n");
    reject(
        session,
        &packages(
            r#"pub extern "C" fn Aa()->i64{return 40;}"#,
            r#"extern "C" fn BB(); extern "C" fn Aa();"#,
            "fn main(){return;}",
        ),
        "duplicate C symbol",
    );
    for first in [
        r#"extern "C" fn shared();"#,
        r#"pub extern "C" fn shared(){return;}"#,
    ] {
        for second in [
            r#"extern "C" fn shared();"#,
            r#"pub extern "C" fn shared(){return;}"#,
        ] {
            reject(
                session,
                &packages(first, second, "fn main(){return;}"),
                "duplicate C symbol",
            );
        }
    }
    let project = packages(
        r#"pub extern "C" fn shared(){return;}"#,
        "fn shared(){return;}",
        "fn helper(){return;}",
    );
    session.reject_bytes(bundle(&project).as_bytes(), "missing main");

    let base = r#"pub struct Data { x:i64 }
        pub extern "C" fn plus(a:Data)->i64 { return a.x + 1; }"#;
    let ordinary = r#"pub struct Data { y:u8 }
        pub extern "C" fn call(a:base::Data)->i64 {
            let other = Data{y:u8(1)};
            return base::plus(a)+i64(other.y);
        }
        pub fn answer()->i64{return call(base::Data{x:40});}"#;
    let root = "fn main()->i64{return calc::answer();}";
    assert_eq!(
        run(session, &packages(base, ordinary, root), b"").stdout,
        b"42\n"
    );
    let conflict = r#"pub struct Data { y:u8 }
        pub struct Boxed { nested:Data }
        pub extern "C" fn call(a:Boxed)->i64 { return i64(a.nested.y); }"#;
    reject(
        session,
        &packages(base, conflict, "fn main(){return;}"),
        "duplicate C struct tag",
    );
}

pub(super) fn check(session: &Session) {
    let offline =
        project::resolve(Path::new("examples/offline/Xeno.toml"), LockMode::Locked).unwrap();
    assert_eq!(run(session, &offline, b"").stdout, b"42\n");
    let base =
        "pub fn value()->i64{return helper();} fn helper()->i64{return math::min(42,21);} // 末尾";
    let calc = "pub fn value()->i64{return base::value()+helper();}fn helper()->i64{return 20;}";
    let main = "fn helper()->i64{return 1;} fn main()->i64{return calc::value()+helper();}";
    assert_eq!(
        run(session, &packages(base, calc, main), b"").stdout,
        b"42\n"
    );

    // Library failures retain their position even after UTF-8 comments and an unterminated last line.
    for (unit, reason) in [
        (
            "pub fn value()->i64{let n=1;return n/(n-1);}",
            "division by zero",
        ),
        (
            "pub fn value()->i64{return mem::align_up(7,3);}",
            "precondition failed",
        ),
    ] {
        let result = run(session, &packages(base, unit, main), b"");
        assert_eq!(result.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&result.stderr).contains(reason));
    }
    for (lib, middle, root, why) in [
        (
            base,
            calc,
            "fn main()->i64{return base::value();}",
            "not a direct dependency",
        ),
        (
            base,
            calc,
            "fn main()->i64{return calc::helper();}",
            "private function",
        ),
        (
            base,
            calc,
            "fn main()->i64{return calc::missing();}",
            "unknown function",
        ),
        (
            base,
            calc,
            "fn main()->i64{return value();}",
            "unknown function",
        ),
        (base, calc, "", "missing main"),
        (
            base,
            "fn main(){return;}",
            main,
            "a library cannot define main",
        ),
        (
            base,
            "fn f(){return;} fn f(){return;}",
            main,
            "duplicate function",
        ),
        (base, "fn f(){return;", main, "expected }"),
        (
            base,
            "pub fn value()->i64{return 1;} fn unused(){let x=\"计算\"; absent(); return;}",
            main,
            "unknown function",
        ),
        (
            base,
            "pub fn value()->i64{return base::helper();}",
            main,
            "private function",
        ),
        (
            base,
            "pub fn value()->i64{return app::helper();}",
            main,
            "not a direct dependency",
        ),
        ("", calc, main, "expected a function"),
    ] {
        reject(session, &packages(lib, middle, root), why);
    }
    function_namespaces(session);
    record_namespaces(session);
    record_errors(session);
    record_visibility(session);
    malformed_inputs(session);
}

fn function_namespaces(session: &Session) {
    let base = "pub fn Aa(n:i64)->i64{if n==0{return 30;}return BB(n-1);}
                fn BB(n:i64)->i64{if n==0{return 34;}return Aa(n-1);}";
    let calc = "pub fn BB()->i64{return base::Aa(3)+Aa()+Aa0();}
                fn Aa()->i64{return 3;}
                fn Aa0()->i64{return 4;}";
    let main = "fn main()->i64{return calc::BB()+math::clamp(Aa(),0,1);}
                fn Aa()->i64{return 9;}";
    assert_eq!(
        run(session, &packages(base, calc, main), b"").stdout,
        b"42\n"
    );
    reject(
        session,
        &packages(base, calc, "fn main()->i64{return calc::Aa();}"),
        "private function",
    );
    reject(
        session,
        &packages(base, &format!("{calc} fn BB(){{return;}}"), main),
        "duplicate function",
    );
}

fn record_namespaces(session: &Session) {
    let local = packages(
        "struct Item{n:u8} pub fn number()->i64{return i64(Item{n:u8(20)}.n);}",
        "struct Item{n:i16} pub fn number()->i64{return base::number()+i64(Item{n:i16(21)}.n);}",
        "struct Item{n:i64} fn main()->i64{return calc::number()+Item{n:1}.n;}",
    );
    assert_eq!(run(session, &local, b"").stdout, b"42\n");
    let types_only = packages(
        "pub struct Entry{n:u16}",
        "pub struct Word{m:u32}",
        "fn main()->i64{return 42;}",
    );
    assert_eq!(run(session, &types_only, b"").stdout, b"42\n");

    let signatures = packages(
        "pub struct Word{n:u16} pub fn make()->Word{return Word{n:u16(42)};}",
        "pub struct Envelope{code:base::Word,count:i64}
         fn wrap(code:base::Word)->Envelope{return Envelope{code:code,count:0};}
         pub fn make()->Envelope{return wrap(base::make());}",
        "fn main()->i64{
            let msg:calc::Envelope=calc::make();
            assert mem::size_of(calc::Envelope)==16;
            assert mem::align_of(calc::Envelope)==8;
            assert mem::offset_of(calc::Envelope,count)==8;
            assert mem::offset_of(calc::Envelope,code.n)==0;
            return i64(msg.code.n)+msg.count;
        }",
    );
    assert_eq!(run(session, &signatures, b"").stdout, b"42\n");

    let constructors = packages(
        "pub struct Code { n:u16, bytes:[u8;18] }",
        "pub struct Packet { code:base::Code, count:i64 }
         pub fn make(n:u8)->Packet ensures result.code.bytes[17]==n; {
             let code:base::Code=base::Code{bytes:[n;18],n:u16(40)};
             return Packet{code:code,count:0};
         }
         pub fn read(p:Packet)->i64 ensures result==i64(old(p.code.bytes[17])); {
             return i64(p.code.bytes[17]);
         }",
        "fn mark(n:i64)->i64{io::write(65);return n;}
         fn main()->i64{
             let input:calc::Packet=calc::make(u8(io::read()));
             let mut changed=calc::Packet{count:mark(input.count),code:input.code};
             changed.code.bytes[17]=u8(2);
             assert calc::read(input)==255;
             assert mem::size_of(calc::Packet)==32;
             return i64(changed.code.n)+calc::read(changed);
         }",
    );
    assert_eq!(run(session, &constructors, &[255]).stdout, b"A42\n");

    let loop_test = packages(
        "pub fn delta()->i64{return 1;}",
        "pub struct Value{n:i64}",
        "fn main()->i64{
             let Value=false;
             let mut i=40;
             while calc::Value{n:i}.n<42
               invariant calc::Value{n:i}.n<=42;
               decreases 42-i;
             {i=i+1;}
             while Value {}
             return i;
         }",
    );
    assert_eq!(run(session, &loop_test, b"").stdout, b"42\n");
}

fn record_errors(session: &Session) {
    let base = "pub struct Token{n:u8}";
    let calc = "pub struct Token{n:u8} pub fn take(t:Token){return;}";
    let app = "struct Token{n:u8} fn main(){calc::take(Token{n:u8(1)});return;}";
    reject(
        session,
        &packages(base, calc, app),
        "expected calc::Token, found Token",
    );
    let private = "struct Token{n:u8}";
    reject(
        session,
        &packages(
            base,
            private,
            "fn main(){let t=calc::Token{n:u8(1)};return;}",
        ),
        "struct 'calc::Token' is private",
    );
}

fn record_visibility(session: &Session) {
    let base = "pub struct Token { n:u8 }";
    let calc = "pub struct Token { n:u8 }
        pub fn relay()->base::Token{return base::Token{n:u8(42)};}
        pub fn take(t:base::Token)->u8{return t.n;}";
    let app = "fn main()->i64{let got=calc::relay();return i64(calc::take(got));}";
    assert_eq!(
        run(session, &packages(base, calc, app), b"").stdout,
        b"42\n"
    );
    for (body, reason) in [
        ("let t=base::Token{n:u8(1)};", "not a direct dependency"),
        (
            "let t:base::Token=calc::relay();",
            "not a direct dependency",
        ),
        (
            "let t=mem::align_of(base::Token);",
            "not a direct dependency",
        ),
        ("let t:Token=calc::relay();", "expected type"),
        (
            "let t:calc::Token=calc::relay();",
            "expected calc::Token, found base::Token",
        ),
        (
            "let t=calc::take(calc::Token{n:u8(0)});",
            "expected base::Token, found calc::Token",
        ),
        (
            "let t=mem::size_of(calc::Missing);",
            "unknown struct 'calc::Missing'",
        ),
        (
            "let t=calc::Missing{n:0};",
            "unknown struct 'calc::Missing'",
        ),
        ("let t=calc::Token{};", "missing field 'n'"),
        (
            "let t=calc::Token{n:u8(1),n:u8(2)};",
            "duplicate field initializer",
        ),
        ("let t=calc::Token{n:0};", "field type mismatch"),
    ] {
        let main = format!("fn main(){{{body}return;}}");
        reject(session, &packages(base, calc, &main), reason);
    }

    let main = "fn main(){return;}";
    for (lib, middle, reason) in [
        (
            "struct Token{n:u8}",
            "pub struct Public{item:base::Token}",
            "struct 'base::Token' is private",
        ),
        (
            base,
            "struct Token{n:u8} pub struct Public{item:Token}",
            "public field uses a private struct",
        ),
        (
            base,
            "struct Token{n:u8} pub fn leak()->Token{return Token{n:u8(0)};}",
            "public signature uses a private struct",
        ),
        (
            base,
            "struct Token{n:u8} struct Token{m:i8}",
            "duplicate struct",
        ),
        (
            base,
            "fn unused(t:base::Other){return;}",
            "unknown struct 'base::Other'",
        ),
        (base, "fn unused(t:Token){return;}", "expected type"),
        (
            base,
            "fn unused(){let x:Token=base::Token{n:u8(0)};return;}",
            "expected type",
        ),
        (base, "struct Token{t:Token}", "expected type"),
    ] {
        reject(session, &packages(lib, middle, main), reason);
    }
}

fn malformed_inputs(session: &Session) {
    let app = "fn main(){return;}";
    for name in [
        "fs", "env", "process", "io", "text", "vec", "std", "math", "bytes", "mem", "fn", "u8",
    ] {
        let source = format!("#!xeno-project-v1\n1\n{name} {} 0\n{app}\n", app.len());
        session.reject_bytes(source.as_bytes(), "invalid package name");
    }
    for (header, why) in [
        ("0\n", "empty project"),
        ("1\nx 1 0\n", "truncated package source"),
        ("1\nx 0 1 0\n\n", "expected earlier dependency"),
        ("2\nx 0 0\n\nx 0 0\n\n", "duplicate package"),
        ("2\nx 0 0\n\ny 0 2 0 0\n\n", "duplicate dependency"),
        ("1\nx 0 0\n\n\n", "trailing project bytes"),
        ("1\nx 0 0\n", "expected project delimiter"),
        ("1\nx 0 0 \n\n", "expected project delimiter"),
        ("1\nx  0 0\n\n", "expected decimal project field"),
        ("1\nx 99999999999999999999 0\n", "project field too large"),
        ("1\nx -1 0\n", "expected decimal project field"),
    ] {
        let input = format!("#!xeno-project-v1\n{header}");
        session.reject_bytes(input.as_bytes(), why);
    }
    session.reject_bytes(
        b"#!xeno-project-v1\n1\nx 1 0\n\xff\n",
        "#error byte 0 invalid UTF-8",
    );
}
