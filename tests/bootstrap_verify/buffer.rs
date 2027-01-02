use super::{emit, refused, replay, run};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

// Reuse just the packaged proof library, leaving all CLI options and file
// handling out of the caller. Ask for both modes within a single process.
pub(super) fn compare(dir: &Path) {
    let driver = run(Command::new("scripts/bootstrap-native-source.py").arg("--driver"));
    fs::write(dir.join("driver.xeno"), driver.stdout).unwrap();
    let binary =
        run(Command::new(dir.join("stage2"))
            .stdin(fs::File::open(dir.join("driver.xeno")).unwrap()));
    let exe = dir.join("driver");
    fs::write(&exe, binary.stdout).unwrap();
    fs::set_permissions(&exe, fs::Permissions::from_mode(0o700)).unwrap();
    run(Command::new(exe)
        .env("PATH", "/nonexistent")
        .args(["bootstrap", "-o"])
        .arg(dir.join("tools")));
    let program = fs::read_to_string(dir.join("tools/verify/src/lib.xeno")).unwrap();
    assert!(!program.contains("env::arg("));
    let caller = r#"
fn show(bytes:Vec<i64>) {
    let mut i=0;
    while i<vec::len(&bytes) { io::write(vec::get(&bytes,i)); i=i+1; }
    return;
}
fn main() {
    let mut answers=vec::new(u8);
    let mut b=io::read();
    while b!=0 { vec::push(&mut answers,u8(b)); b=io::read(); }
    let mut source=vec::new();
    b=io::read();
    while b>=0 { vec::push(&mut source,b); b=io::read(); }
    let summary=prooflib::replay(&source,true,&answers);
    let inspection=prooflib::inspect(&source,true,&answers);
    let partial=prooflib::generate(&source,false);
    let complete=prooflib::generate(&source,true);
    show(partial);
    show(complete);
    show(summary);
    show(inspection);
    return;
}
"#;
    let project = |library: &str, app: &str| {
        format!(
            "#!xeno-project-v1\n2\nprooflib {} 0\n{library}\napp {} 1 0\n{app}\n",
            library.len(),
            app.len()
        )
    };
    fs::write(dir.join("buffer.xeno"), project(&program, caller)).unwrap();
    let out =
        run(Command::new(dir.join("stage2"))
            .stdin(fs::File::open(dir.join("buffer.xeno")).unwrap()));
    fs::write(dir.join("buffer"), out.stdout).unwrap();
    fs::set_permissions(dir.join("buffer"), fs::Permissions::from_mode(0o700)).unwrap();
    let multi = project(
        "pub fn next(x:i64)->i64 requires x<100; ensures result==x+1; {return x+1;}",
        "fn main(){assert prooflib::next(41)==42;return;}",
    );
    let library = project(
        "pub fn next(x:i64)->i64 requires x<100; ensures result==x+1; {return x+1;}",
        "pub fn answer()->i64 ensures result==42; {return prooflib::next(41);}",
    )
    .replace("#!xeno-project", "#!xeno-library");
    for source in [
        multi.as_str(),
        library.as_str(),
        include_str!("../../proof/examples/successor.xeno"),
        include_str!("../../examples/verified/write_range.xeno"),
    ] {
        let partial = emit(dir, source);
        let full = run(Command::new(dir.join("verify"))
            .arg("--total")
            .stdin(fs::File::open(dir.join("input.xeno")).unwrap()));
        let answers = replay(dir, std::str::from_utf8(&full.stdout).unwrap());
        fs::write(dir.join("responses"), &answers).unwrap();
        let expected = run(Command::new(dir.join("verify"))
            .current_dir(dir)
            .args(["--total", "--check", "responses"])
            .stdin(fs::File::open(dir.join("input.xeno")).unwrap()));
        let invoke = |replies: &str| {
            fs::write(dir.join("data"), format!("{replies}\0{source}")).unwrap();
            Command::new(dir.join("buffer"))
                .args(["ignored", "host", "options"])
                .stdin(fs::File::open(dir.join("data")).unwrap())
                .output()
                .unwrap()
        };
        let out = invoke(&answers);
        assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
        assert_eq!(
            out.stdout,
            [
                partial.as_bytes(),
                &full.stdout,
                &expected.stdout,
                &expected.stdout
            ]
            .concat()
        );
        refused(invoke("unknown\n"), "solver returned unknown");
        refused(invoke(""), "missing solver response");
    }
}

pub(super) fn libraries(dir: &Path) {
    let library = |src: &str| format!("#!xeno-library-v1\n1\npure {} 0\n{src}\n", src.len());
    let source =
        library("pub fn next(x:i64)->i64 requires x<100; ensures result==x+1; {return x+1;}");
    let out = super::total(dir, &source);
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    super::checked(dir, &source);
    for (bad, reason) in [
        (
            source.replace("return x+1;", "return x+0;"),
            "postcondition obligation counterexample",
        ),
        (
            source.replace("#!xeno-library", "#!xeno-project"),
            "missing main",
        ),
        (
            library("fn main(){return;}"),
            "a library cannot define main",
        ),
        (
            library("struct Only { field:i64 }"),
            "missing SMT obligations",
        ),
        (
            library("fn effect(){io::println(1);return;}"),
            "unsupported builtin in verification",
        ),
        (
            library("extern \"C\" fn read()->i64;"),
            "unsupported C import",
        ),
    ] {
        refused(super::solve(dir, &bad), reason);
    }
}

#[test]
fn standalone_functions_verify_without_a_process_entry_or_an_export() {
    let work = super::verifier("verify");
    let dir = work.path();
    let source = "fn next(x:i64)->i64 requires x<100; ensures result==x+1; {return x+1;}";
    let out = super::total(dir, source);
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    assert_eq!(
        out.stdout,
        b"checked 5 scalar obligations (total correctness)\n"
    );
    super::checked(dir, source);

    for (bad, reason) in [
        (
            "fn hidden()->i64 ensures result==1; {return 0;} pub fn ok(){return;}",
            "postcondition obligation counterexample",
        ),
        ("fn main(x:i64){return;}", "main cannot have parameters"),
        ("fn bad()->i64{return missing;}", "unknown local"),
        (
            "fn bad(){io::println(2);return;}",
            "unsupported builtin in verification",
        ),
        (
            "extern \"C\" fn input()->i64; fn other(){return;}",
            "unsupported C import",
        ),
        (
            "fn bad(x:i64)->i64 requires x<x; {return x;}",
            "inconsistent preconditions",
        ),
        ("struct Only { field:i64 }", "missing SMT obligations"),
    ] {
        refused(super::total(dir, bad), reason);
    }
}
