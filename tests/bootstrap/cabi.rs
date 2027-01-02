use super::{Format, Session};
use std::fs;
use std::process::Command;

fn compiler() -> Command {
    let mut cc = Command::new(std::env::var_os("CC").unwrap_or_else(|| "cc".into()));
    cc.args(["-std=c11", "-O3", "-Werror=sign-compare"]);
    cc
}

fn invoke(cmd: &mut Command) {
    let out = cmd.output().unwrap();
    assert!(out.status.success(), "{cmd:?}\n{out:?}");
}

fn emit(session: &Session, source: &str) -> std::path::PathBuf {
    let output = session.run("stage2", source.as_bytes());
    assert!(output.status.success(), "{output:?}");
    let c = session.work.path().join("generated.c");
    fs::write(&c, output.stdout).unwrap();
    c
}

fn expect_output(session: &Session, expected: &[u8]) {
    let out = session.run("program", b"");
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, expected);
    assert!(out.stderr.is_empty(), "{out:?}");
}

const USE_HOST: &str = include_str!("../../examples/ffi/use_host.xeno");

#[test]
fn self_hosted_c_links_with_host_code() {
    let session = Session::bootstrap(Format::C);
    let generated = emit(&session, USE_HOST);
    invoke(
        compiler()
            .arg("-Isrc/native")
            .arg(generated)
            .arg("examples/ffi/host.c")
            .arg("-o")
            .arg(session.work.path().join("program")),
    );
    expect_output(&session, b"42\n");
    shared_math(&session);
    scalar_calls(&session);
    checked_exports(&session);
    record_calls(&session);
    super::modules::c_symbols(&session);
    reject_invalid_declarations(&session);
}

// The object must build independently. Also check its declarations against
// the header used by the external client in the same translation unit.
fn link_client(session: &Session, source: &str, client: &str) {
    let generated = emit(session, source);
    let dir = session.work.path();
    let header = xeno::compile(source).unwrap().c_header();
    fs::write(dir.join("api.h"), &header).unwrap();
    fs::write(
        dir.join("client.c"),
        format!("#include \"api.h\"\n{client}"),
    )
    .unwrap();
    invoke(
        compiler()
            .args(["-Isrc/native", "-fsyntax-only", "-include"])
            .arg(dir.join("api.h"))
            .arg(&generated),
    );
    invoke(
        compiler()
            .args(["-Isrc/native", "-fPIC", "-c"])
            .arg(generated)
            .arg("-o")
            .arg(dir.join("unit.o")),
    );
    invoke(
        compiler()
            .args(["-pedantic-errors", "-Wall", "-Wextra", "-Werror"])
            .arg(dir.join("client.c"))
            .arg(dir.join("unit.o"))
            .arg("-o")
            .arg(dir.join("program")),
    );
}

fn link_example(session: &Session, name: &str) {
    let source = fs::read_to_string(format!("examples/ffi/{name}.xeno")).unwrap();
    let client = fs::read_to_string(format!("examples/ffi/{name}.c")).unwrap();
    let body = client
        .strip_prefix(&format!("#include \"{name}.h\""))
        .unwrap();
    link_client(session, &source, body);
    expect_output(session, b"");
}

fn record_calls(session: &Session) {
    for (source, reason) in [
        (
            r#"struct Hidden{x:i64} extern "C" fn consume(a:Hidden);"#,
            "C ABI requires a public struct",
        ),
        (
            r#"struct Hidden{x:i64} pub extern "C" fn export(a:Hidden){return;}"#,
            "public signature uses a private struct",
        ),
        (
            r#"pub struct switch{x:i64} extern "C" fn load()->switch;"#,
            "reserved C symbol",
        ),
        (
            r#"pub struct Inner{printf:u8} pub struct Outer{a:Inner} extern "C" fn load()->Outer;"#,
            "reserved C symbol",
        ),
    ] {
        session.reject_at_seed_offset(source, reason);
    }
    for name in ["records", "arrays", "header"] {
        link_example(session, name);
    }
    // A public tag may look like a hidden tag or a field number.
    let src = r#"struct Hidden { x:u8 }
        pub struct r16 { m23:[u8;4096] }
        pub extern "C" fn echo_page(value:r16)->r16 {
            let id = Hidden{x:u8(42)};
            let mut copy=value;
            copy.m23[4095]=id.x;
            return copy;
        }"#;
    link_client(
        session,
        src,
        r#"
        int main(void){
            struct r16 before={{0}};
            for(size_t i=0;i<4096;i++) before.m23[i]=(uint8_t)i;
            struct r16 after=echo_page(before);
            for(size_t i=0;i<4095;i++) if(after.m23[i]!=(uint8_t)i) return 1;
            return after.m23[4095]!=42 || before.m23[4095]!=255;
        }
    "#,
    );
    expect_output(session, b"");
    reject_stale_header(session);
}

fn reject_stale_header(session: &Session) {
    let src = r#"pub struct Bits { w:u32, x:[u8;2] }
        pub extern "C" fn echo(value:Bits)->Bits { return value; }"#;
    let generated = emit(session, src);
    for (other, why) in [
        ("i8;2]", "field type"),
        ("u8;3]", "field type"),
        ("u8;2], more:u8", "field count"),
    ] {
        let stale = src.replace("u8;2]", other);
        let path = session.work.path().join("stale.h");
        fs::write(&path, xeno::compile(&stale).unwrap().c_header()).unwrap();
        let error = compiler()
            .args(["-Isrc/native", "-fsyntax-only", "-include"])
            .arg(path)
            .arg(&generated)
            .output()
            .unwrap();
        assert!(!error.status.success(), "{error:?}");
        assert!(
            String::from_utf8_lossy(&error.stderr).contains(why),
            "{error:?}"
        );
    }
}

fn scalar_calls(session: &Session) {
    use std::fmt::Write;
    let mut source = String::from(
        r#"
        extern "C" fn returned();
        extern "C" fn t0(x:i64)->i64;
        extern "C" fn f0(a:i8,b:u8,c:i16,d:u16,e:i32,f:u32,g:i64,h:u64);
        pub extern "C" fn x42(){
            returned();
            f0(i8(t0(1)),u8(t0(2)),i16(t0(3)),u16(t0(4)),i32(t0(5)),u32(t0(6)),t0(7),u64(t0(8)));
            return;
        }
        pub extern "C" fn INTact(x:i64)->i64 requires x>=0; ensures result==x; {
            if x==0 {return 0;}
            return 1+INTact(x-1);
        }
    "#,
    );
    let mut client = String::from(
        r#"
        #include <stdio.h>
        #include <stdlib.h>
        void returned(void){ putchar('A'); }
        int64_t t0(int64_t x){ putchar('0'+(int)x); return x; }
        void f0(int8_t a,uint8_t b,int16_t c,uint16_t d,int32_t e,uint32_t f,int64_t g,uint64_t h){
            if(a!=1||b!=2||c!=3||d!=4||e!=5||f!=6||g!=7||h!=8) abort();
            putchar('B');
        }
    "#,
    );
    let mut main = String::from("int main(void) { x42(); if(INTact(42)!=42) return 1;\n");
    for n in [8, 16, 32, 64] {
        for (prefix, c_prefix, bound) in [
            ("i", "int", format!("INT{n}_MIN")),
            ("u", "uint", format!("UINT{n}_MAX")),
        ] {
            let ty = format!("{prefix}{n}");
            let cty = format!("{c_prefix}{n}_t");
            writeln!(
                source,
                r#"extern "C" fn host_{ty}(x:{ty})->{ty};
                pub extern "C" fn bounce_{ty}(x:{ty})->{ty}{{return host_{ty}(x);}}"#
            )
            .unwrap();
            writeln!(
                client,
                "{cty} host_{ty}({cty} x){{ if(x!={bound}) abort(); return x; }}"
            )
            .unwrap();
            writeln!(main, "if(bounce_{ty}({bound})!={bound}) return 1;").unwrap();
        }
    }
    link_client(session, &source, &format!("{client}\n{main}return 0;}}"));
    expect_output(session, b"A12345678B");
}

fn checked_exports(session: &Session) {
    session.expect(
        r#"fn main()->i64{return inc(41);}
           pub extern "C" fn inc(x:i64)->i64{return x+1;}"#,
        b"",
        b"42\n",
    );
    let src = r#"
        extern "C" fn fire();
        pub extern "C" fn action(n:i64)->i64
        requires n>=1; ensures result==old(n);
        {fire(); return n-1;}
    "#;
    link_client(
        session,
        src,
        r#"#include <stdio.h>
        void fire(void){putchar('A');}
        int main(void){action(getchar()-'0'); return 0;}"#,
    );
    for (input, token, reason, stdout) in [
        (b"0", ">=", "precondition failed", ""),
        (b"1", "==", "postcondition failed", "A"),
    ] {
        let output = session.run("program", input);
        let offset = src.find(token).unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert_eq!(output.stdout, stdout.as_bytes());
        assert_eq!(
            output.stderr,
            format!("xeno: byte {offset}: {reason}\n").as_bytes()
        );
    }
}

fn reject_invalid_declarations(session: &Session) {
    for (source, reason) in [
        (r#"extern "C" fn dup(a:i8,a:u8);"#, "duplicate parameter"),
        (
            r#"pub extern "C" fn dup(a:i8,a:i8){return;}"#,
            "duplicate parameter",
        ),
        (r#"extern "other" fn wrong();"#, "expected \"C\""),
        (r#"extern "C" fn imported(){return;}"#, "expected ;"),
        (r#"extern "C" fn imported() requires true;;"#, "expected ;"),
        (r#"pub extern "C" fn exported();"#, "expected {"),
        (r#"extern "C" fn bad(x:bool);"#, "C ABI requires"),
        (r#"pub extern "C" fn bad(x:str){return;}"#, "C ABI requires"),
        (r#"extern "C" fn bad(x:Vec<i64>);"#, "C ABI requires"),
        (r#"extern "C" fn bad(x:&Vec<u8>);"#, "C ABI requires"),
        (r#"extern "C" fn bad(x:[i8;3]);"#, "C ABI requires"),
        (
            r#"pub extern "C" fn bad()->bool{return true;}"#,
            "C ABI requires",
        ),
        (r#"extern "C" fn bad()->str;"#, "C ABI requires"),
        (r#"extern "C" fn bad()->[i64;2];"#, "C ABI requires"),
    ] {
        session.reject_at_seed_offset(&format!("{source} fn main(){{return;}}"), reason);
    }
    for name in [
        "main",
        "_local",
        "xeno_rt_f0",
        "uint_fast32_t",
        "INT64_MAX",
        "SIZE_MAX",
        "printf",
        "wchar_t",
    ] {
        for code in [
            format!("extern \"C\" fn {name}(); fn main(){{return;}}"),
            format!("pub extern \"C\" fn {name}(){{return;}}"),
        ] {
            session.reject_at_seed_offset(&code, "reserved C symbol");
        }
    }
}

const MATH: &str = include_str!("../../examples/ffi/math.xeno");

fn shared_math(session: &Session) {
    let generated = emit(session, MATH);
    let dir = session.work.path();
    let object = dir.join("math.o");
    let library = dir.join("libxeno_math.so");
    fs::write(
        dir.join("xeno_math.h"),
        "#include <stdint.h>\nint64_t v_add(int64_t,int64_t);\n",
    )
    .unwrap();
    invoke(
        compiler()
            .args(["-Isrc/native", "-fPIC", "-c"])
            .arg(generated)
            .arg("-o")
            .arg(&object),
    );
    invoke(
        compiler()
            .args(["-shared", "-Wl,-z,defs"])
            .arg(&object)
            .arg("-o")
            .arg(&library),
    );
    invoke(
        compiler()
            .arg("-I")
            .arg(dir)
            .arg("examples/ffi/caller.c")
            .arg(library)
            .arg("-o")
            .arg(dir.join("program")),
    );
    expect_output(session, b"42\n");
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn direct_emitter_requires_linking_c_symbols() {
    let session = Session::bootstrap(Format::Elf);
    for code in [USE_HOST, MATH] {
        let pos = code.find("fn ").unwrap() + 3;
        session.reject_bytes(
            code.as_bytes(),
            &format!("#error byte {pos} C ABI requires the C emitter and a linker"),
        );
    }
}
