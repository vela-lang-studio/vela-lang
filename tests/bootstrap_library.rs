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

fn header_source() -> String {
    let frontend = packed(false).replace(
        "compile_source(read_source());",
        r#"let header = compile_header(read_source());
        let mut i = 0;
        while i < vec::len(&header) {
            io::write(vec::get(&header, i));
            i = i + 1;
        }"#,
    );
    let mut source = frontend;
    for file in std::fs::read_to_string("bootstrap/backends/header/sources")
        .unwrap()
        .lines()
    {
        source.push_str(
            &std::fs::read_to_string(format!("bootstrap/backends/header/{file}")).unwrap(),
        );
        source.push('\n');
    }
    source
}

#[test]
fn a_header_emits_only_c_declarations_after_checking_the_entire_library() {
    let emitter = compiler(&header_source());
    let source = "pub fn value()->i64 {return 42;}";
    let expected = xeno::compile(source).unwrap().c_header();
    assert_eq!(
        run(&emitter, &library(source)).unwrap(),
        expected.as_bytes()
    );
    let err = run(&emitter, &library("fn bad()->i64{return false;}")).unwrap_err();
    assert!(
        err.contains("expected i64") && !err.contains("#include"),
        "{err}"
    );
}

#[test]
fn scalar_imports_and_exports_have_the_seed_c_header_spelling() {
    let source = r#"
extern "C" fn consume(i:i8,j:i16,k:i32,n:i64);
pub extern "C" fn feed(a:u8,b:u16,c:u32,d:u64)->u64 {return d;}
pub extern "C" fn next()->i64 {return 42;}
fn helper() {return;}
"#;
    let expected = xeno::compile(source).unwrap().c_header();
    let got = run(&compiler(&header_source()), &library(source)).unwrap();
    assert_eq!(String::from_utf8(got).unwrap(), expected);
}

#[test]
fn only_c_buffers_expand_into_qualified_pointer_and_length_pairs() {
    let emitter = compiler(&header_source());
    for source in [
        "pub fn len(xs:&[u16])->i64 {return xs.len();}",
        r#"extern "C" fn append(offset:i64, #[ptr_len] out:&mut [u64], #[ptr_len] input:&[i16]);"#,
        include_str!("../examples/ffi/buffers.xeno"),
        include_str!("../examples/ffi/vector_window.xeno"),
    ] {
        let expected = xeno::compile(source).unwrap().c_header();
        let got = run(&emitter, &library(source)).unwrap();
        assert_eq!(String::from_utf8(got).unwrap(), expected);
    }
}

#[test]
fn header_layout_assertions_cover_exactly_the_transitively_exposed_structs() {
    let emitter = compiler(&header_source());
    for source in [
        "pub struct Unused { inner:u16 }",
        r#"
pub struct PrivateToXeno { word:u16 }
pub struct Point { x:i8, y:u32 }
pub struct Path { start:Point, end:Point, payload:[i16;3] }
extern "C" fn origin()->Path;
"#,
        include_str!("../examples/ffi/header.xeno"),
        include_str!("../examples/ffi/arrays.xeno"),
        include_str!("../examples/ffi/records.xeno"),
    ] {
        let expected = xeno::compile(source).unwrap().c_header();
        let got = run(&emitter, &library(source)).unwrap();
        assert_eq!(String::from_utf8(got).unwrap(), expected);
    }
}
