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
