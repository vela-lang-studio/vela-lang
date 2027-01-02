#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use tempfile::TempDir;

fn ok(cmd: &mut Command) -> Vec<u8> {
    let result = cmd.output().unwrap();
    assert!(result.status.success(), "{cmd:?}: {result:?}");
    result.stdout
}

fn cc() -> Command {
    Command::new(std::env::var_os("CC").unwrap_or_else(|| "cc".into()))
}

const ENTRY: &str = r#"
fn main() {
    let mut files=vec::new(u8);
    let mut i=0;
    while i<env::count() {
        let path=env::arg(i);
        let mut data=vec::new(u8);
        assert fs::read(&path,&mut data);
        link_add(&mut files,&path,&data);
        i=i+1;
    }
    let output=link_archive(&files);
    let mut j=0;
    while j<vec::len(&output) {
        io::write(i64(vec::get(&output,j)));
        j=j+1;
    }
    return;
}"#;

const IMAGE_ENTRY: &str = r#"
fn main() {
    let mode=env::arg(0);
    let output=env::arg(1);
    let mut files=vec::new(u8);
    let mut i=2;
    while i<env::count() {
        let path=env::arg(i);
        let mut data=vec::new(u8);
        assert fs::read(&path,&mut data);
        link_add(&mut files,&path,&data);
        i=i+1;
    }
    let image=link_image(&files,&output,vec::get(&mode,0)==u8(115));
    assert fs::create(&output,&image,true);
    return;
}"#;

struct Session(TempDir);

impl Session {
    fn path(&self, file: &str) -> PathBuf {
        self.0.path().join(file)
    }

    fn bootstrap() -> Self {
        let s = Self(tempfile::tempdir().unwrap());
        let source = ok(&mut Command::new("scripts/bootstrap-native-source.py"));
        fs::write(s.path("compiler.xeno"), source).unwrap();
        ok(Command::new(env!("CARGO_BIN_EXE_xeno"))
            .current_dir(s.0.path())
            .args(["build", "compiler.xeno", "-o", "stage1"]));
        let mut program = String::new();
        for file in fs::read_to_string("bootstrap/linker/sources")
            .unwrap()
            .lines()
        {
            program.push_str(&fs::read_to_string(format!("bootstrap/linker/{file}")).unwrap());
            program.push('\n');
        }
        program.push_str(ENTRY);
        fs::write(s.path("link.xeno"), program).unwrap();
        s.install("link");
        s
    }

    fn install(&self, name: &str) {
        let source = fs::File::open(self.path(&format!("{name}.xeno"))).unwrap();
        let exe = ok(Command::new(self.path("stage1"))
            .env("PATH", "/nonexistent")
            .stdin(Stdio::from(source)));
        fs::write(self.path(name), exe).unwrap();
        fs::set_permissions(self.path(name), fs::Permissions::from_mode(0o700)).unwrap();
    }

    fn xeno_object(&self, file: &str, source: &str) {
        if !self.path("driver").exists() {
            let driver = ok(Command::new("scripts/bootstrap-native-source.py").arg("--driver"));
            fs::write(self.path("driver.xeno"), driver).unwrap();
            self.install("driver");
        }
        fs::write(self.path("unit.xeno"), source).unwrap();
        ok(Command::new(self.path("driver"))
            .current_dir(self.0.path())
            .env("PATH", "/nonexistent")
            .args([
                "build",
                "unit.xeno",
                "--emit",
                "obj",
                "--allow-ffi",
                "-o",
                file,
            ]));
    }

    fn run(&self, names: &[&str]) -> Output {
        Command::new(self.path("link"))
            .current_dir(self.0.path())
            .env("PATH", "/nonexistent")
            .args(names)
            .output()
            .unwrap()
    }

    fn reject(&self, names: &[&str], reason: &str) {
        let failed = self.run(names);
        assert_eq!(failed.status.code(), Some(1), "{names:?}");
        let diagnostic = String::from_utf8_lossy(&failed.stdout);
        assert!(
            diagnostic.starts_with("#error link ") && diagnostic.contains(reason),
            "{diagnostic}"
        );
    }

    fn link_image(&self, kind: &str, output: &str, inputs: &[&str]) -> Output {
        if !self.path("image").exists() {
            let source = fs::read_to_string(self.path("link.xeno")).unwrap();
            fs::write(self.path("image.xeno"), source.replace(ENTRY, IMAGE_ENTRY)).unwrap();
            self.install("image");
        }
        Command::new(self.path("image"))
            .current_dir(self.0.path())
            .env_clear()
            .env("PATH", "/nonexistent")
            .args([kind, output])
            .args(inputs)
            .output()
            .unwrap()
    }

    fn c_object(&self, file: &str, source: &str) {
        fs::write(self.path("unit.c"), source).unwrap();
        ok(cc()
            .current_dir(self.0.path())
            .args(["-fPIC", "-c", "unit.c", "-o", file]));
    }
}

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
        (text + 24, vec![255; 8], "invalid link input range"),
        (symbols + 32, vec![255; 8], "invalid link input range"),
        (symbols + 40, vec![255; 4], "invalid ELF section index"),
        (symbols + 56, vec![1], "invalid ELF symbol table"),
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
    let source = include_str!("../proof/examples/successor.xeno");
    let proof = include_str!("../proof/examples/successor.lean");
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
    s.c_object("host.o", include_str!("../examples/ffi/host.c"));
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
        include_str!("../examples/verified/vector_window.xeno"),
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
fn a_native_shared_library_exports_only_its_c_entry_and_loads_in_a_moved_bundle() {
    let s = Session::bootstrap();
    s.xeno_object("math.o", include_str!("../examples/ffi/math.xeno"));
    fs::create_dir(s.path("bundle")).unwrap();
    let built = s.link_image("shared", "bundle/libanswer.so.1", &["math.o"]);
    assert!(built.status.success(), "{built:?}");
    let lib = s.path("bundle/libanswer.so.1");
    let dynamic = String::from_utf8(ok(Command::new("readelf").arg("-dW").arg(&lib))).unwrap();
    assert!(
        dynamic.contains("SONAME") && dynamic.contains("[libanswer.so.1]"),
        "{dynamic}"
    );
    assert!(
        !dynamic.contains("NEEDED") && !dynamic.contains("TEXTREL"),
        "{dynamic}"
    );
    let symbols = String::from_utf8(ok(Command::new("nm")
        .args(["-D", "--defined-only"])
        .arg(&lib)))
    .unwrap();
    assert_eq!(symbols.lines().count(), 1, "{symbols}");
    assert!(symbols.contains(" T v_add"), "{symbols}");
    fs::write(
        s.path("caller.c"),
        r#"
        #include <stdint.h>
        int64_t v_add(int64_t,int64_t);
        int main(void){return v_add(20,22)!=42;}
    "#,
    )
    .unwrap();
    ok(cc().current_dir(s.0.path()).args([
        "caller.c",
        "bundle/libanswer.so.1",
        "-Wl,-rpath,$ORIGIN",
        "-o",
        "bundle/caller",
    ]));
    fs::rename(s.path("bundle"), s.path("moved")).unwrap();
    ok(Command::new(s.path("moved/caller")).env_clear());
}

#[test]
fn shared_symbol_lookup_handles_collisions_hidden_helpers_and_direct_internal_calls() {
    use std::fmt::Write;
    let s = Session::bootstrap();
    let mut source = String::from(
        r#"
        extern "C" fn local_step(n:i64)->i64;
        extern "C" fn adjust(n:i64)->i64;
        pub extern "C" fn compute(n:i64)->i64{return adjust(local_step(n));}
    "#,
    );
    for n in 0..47 {
        writeln!(
            source,
            r#"pub extern "C" fn call_{n}(x:i64)->i64{{return x+{n};}}"#
        )
        .unwrap();
    }
    s.xeno_object("calls.o", &source);
    s.c_object(
        "helpers.o",
        r#"
        #include <stdint.h>
        __attribute__((visibility("hidden"))) int64_t local_step(int64_t n){return n+1;}
        int64_t adjust(int64_t n){return n+1;}
    "#,
    );
    for name in ["lib:bad.so", "lib$bad.so", "bad\nname.so"] {
        let failed = s.link_image("shared", name, &["calls.o", "helpers.o"]);
        assert_eq!(failed.status.code(), Some(1), "{failed:?}");
        assert!(String::from_utf8_lossy(&failed.stdout).contains("invalid shared library name"));
        assert!(!s.path(name).exists());
    }
    let linked = s.link_image("shared", "libcalls.so", &["calls.o", "helpers.o"]);
    assert!(linked.status.success(), "{linked:?}");
    fs::write(
        s.path("load.c"),
        r#"
        #include <dlfcn.h>
        #include <stdio.h>
        #include <stdint.h>
        int64_t adjust(int64_t n){return n-1;}
        typedef int64_t (*call)(int64_t);
        int main(void) {
            void *lib=dlopen("./libcalls.so",RTLD_NOW|RTLD_LOCAL);
            if(!lib) return 1;
            if(dlsym(lib,"local_step")) return 2;
            call first=(call)dlsym(lib,"compute");
            if(!first || first(40)!=42) return 3;
            for(int n=0;n<47;n++) {
                char name[32];
                snprintf(name,sizeof name,"call_%d",n);
                call f=(call)dlsym(lib,name);
                if(!f || f(42-n)!=42) return 4;
            }
            return dlclose(lib);
        }
    "#,
    )
    .unwrap();
    ok(cc()
        .current_dir(s.0.path())
        .args(["load.c", "-rdynamic", "-ldl", "-o", "load"]));
    ok(Command::new(s.path("load"))
        .current_dir(s.0.path())
        .env_clear());
}

#[test]
fn the_linux_loader_binds_an_application_to_a_named_xeno_shared_library() {
    let s = Session::bootstrap();
    s.xeno_object("math.o", include_str!("../examples/ffi/math.xeno"));
    s.xeno_object(
        "app.o",
        r#"
        extern "C" fn v_add(x:i64,y:i64)->i64;
        fn main()->i64 {
            let first=env::arg(0);
            return v_add(i64(vec::get(&first,0)),env::count());
        }
    "#,
    );
    fs::create_dir(s.path("bundle")).unwrap();
    let lib = s.link_image("shared", "bundle/libmath.so.2", &["math.o"]);
    assert!(lib.status.success(), "{lib:?}");
    let linked = s.link_image("exe", "bundle/app", &["app.o", "bundle/libmath.so.2"]);
    assert!(linked.status.success(), "{linked:?}");
    let app = s.path("bundle/app");
    let tags = String::from_utf8(ok(Command::new("readelf").args(["-ldWr"]).arg(&app))).unwrap();
    for keyword in [
        "INTERP",
        "NEEDED",
        "[libmath.so.2]",
        "RUNPATH",
        "[$ORIGIN]",
        "GNU_RELRO",
        "R_X86_64_GLOB_DAT",
    ] {
        assert!(tags.contains(keyword), "{keyword}: {tags}");
    }
    assert!(!tags.contains("TEXTREL") && !tags.contains("RWE"), "{tags}");
    fs::rename(s.path("bundle"), s.path("deployed")).unwrap();
    let run = ok(Command::new(s.path("deployed/app"))
        .env_clear()
        .args(["(", "second"]));
    assert_eq!(run, b"42\n");
}

#[test]
fn a_relocated_application_loads_a_shared_xeno_wrapper_over_an_anonymous_c_library() {
    let s = Session::bootstrap();
    for dir in ["bundle/bin", "bundle/modules", "bundle/host libs,1"] {
        fs::create_dir_all(s.path(dir)).unwrap();
    }
    ok(cc()
        .args(["-O2", "-fPIC", "-shared", "examples/ffi/host.c", "-o"])
        .arg(s.path("bundle/host libs,1/libhost.so")));
    s.xeno_object(
        "bridge.o",
        r#"
        extern "C" fn c_add(a:i64,b:i64)->i64;
        pub extern "C" fn adjust(x:i64)->i64{return c_add(x,2);}
    "#,
    );
    s.xeno_object(
        "app.o",
        r#"extern "C" fn adjust(x:i64)->i64; fn main()->i64{return adjust(40);}"#,
    );
    let lib = "bundle/modules/libbridge.so.1";
    let host = "bundle/host libs,1/libhost.so";
    let app = "bundle/bin/app";
    let bridge = s.link_image("shared", lib, &["bridge.o", host]);
    assert!(bridge.status.success(), "{bridge:?}");
    let built = s.link_image("exe", app, &["app.o", lib]);
    assert!(built.status.success(), "{built:?}");
    for (file, dir) in [(app, "modules"), (lib, "host libs,1")] {
        let tags =
            String::from_utf8(ok(Command::new("readelf").args(["-dW"]).arg(s.path(file)))).unwrap();
        assert!(tags.contains(&format!("[$ORIGIN/../{dir}]")), "{tags}");
        assert!(
            !tags.contains("bundle/") && !tags.contains("TEXTREL"),
            "{tags}"
        );
    }
    fs::rename(s.path("bundle"), s.path("moved")).unwrap();
    let run = ok(Command::new(s.path("moved/bin/app")).env_clear());
    assert_eq!(run, b"42\n");
    fs::write(
        s.path("caller.c"),
        "#include <stdint.h>\nint64_t adjust(int64_t);int main(void){return adjust(40)!=42;}",
    )
    .unwrap();
    ok(cc().current_dir(s.0.path()).args([
        "caller.c",
        "moved/modules/libbridge.so.1",
        "-Wl,-rpath,$ORIGIN/../modules",
        "-o",
        "moved/bin/client",
    ]));
    ok(Command::new(s.path("moved/bin/client")).env_clear());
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
