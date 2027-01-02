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

#[test]
fn rela_offsets_symbol_links_and_displacements_must_fit_their_actual_target() {
    let s = Session::bootstrap();
    s.xeno_object(
        "entry.o",
        r#"extern "C" fn increment(n:i64)->i64; fn main()->i64{return increment(41);}"#,
    );
    s.c_object("host.o", "long increment(long n) {return n+1;}");
    let bytes = fs::read(s.path("entry.o")).unwrap();
    let word = |i: usize| u64::from_le_bytes(bytes[i..i + 8].try_into().unwrap()) as usize;
    let count = u16::from_le_bytes(bytes[60..62].try_into().unwrap()) as usize;
    let first = word(40);
    let section = (first..first + count * 64)
        .step_by(64)
        .find(|i| bytes[i + 4] == 4)
        .unwrap();
    let rela = word(section + 24);
    let text = first + (bytes[section + 44] as usize) * 64;
    let last = word(text + 32) - 1;
    for (at, change, reason) in [
        (section + 44, vec![0; 4], "invalid ELF relocation target"),
        (section + 40, vec![0; 4], "unsupported ELF relocation table"),
        (section + 56, vec![16], "unsupported ELF relocation table"),
        (section + 32, vec![8], "invalid ELF relocation table"),
        (rela, vec![255; 8], "invalid ELF relocation offset"),
        (
            rela,
            last.to_le_bytes().to_vec(),
            "invalid ELF relocation offset",
        ),
        (rela + 8, vec![1], "unsupported x86-64 relocation"),
        (rela + 12, vec![255; 4], "invalid relocation symbol index"),
        (
            rela + 16,
            i64::MAX.to_le_bytes().to_vec(),
            "unsupported relocation addend",
        ),
        (
            rela + 16,
            i64::from(i32::MAX).to_le_bytes().to_vec(),
            "relocation out of range",
        ),
    ] {
        let mut edited = bytes.clone();
        edited[at..at + change.len()].copy_from_slice(&change);
        fs::write(s.path("bad.o"), edited).unwrap();
        s.reject_image("exe", &["bad.o", "host.o"], reason);
    }
}

#[test]
fn data_objects_cannot_satisfy_function_calls() {
    let s = Session::bootstrap();
    s.c_object("data.o", "long answer;");
    s.c_object(
        "client.o",
        "long answer(void); int main(void) { return answer()!=42; }",
    );
    s.xeno_object(
        "program.o",
        r#"extern "C" fn answer()->i64;fn main()->i64{return answer();}"#,
    );
    for caller in ["program.o", "client.o"] {
        s.reject_image("exe", &[caller, "data.o"], "expected function 'answer'");
        s.reject_image("exe", &["data.o", caller], "expected function 'answer'");
    }
}

#[test]
fn exported_functions_must_start_inside_executable_sections() {
    let s = Session::bootstrap();
    s.xeno_object("entry.o", "fn main()->i64{return 42;}");
    let original = fs::read(s.path("entry.o")).unwrap();
    let word = |i: usize| u64::from_le_bytes(original[i..i + 8].try_into().unwrap());
    let first = word(40) as usize;
    let text = first + 64;
    let symbols = first + 128;
    let main = word(symbols + 24) as usize + 24;
    let mut end = word(text + 32).to_le_bytes().to_vec();
    end.extend_from_slice(&0_u64.to_le_bytes());
    for (at, change, reason) in [
        (text + 8, vec![2], "invalid ELF function section"),
        (main + 8, end, "invalid ELF function section"),
        (main, vec![0; 4], "empty ELF symbol name"),
    ] {
        let mut bytes = original.clone();
        bytes[at..at + change.len()].copy_from_slice(&change);
        fs::write(s.path("bad.o"), bytes).unwrap();
        s.reject_image("exe", &["bad.o"], reason);
    }
}
