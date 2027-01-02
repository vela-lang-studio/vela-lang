use std::process::Command;

fn packed(c: bool) -> String {
    let mut command = Command::new("scripts/bootstrap-native-source.py");
    if c {
        command.arg("--c");
    }
    let out = command.output().unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn compiler(source: &str) -> xeno::Program {
    xeno::compile(source).unwrap_or_else(|err| panic!("{}", err.render("compiler", source)))
}

fn run(program: &xeno::Program, source: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    match program.run(&mut source.as_bytes(), &mut out) {
        Ok(()) => Ok(out),
        Err(err) => {
            let text = String::from_utf8(out).unwrap();
            assert!(text.contains("#error byte "), "{err:?} {text}");
            Err(text)
        }
    }
}

fn library(source: &str) -> String {
    format!("#!xeno-library-v1\n1\ncalc {} 0\n{source}\n", source.len())
}

#[test]
fn a_library_frame_can_export_c_without_creating_a_main_function() {
    let source = r#"pub extern "C" fn answer() -> i64 { return 42; }"#;
    let program = compiler(&packed(true));
    let out = String::from_utf8(run(&program, &library(source)).unwrap()).unwrap();
    assert!(out.contains("int64_t answer(void)"), "{out}");
    assert!(!out.contains("int main("), "{out}");
}

#[test]
fn a_library_never_accepts_main_and_application_frames_still_require_it() {
    for c in [false, true] {
        let program = compiler(&packed(c));
        let err = run(&program, &library("fn main() { return; }")).unwrap_err();
        assert!(
            err.contains("#error byte 3 a library cannot define main"),
            "{err}"
        );
        let err = run(
            &program,
            &library("pub fn value() -> i64 { return 1; }").replace("xeno-library", "xeno-project"),
        )
        .unwrap_err();
        assert!(err.contains("#error byte 0 missing main"), "{err}");
    }
    let program = compiler(&packed(true));
    let source = r#"pub extern "C" fn exported() { return; }"#;
    let err = run(
        &program,
        &library(source).replace("xeno-library", "xeno-project"),
    )
    .unwrap_err();
    assert!(err.contains("missing main"), "{err}");
}

fn checker_source() -> String {
    packed(false).replace(
        "compile_source(read_source());",
        "check_source(read_source());",
    )
}

#[test]
fn checking_a_library_without_exports_checks_all_bodies_and_publishes_no_image() {
    let checker = compiler(&checker_source());
    for source in [
        "pub fn value()->i64 {return 42;}",
        "pub struct Value { field:u8 }",
        "pub fn count()->i64 {return env::count();}",
    ] {
        assert_eq!(run(&checker, &library(source)).unwrap(), b"");
    }
    let source = "pub fn value()->i64 {return 42;} fn bad()->i64 {return true;}";
    let reason = run(&checker, &library(source)).unwrap_err();
    assert!(reason.contains("expected i64"), "{reason}");
}

#[test]
fn producing_a_library_needs_an_object_target_and_exported_c_code_in_the_graph() {
    let source = library("pub fn answer() -> i64 { return 42; }");
    let error = run(&compiler(&packed(false)), &source).unwrap_err();
    assert!(error.contains("library requires object output"), "{error}");
    let emitter = compiler(&packed(true));
    let error = run(&emitter, &source).unwrap_err();
    assert!(
        error.contains("at least one exported C function"),
        "{error}"
    );
    let dep = r#"pub extern "C" fn base() -> i64 { return 42; }"#;
    let root = "pub fn answer() -> i64 { return dep::base(); }";
    let frame = format!(
        "#!xeno-library-v1\n2\ndep {} 0\n{dep}\ncalc {} 1 0\n{root}\n",
        dep.len(),
        root.len()
    );
    let out = String::from_utf8(run(&emitter, &frame).unwrap()).unwrap();
    assert!(out.contains("int64_t base(void)"), "{out}");
}
