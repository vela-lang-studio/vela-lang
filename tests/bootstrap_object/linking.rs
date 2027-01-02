use super::{Session, compiler, success};
use std::fs;
use std::process::Command;

#[test]
fn exported_scalar_links_from_static_and_shared_libraries() {
    let session = Session::bootstrap();
    let obj = session.object(include_str!("../../examples/ffi/math.xeno"), "math.o");
    let symbols = success(Command::new("nm").args(["-g", "--defined-only"]).arg(&obj));
    let globals = String::from_utf8(symbols).unwrap();
    assert_eq!(globals.lines().count(), 1, "{globals}");
    assert!(globals.ends_with(" T v_add\n"), "{globals}");
    let header = session.path("xeno_math.h");
    fs::write(
        header,
        "#include <stdint.h>\nint64_t v_add(int64_t,int64_t);\n",
    )
    .unwrap();
    let archive = session.path("libmath.a");
    success(Command::new("ar").arg("crsD").arg(&archive).arg(&obj));
    let shared = session.path("libmath.so");
    success(
        compiler()
            .args(["-shared", "-Wl,-z,defs,-z,text"])
            .arg(&obj)
            .arg("-o")
            .arg(&shared),
    );
    for library in [archive, shared] {
        success(
            compiler()
                .arg("-I")
                .arg(session.work.path())
                .arg("examples/ffi/caller.c")
                .arg(library)
                .arg("-o")
                .arg(session.path("program")),
        );
        let out = session.invoke("program", b"");
        assert!(out.status.success(), "{out:?}");
        assert_eq!(out.stdout, b"42\n");
    }
}

#[test]
fn library_host_access_is_rejected_at_the_builtin_without_object_bytes() {
    let session = Session::bootstrap();
    for expr in [
        "env::count()",
        "env::arg(0)",
        "process::run(&path,&path,&mut data)",
        "process::run_quiet(&path,&path,&mut data)",
        "process::run_image(&path,&path,&mut data)",
        "process::write_stderr(&path)",
        "fs::read(&path,&mut data)",
        "fs::list(&path,&mut data)",
        "fs::create(&path,&path,false)",
    ] {
        let source = format!(
            "pub extern \"C\" fn test_host(){{let path=vec::new(u8);let mut data=vec::new(u8);let y={expr};return;}}"
        );
        let offset = source.find(expr).unwrap();
        let err = session.invoke("xenoc-obj", source.as_bytes());
        assert_eq!(err.status.code(), Some(1), "{source}");
        assert_eq!(
            String::from_utf8(err.stdout).unwrap(),
            format!("\n#error byte {offset} host operations require an executable\n"),
            "{source}"
        );
    }
}

#[test]
fn called_imports_need_real_linker_resolution() {
    let session = Session::bootstrap();
    let src = include_str!("../../examples/ffi/use_host.xeno");
    let obj = session.object(&format!("extern \"C\" fn unused_symbol();\n{src}"), "app.o");
    let rel = String::from_utf8(success(Command::new("readelf").args(["-rW"]).arg(&obj))).unwrap();
    assert!(
        rel.contains("R_X86_64_PLT32") && rel.contains("c_add - 4"),
        "{rel}"
    );
    let undef = String::from_utf8(success(Command::new("nm").arg("-u").arg(&obj))).unwrap();
    assert_eq!(undef.trim(), "U c_add");
    let fail = compiler()
        .arg(&obj)
        .arg("-o")
        .arg(session.path("missing"))
        .output()
        .unwrap();
    assert!(!fail.status.success());
    assert!(String::from_utf8_lossy(&fail.stderr).contains("c_add"));
    for flag in ["-pie", "-static"] {
        session.link(&obj, &[flag, "examples/ffi/host.c"]);
        let out = session.invoke("program", b"");
        assert!(out.status.success(), "{out:?}");
        assert_eq!(out.stdout, b"42\n");
    }
}

#[test]
fn project_linker_selects_archive_members_and_resolves_shared_dependencies() {
    let session = Session::bootstrap();
    session.object(r#"pub extern "C" fn add(n:i64)->i64{return n+1;}"#, "add.o");
    session.object(
        r#"extern "C" fn missing();
        pub extern "C" fn never_called(){missing();return;}"#,
        "unused.o",
    );
    session.object(
        r#"extern "C" fn add(n:i64)->i64;
        pub extern "C" fn answer()->i64{return add(41);}"#,
        "api.o",
    );
    session.object(
        r#"extern "C" fn answer()->i64;
        fn main()->i64{return answer();}"#,
        "app.o",
    );
    let link = |kind: &str, name: &str, objects: &[&str]| {
        success(
            Command::new(env!("CARGO_BIN_EXE_xeno"))
                .current_dir(session.work.path())
                .args(["link", "--emit", kind, "-o", name])
                .args(objects),
        );
    };
    link("static", "libadd.a", &["add.o", "unused.o"]);
    link("exe", "from_archive", &["app.o", "api.o", "libadd.a"]);
    link("shared", "libadd.so", &["add.o"]);
    link("shared", "libapi.so", &["api.o", "libadd.so"]);
    link("exe", "from_shared", &["app.o", "libapi.so"]);
    for exe in ["from_archive", "from_shared"] {
        let out = session.invoke(exe, b"");
        assert!(out.status.success(), "{exe}: {out:?}");
        assert_eq!(out.stdout, b"42\n");
    }
}

#[test]
fn a_multi_package_object_keeps_xeno_names_private_and_exposes_only_c_symbols() {
    let session = Session::bootstrap();
    let base = r#"
        pub struct Data { value:i64 }
        extern "C" fn adjust(p:Data)->Data;
        pub fn call(p:Data)->Data{return adjust(p);}
    "#;
    let app = r#"
        struct Data { count:u8 }
        pub extern "C" fn next_value(p:base::Data)->base::Data{
            let inc=Data{count:u8(1)};
            let mut answer=base::call(p);
            answer.value=answer.value+i64(inc.count);
            return answer;
        }
        fn main()->i64{return next_value(base::Data{value:40}).value;}
    "#;
    let source = format!(
        "#!xeno-project-v1\n2\nbase {} 0\n{base}\napp {} 1 0\n{app}\n",
        base.len(),
        app.len()
    );
    let obj = session.object(&source, "project.o");
    let names = String::from_utf8(success(Command::new("nm").arg("-g").arg(&obj))).unwrap();
    assert_eq!(names.lines().count(), 3, "{names}");
    for name in ["U adjust", "T next_value", "T main"] {
        assert!(names.contains(name), "{names}");
    }
    let host = session.path("host.c");
    fs::write(
        &host,
        r#"
        #include <stdint.h>
        struct Data { int64_t value; };
        struct Data adjust(struct Data p){ p.value++; return p; }
    "#,
    )
    .unwrap();
    session.link(&obj, &["-pie", host.to_str().unwrap()]);
    let run = session.invoke("program", b"");
    assert!(run.status.success(), "{run:?}");
    assert_eq!(run.stdout, b"42\n");
}
