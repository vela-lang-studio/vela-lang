use super::{Command, ENTRY, IMAGE_ENTRY, Session, fs, ok};

#[test]
fn a_native_linker_builds_a_standalone_position_independent_application() {
    let s = Session::bootstrap();
    s.xeno_object("main.o", "fn main()->i64{return 42;}");
    let built = s.link_image("exe", "app", &["main.o"]);
    assert!(built.status.success(), "{built:?}");
    let headers =
        String::from_utf8(ok(Command::new("readelf").arg("-lW").arg(s.path("app")))).unwrap();
    assert!(
        headers.contains("DYN") && headers.contains("GNU_STACK"),
        "{headers}"
    );
    assert!(
        !headers.contains("INTERP") && !headers.contains("DYNAMIC"),
        "{headers}"
    );
    assert!(!headers.contains("RWE"), "{headers}");
    let run = ok(Command::new(s.path("app")).env_clear());
    assert_eq!(run, b"42\n");
}

#[test]
fn the_native_linker_fixes_cross_object_calls_and_preserves_host_arguments() {
    let s = Session::bootstrap();
    s.xeno_object(
        "app.o",
        r#"
        extern "C" fn c_add(a:i64,b:i64)->i64;
        fn main()->i64 {
            let first=env::arg(0);
            return c_add(i64(vec::get(&first,0)),env::count());
        }"#,
    );
    s.c_object(
        "host.o",
        "#include <stdint.h>\nint64_t c_add(int64_t a,int64_t b){return a+b;}",
    );
    s.xeno_object(
        "host-xeno.o",
        r#"pub extern "C" fn c_add(a:i64,b:i64)->i64{return a+b;}"#,
    );
    for (output, names) in [
        ("app", ["app.o", "host.o"]),
        ("reverse", ["host-xeno.o", "app.o"]),
    ] {
        let built = s.link_image("exe", output, &names);
        assert!(built.status.success(), "{built:?}");
        let run = ok(Command::new(s.path(output))
            .env_clear()
            .args(["(", "second"]));
        assert_eq!(run, b"42\n");
    }
    for (names, reason) in [
        (&["app.o"][..], "undefined symbol 'c_add'"),
        (&["host.o"][..], "missing main"),
        (
            &["app.o", "host.o", "host-xeno.o"][..],
            "duplicate strong definition 'c_add'",
        ),
    ] {
        let failed = s.link_image("exe", "bad", names);
        assert_eq!(failed.status.code(), Some(1), "{names:?}");
        assert!(
            String::from_utf8_lossy(&failed.stdout).contains(reason),
            "{failed:?}"
        );
        assert!(!s.path("bad").exists());
    }
}

#[test]
fn the_linker_can_link_itself_and_an_object_emitting_driver_without_host_tools() {
    let s = Session::bootstrap();
    let linker = fs::read_to_string(s.path("link.xeno"))
        .unwrap()
        .replace(ENTRY, IMAGE_ENTRY);
    s.xeno_object("linker.o", &linker);
    let built = s.link_image("exe", "link2", &["linker.o"]);
    assert!(built.status.success(), "{built:?}");
    let run = |file: &str, args: &[&str]| {
        ok(Command::new(s.path(file))
            .env_clear()
            .current_dir(s.0.path())
            .args(args))
    };
    run("link2", &["exe", "link3", "linker.o"]);
    assert!(fs::read(s.path("link2")).unwrap() == fs::read(s.path("link3")).unwrap());
    let driver = fs::read_to_string(s.path("driver.xeno")).unwrap();
    s.xeno_object("driver.o", &driver);
    run("link3", &["exe", "driver2", "driver.o"]);
    run(
        "driver2",
        &["build", "driver.xeno", "--emit", "obj", "-o", "driver2.o"],
    );
    assert!(fs::read(s.path("driver.o")).unwrap() == fs::read(s.path("driver2.o")).unwrap());
    run("link3", &["exe", "driver3", "driver2.o"]);
    assert!(fs::read(s.path("driver2")).unwrap() == fs::read(s.path("driver3")).unwrap());
    fs::write(
        s.path("answer.xeno"),
        include_str!("../../examples/verified/vector_window.xeno"),
    )
    .unwrap();
    run(
        "driver3",
        &["build", "answer.xeno", "--emit", "obj", "-o", "answer.o"],
    );
    run("link3", &["exe", "answer", "answer.o"]);
    assert_eq!(run("answer", &[]), b"42\n");
}
