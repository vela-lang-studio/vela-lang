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
    super::modules::c_symbols(&session);
    reject_invalid_declarations(&session);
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
            format!("extern \"C\" fn {name}(); fn main(){{}}"),
            format!("pub extern \"C\" fn {name}(){{}}"),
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
