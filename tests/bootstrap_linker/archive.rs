use super::{Command, Session, cc, fs, ok};

#[test]
fn an_indexed_archive_of_a_c_object_links_from_a_caller() {
    let s = Session::bootstrap();
    s.c_object("add.o", "int add(int a,int b){return a+b;}");
    let archive = s.run(&["add.o"]);
    assert!(archive.status.success(), "{archive:?}");
    assert!(archive.stdout.starts_with(b"!<arch>\n"));
    fs::write(s.path("libadd.a"), &archive.stdout).unwrap();
    let index = ok(Command::new("nm").arg("-s").arg(s.path("libadd.a")));
    assert!(String::from_utf8(index).unwrap().contains("add in add.o"));
    fs::write(
        s.path("client.c"),
        "int add(int,int);int main(void){return add(20,22)!=42;}",
    )
    .unwrap();
    ok(cc()
        .current_dir(s.0.path())
        .args(["client.c", "libadd.a", "-o", "client"]));
    ok(&mut Command::new(s.path("client")));
}

#[test]
fn mixed_name_lengths_preserve_member_order_and_lazy_extraction() {
    let s = Session::bootstrap();
    let members = [
        "start.o",
        "-long, unused member name.o",
        "with space.o",
        "résultat final N.o",
    ];
    for (name, source) in members.into_iter().zip([
        "int next(int);int start(int x){return next(x);}",
        "int missing(void);int spare(void){return missing();}",
        "int finish(int);int next(int x){return finish(x+1);}",
        "int finish(int x){return x+1;}",
    ]) {
        s.c_object(name, source);
    }
    let archive = s.run(&members);
    assert!(archive.status.success(), "{archive:?}");
    let lib = s.path("liball.a");
    fs::write(&lib, &archive.stdout).unwrap();
    let mut reference = Command::new("ar");
    reference
        .current_dir(s.0.path())
        .args(["crsD", "reference.a"]);
    for name in members {
        reference.arg(s.path(name));
    }
    ok(&mut reference);
    let expected = fs::read(s.path("reference.a")).unwrap();
    let mismatch = archive
        .stdout
        .iter()
        .zip(&expected)
        .position(|(a, b)| a != b);
    assert!(
        archive.stdout == expected,
        "first difference at {mismatch:?}"
    );
    let listing = ok(Command::new("ar").arg("t").arg(&lib));
    assert_eq!(
        String::from_utf8(listing).unwrap(),
        members.join("\n") + "\n"
    );
    for name in members {
        let actual = ok(Command::new("ar")
            .arg("p")
            .arg(&lib)
            .arg(format!("./{name}")));
        assert_eq!(actual, fs::read(s.path(name)).unwrap(), "{name}");
        fs::File::open(s.path(name))
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH)
            .unwrap();
    }
    assert_eq!(s.run(&members).stdout, archive.stdout);
    fs::write(
        s.path("client.c"),
        "int start(int);int main(void){return start(40)!=42;}",
    )
    .unwrap();
    ok(cc()
        .current_dir(s.0.path())
        .args(["client.c", "liball.a", "-o", "client"]));
    ok(&mut Command::new(s.path("client")));
}

#[test]
fn archive_names_are_unambiguous_and_valid_utf8_without_controls() {
    let s = Session::bootstrap();
    fs::create_dir(s.path("more")).unwrap();
    s.c_object("a.o", "int alpha(void){return 1;}");
    s.c_object("more/a.o", "int beta(void){return 2;}");
    s.reject(&["a.o", "more/a.o"], "duplicate archive member 'a.o'");
    for name in ["bad\nname.o", "other\u{7f}.o", "c1\u{82}.o"] {
        fs::copy(s.path("a.o"), s.path(name)).unwrap();
        s.reject(&[name], "invalid archive member name");
    }
    for name in [".o", "a.obj", "a.a", "a.so"] {
        fs::copy(s.path("a.o"), s.path(name)).unwrap();
        s.reject(&[name], "relocatable");
    }
}

#[test]
fn only_strong_definitions_conflict_and_undefined_symbols_stay_unindexed() {
    let s = Session::bootstrap();
    s.c_object("one.o", "int same(void){return 1;}");
    s.c_object("two.o", "int same(void){return 2;}");
    s.reject(
        &["one.o", "two.o"],
        "duplicate strong archive symbol 'same'",
    );
    for name in ["a.o", "b.o"] {
        s.c_object(
            name,
            r#"
        extern int missing(void);
        __attribute__((weak)) int same(void){return missing();}
        __attribute__((common)) int shared;
        "#,
        );
    }
    let archive = s.run(&["a.o", "b.o", "one.o"]);
    assert!(archive.status.success(), "{archive:?}");
    fs::write(s.path("lib.a"), archive.stdout).unwrap();
    let output = String::from_utf8(ok(Command::new("nm").arg("-s").arg(s.path("lib.a")))).unwrap();
    let index = output
        .split("\n\n")
        .find(|block| block.contains("Archive index"))
        .unwrap();
    assert_eq!(index.matches("same in ").count(), 3, "{index}");
    assert_eq!(index.matches("shared in ").count(), 2, "{index}");
    assert!(!index.contains("missing"), "{index}");
}

#[test]
fn malformed_table_and_member_extents_fail_before_an_archive_is_written() {
    let s = Session::bootstrap();
    s.c_object("valid.o", "int answer(void){return 42;}");
    let object = fs::read(s.path("valid.o")).unwrap();
    let get = |at| u64::from_le_bytes(object[at..at + 8].try_into().unwrap()) as usize;
    let sections = get(40);
    let count = u16::from_le_bytes(object[60..62].try_into().unwrap()) as usize;
    let section = |id| sections + id * 64;
    let find = |kind| {
        section(
            (1..count)
                .find(|&i| object[section(i) + 4] == kind)
                .unwrap(),
        )
    };
    let symbols = find(2);
    let text = find(1);
    let first = get(symbols + 24);
    let global = (first..first + get(symbols + 32))
        .step_by(24)
        .find(|i| object[i + 4] >> 4 == 1)
        .unwrap();
    for (at, bytes, reason) in [
        (16, vec![3], "relocatable"),
        (18, vec![183], "relocatable"),
        (40, vec![255; 8], "invalid link input range"),
        (60, vec![0; 2], "unsupported ELF section table"),
        (sections + 4, vec![1], "invalid ELF null section"),
        (text + 24, vec![255; 8], "invalid link input range"),
        (symbols + 32, vec![255; 8], "invalid link input range"),
        (symbols + 40, vec![255; 4], "invalid ELF section index"),
        (symbols + 56, vec![1], "invalid ELF symbol table"),
        (first + 24, vec![255; 4], "invalid link input range"),
        (global, vec![255; 4], "invalid link input range"),
        (global + 6, vec![255; 2], "invalid ELF section index"),
    ] {
        let mut input = object.clone();
        input[at..at + bytes.len()].copy_from_slice(&bytes);
        fs::write(s.path("bad.o"), input).unwrap();
        s.reject(&["bad.o"], reason);
    }
    for size in [0, 16, 63] {
        fs::write(s.path("short.o"), &object[..size]).unwrap();
        s.reject(&["short.o"], "relocatable");
    }
    s.reject(&[], "missing archive index");
}

#[test]
fn raw_non_utf8_member_names_are_rejected() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let s = Session::bootstrap();
    s.c_object("ok.o", "int ok(void){return 42;}");
    for bytes in [
        b"x\xff.o" as &[u8],
        b"x\xed\xa0\x80.o",
        b"x\xf4\x90\x80\x81.o",
        b"x\xc0\x80.o",
    ] {
        let path = s.0.path().join(OsStr::from_bytes(bytes));
        fs::copy(s.path("ok.o"), &path).unwrap();
        let failed = Command::new(s.path("link")).arg(path).output().unwrap();
        assert_eq!(failed.status.code(), Some(1));
        assert_eq!(failed.stdout, b"#error link invalid archive member name\n");
    }
}

#[test]
fn certified_and_bootstrapped_members_keep_their_bytes_and_link_in_both_directions() {
    let s = Session::bootstrap();
    let source = include_str!("../../proof/examples/successor.xeno");
    let proof = include_str!("../../proof/examples/successor.lean");
    let certified = xeno::certify(source, Some(proof)).unwrap();
    fs::write(s.path("inc.o"), &certified.object).unwrap();
    let library = s.link_image("shared", "libinc.so", &["inc.o"]);
    assert!(library.status.success(), "{library:?}");
    let code = |file: &str| {
        ok(Command::new("objcopy").current_dir(s.0.path()).args([
            "-O",
            "binary",
            "--only-section=.text",
            file,
            "/dev/stdout",
        ]))
    };
    let original = code("inc.o");
    assert!(!original.is_empty());
    assert_eq!(original, code("libinc.so"));
    s.xeno_object(
        "apply.o",
        r#"
        extern "C" fn successor(x:i64)->i64;
        extern "C" fn c_add(a:i64,b:i64)->i64;
        pub extern "C" fn apply(x:i64)->i64{return successor(c_add(x,1));}
    "#,
    );
    s.c_object("host.o", include_str!("../../examples/ffi/host.c"));
    let files = ["inc.o", "host.o", "apply.o"];
    let archive = s.run(&files);
    assert!(archive.status.success(), "{archive:?}");
    fs::write(s.path("liball.a"), archive.stdout).unwrap();
    for name in files {
        let recovered = ok(Command::new("ar")
            .arg("p")
            .arg(s.path("liball.a"))
            .arg(name));
        assert_eq!(recovered, fs::read(s.path(name)).unwrap());
        if name == "inc.o" {
            xeno::check_certificate(source, &recovered, Some(proof)).unwrap();
        }
        fs::remove_file(s.path(name)).unwrap();
    }
    fs::write(
        s.path("client.c"),
        "#include <stdint.h>\nint64_t apply(int64_t);int main(void){return apply(40)!=42;}",
    )
    .unwrap();
    ok(cc()
        .current_dir(s.0.path())
        .args(["client.c", "liball.a", "-o", "client"]));
    ok(&mut Command::new(s.path("client")));
    s.xeno_object(
        "app.o",
        r#"extern "C" fn apply(x:i64)->i64;fn main()->i64{return apply(40);}"#,
    );
    ok(cc()
        .current_dir(s.0.path())
        .args(["app.o", "liball.a", "-o", "app"]));
    assert_eq!(ok(&mut Command::new(s.path("app"))), b"42\n");
}

#[test]
fn archive_extraction_follows_new_references_and_skips_unused_unresolved_members() {
    let s = Session::bootstrap();
    s.c_object(
        "finish.o",
        "#include <stdint.h>\nint64_t finish(int64_t n){return n+1;}",
    );
    let unused = "unused and unresolved.o";
    s.xeno_object(
        unused,
        r#"extern "C" fn missing();pub extern "C" fn unused(){missing();return;}"#,
    );
    s.xeno_object(
        "start.o",
        r#"
        extern "C" fn finish(n:i64)->i64;
        pub extern "C" fn start(n:i64)->i64{return finish(n+1);}
    "#,
    );
    s.xeno_object(
        "app.o",
        r#"extern "C" fn start(x:i64)->i64;fn main()->i64{return start(40);}"#,
    );
    let names = ["finish.o", unused, "start.o"];
    let archive = s.run(&names);
    assert!(archive.status.success(), "{archive:?}");
    fs::write(s.path("lib.a"), archive.stdout).unwrap();
    ok(Command::new("ar")
        .current_dir(s.0.path())
        .args(["crsD", "clean.a", "finish.o", "start.o"]));
    for name in names {
        fs::remove_file(s.path(name)).unwrap();
    }
    let linked = s.link_image("exe", "app", &["app.o", "lib.a"]);
    assert!(linked.status.success(), "{linked:?}");
    assert_eq!(ok(Command::new(s.path("app")).env_clear()), b"42\n");
    let early = s.link_image("exe", "too_early", &["lib.a", "app.o"]);
    assert_eq!(early.status.code(), Some(1), "{early:?}");
    assert!(String::from_utf8_lossy(&early.stdout).contains("undefined symbol 'start'"));
    let all = s.link_image("shared", "unused.so", &["lib.a"]);
    assert_eq!(all.status.code(), Some(1), "{all:?}");
    assert!(String::from_utf8_lossy(&all.stdout).contains("undefined symbol 'missing'"));
    let clean = s.link_image("shared", "libops.so", &["clean.a"]);
    assert!(clean.status.success(), "{clean:?}");
    let symbols = String::from_utf8(ok(Command::new("nm")
        .args(["-D", "--defined-only"])
        .arg(s.path("libops.so"))))
    .unwrap();
    assert!(
        symbols.contains(" T start") && symbols.contains(" T finish"),
        "{symbols}"
    );
    let app = s.link_image("exe", "other", &["app.o", "libops.so"]);
    assert!(app.status.success(), "{app:?}");
    assert_eq!(ok(Command::new(s.path("other")).env_clear()), b"42\n");
}

#[test]
fn an_archive_can_supply_main_and_indices_must_land_on_real_members() {
    let s = Session::bootstrap();
    s.xeno_object("entry.o", "fn main()->i64{return 42;}");
    let archive = s.run(&["entry.o"]);
    assert!(archive.status.success(), "{archive:?}");
    let mut bytes = archive.stdout;
    fs::write(s.path("libentry.a"), &bytes).unwrap();
    let built = s.link_image("exe", "app", &["libentry.a"]);
    assert!(built.status.success(), "{built:?}");
    assert_eq!(ok(Command::new(s.path("app")).env_clear()), b"42\n");
    for (at, change, reason) in [
        (1, b"<thin>" as &[u8], "regular archive"),
        (8, b"/SYM64/", "missing archive index"),
        (68, &[255; 4], "invalid archive index"),
        (72, &[0, 0, 0, 1], "invalid archive index offset"),
    ] {
        let saved = bytes[at..at + change.len()].to_vec();
        bytes[at..at + change.len()].copy_from_slice(change);
        fs::write(s.path("bad.a"), &bytes).unwrap();
        let failed = s.link_image("exe", "failed", &["bad.a"]);
        assert_eq!(failed.status.code(), Some(1), "{failed:?}");
        assert!(
            String::from_utf8_lossy(&failed.stdout).contains(reason),
            "{failed:?}"
        );
        assert!(!s.path("failed").exists());
        bytes[at..at + change.len()].copy_from_slice(&saved);
    }
}
