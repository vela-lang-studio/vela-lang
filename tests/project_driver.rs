use std::path::Path;
use vela::project::{LockMode, Project, resolve};

fn offline() -> Project {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/offline/Vela.toml");
    resolve(&manifest, LockMode::Locked).unwrap()
}

fn output(project: &Project) -> Vec<u8> {
    let program = project.compile().unwrap();
    let mut out = Vec::new();
    program.run(&mut &b""[..], &mut out).unwrap();
    out
}

#[test]
fn checked_in_project_executes_calls_in_independent_packages() {
    assert_eq!(output(&offline()), b"42\n");
}

#[test]
fn checked_in_project_proves_its_result_across_package_boundaries() {
    let proof = offline().compile().unwrap().verify().unwrap();
    assert!(proof.obligations > 3);
    assert!(proof.smt2.contains("postcondition"));
}

fn packages(units: &str, calc: &str, main: &str) -> Project {
    use std::fs;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    for (dir, name, deps, entry, source) in [
        ("units", "units", "", "lib", units),
        ("calc", "calc", "units = { path = '../units' }", "lib", calc),
        (".", "answer", "calc = { path = 'calc' }", "main", main),
    ] {
        let dir = root.join(dir);
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(
            dir.join("Vela.toml"),
            format!("[package]\nname = '{name}'\nversion = '1.0.0'\n[dependencies]\n{deps}\n"),
        )
        .unwrap();
        fs::write(dir.join(format!("src/{entry}.vela")), source).unwrap();
    }
    resolve(&root.join("Vela.toml"), LockMode::Default).unwrap()
}

const UNITS: &str = "pub fn value() -> i64 { return 14; }";
const CALC: &str = "pub fn value() -> i64 { return units::value() * 2; }";
const MAIN: &str = "fn main() -> i64 { return calc::value(); }";

#[test]
fn diagnostics_render_file_local_unicode_columns_from_the_compiled_snapshot() {
    let project = packages(
        UNITS,
        "pub fn value() -> i64 {\n    let m = \"计算\"; return absent();\n}",
        MAIN,
    );
    let error = project.compile().unwrap_err();
    let rendered = project.render(&error);
    assert!(
        rendered.contains("calc/src/lib.vela:2:26: error: unknown function 'absent'"),
        "{rendered}"
    );
    assert!(
        rendered.ends_with("                         ^"),
        "{rendered}"
    );
}

#[test]
fn library_main_is_rejected_even_if_the_app_has_an_entry() {
    let project = packages(
        UNITS,
        "fn main() { return; }\npub fn value() -> i64 { return 42; }",
        MAIN,
    );
    let error = project.compile().unwrap_err();
    let rendered = project.render(&error);
    assert!(
        rendered.contains("calc/src/lib.vela:1:4")
            && error.message.contains("library")
            && error.message.contains("main"),
        "{rendered}"
    );
}

#[test]
fn only_project_applications_require_a_main_function_at_compile_time() {
    let library = "pub fn start() { return; }";
    vela::compile(library).unwrap();
    for main in [library, "", "// no entry\n"] {
        let project = packages(UNITS, CALC, main);
        let error = project.compile().unwrap_err();
        let rendered = project.render(&error);
        assert!(
            rendered.contains("src/main.vela:1:1: error: missing main function"),
            "{rendered}"
        );
    }
}

#[test]
fn forward_references_and_private_functions_are_scoped_to_their_package() {
    let project = packages(
        "pub fn value() -> i64 { return local(); } fn local() -> i64 { return 10; }",
        "pub fn value() -> i64 { return units::value() + local(); } fn local() -> i64 { return 30; }",
        "fn main() -> i64 { return calc::value() + local(); } fn local() -> i64 { return 2; }",
    );
    assert_eq!(output(&project), b"42\n");
}

#[test]
fn only_direct_dependencies_and_public_functions_are_visible() {
    for (call, reason) in [
        ("units::value()", "direct dependency"),
        ("calc::hidden()", "private"),
        ("calc::absent()", "unknown function"),
        ("hidden()", "unknown function"),
        ("value()", "unknown function"),
    ] {
        let main = format!("fn main() -> i64 {{\n    return {call};\n}}");
        let project = packages(
            UNITS,
            "fn hidden() -> i64 { return 7; } pub fn value() -> i64 { return hidden(); }",
            &main,
        );
        let err = project.compile().unwrap_err();
        let rendered = project.render(&err);
        assert!(
            err.message.contains(reason) && rendered.contains("src/main.vela:2:12"),
            "{rendered}"
        );
    }
}

#[test]
fn builtin_modules_never_fall_back_to_package_or_local_functions() {
    let project = packages(
        UNITS,
        "pub fn len() -> i64 { return text::len(\"ab\"); }",
        "fn main() -> i64 { return calc::len() + len(); } fn len() -> i64 { return 40; }",
    );
    assert_eq!(output(&project), b"42\n");
    let project = packages(
        UNITS,
        CALC,
        "fn value() -> i64 { return 42; } fn main() -> i64 { return text::value(); }",
    );
    let error = project.compile().unwrap_err();
    assert!(
        error.message.contains("unknown function 'text::value'"),
        "{error:?}"
    );
}

#[test]
fn cross_package_preconditions_are_proved_at_the_call_and_checked_in_the_callee() {
    let calc = "pub fn value(x:i64) -> i64\n    requires x == 42;\n    ensures result == x;\n{ return x; }";
    let main = "fn main() -> i64 ensures result == 42; {\n    return calc::value(42);\n}";
    let valid = packages(UNITS, calc, main);
    valid.compile().unwrap().verify().unwrap();
    assert_eq!(output(&valid), b"42\n");
    let invalid = packages(UNITS, calc, &main.replace("value(42)", "value(0)"));
    let program = invalid.compile().unwrap();
    let proof = invalid.render(&program.verify().unwrap_err());
    assert!(
        proof.contains("src/main.vela:2:12") && proof.contains("call precondition"),
        "{proof}"
    );
    let runtime = invalid.render(&program.run(&mut &b""[..], &mut Vec::new()).unwrap_err());
    assert!(
        runtime.contains("calc/src/lib.vela:2:16") && runtime.contains("precondition failed"),
        "{runtime}"
    );
}

#[test]
fn runtime_and_static_arithmetic_errors_point_to_the_same_dependency_operator() {
    let project = packages(
        UNITS,
        "pub fn value() -> i64 {\n    return 42 / 0;\n}",
        MAIN,
    );
    let program = project.compile().unwrap();
    for error in [
        program.run(&mut &b""[..], &mut Vec::new()).unwrap_err(),
        program.verify().unwrap_err(),
    ] {
        let rendered = project.render(&error);
        assert!(
            rendered.contains("calc/src/lib.vela:2:15") && rendered.contains("division by zero"),
            "{rendered}"
        );
    }
}

#[test]
fn entry_result_write_errors_point_to_main_even_when_libraries_come_first() {
    let project = packages(UNITS, CALC, MAIN);
    let program = project.compile().unwrap();
    let error = program.run(&mut &b""[..], &mut &mut [][..]).unwrap_err();
    let rendered = project.render(&error);
    assert!(rendered.contains("src/main.vela:1:4"), "{rendered}");
}

#[test]
fn a_library_eof_and_lex_error_never_spill_into_the_next_file() {
    for (source, expected) in [
        (
            "pub fn value() -> i64 { return 42;\n",
            "calc/src/lib.vela:2:1: error: expected '}'",
        ),
        (
            "pub fn value() -> i64 {\n  let x = \"unterminated",
            "calc/src/lib.vela:2:11: error: unterminated string literal",
        ),
    ] {
        let project = packages(UNITS, source, MAIN);
        let rendered = project.render(&project.compile().unwrap_err());
        assert!(rendered.contains(expected), "{rendered}");
    }
}

#[test]
fn vector_ownership_is_checked_across_imported_signatures() {
    let calc = "pub fn consume(values:Vec<i64>) { return; }";
    let main =
        "fn main() { let xs = vec::new(); calc::consume(xs);\n    calc::consume(xs); return; }";
    let project = packages(UNITS, calc, main);
    let rendered = project.render(&project.compile().unwrap_err());
    assert!(
        rendered.contains("src/main.vela:2:19") && rendered.contains("moved vector"),
        "{rendered}"
    );
}

#[test]
fn same_named_functions_keep_distinct_contracts_across_shared_imports() {
    use std::fs;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let dependencies = "alpha = {path='../alpha'}\nbeta = {path='../beta'}";
    for (name, deps, source) in [
        (
            "alpha",
            "",
            "pub fn value() -> i64 ensures result == 17; { return 17; }",
        ),
        (
            "beta",
            "",
            "pub fn value() -> i64 ensures result == 4; { return 4; }",
        ),
        (
            "left",
            dependencies,
            "pub fn value() -> i64 ensures result == 13; { return alpha::value() - beta::value(); }",
        ),
        (
            "right",
            dependencies,
            "pub fn value() -> i64 ensures result == 21; { return alpha::value() + beta::value(); }",
        ),
        (
            "app",
            "left = {path='../left'}\nright = {path='../right'}",
            "fn main() -> i64 ensures result == 8; { return right::value() - left::value(); }",
        ),
    ] {
        let dir = root.join(name);
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(
            dir.join("Vela.toml"),
            format!("[package]\nname = '{name}'\nversion = '1.0.0'\n[dependencies]\n{deps}\n"),
        )
        .unwrap();
        let entry = if name == "app" { "main" } else { "lib" };
        fs::write(dir.join(format!("src/{entry}.vela")), source).unwrap();
    }
    let project = resolve(&root.join("app/Vela.toml"), LockMode::Default).unwrap();
    assert_eq!(output(&project), b"8\n");
    project.compile().unwrap().verify().unwrap();
}

#[test]
fn imported_arity_errors_identify_the_function_and_call_site() {
    let project = packages(
        UNITS,
        CALC,
        "fn main() -> i64 {\n    return calc::value(1);\n}",
    );
    let rendered = project.render(&project.compile().unwrap_err());
    assert!(
        rendered.contains("src/main.vela:2:12")
            && rendered.contains("'calc::value' expects 0 arguments, found 1"),
        "{rendered}"
    );
}

#[test]
fn c_symbols_share_a_single_link_namespace_across_packages() {
    let api = r#"pub extern "C" fn v_shared() -> i64 { return 42; }"#;
    let project = packages(api, api, "fn main() { return; }");
    let err = project.compile().unwrap_err();
    assert!(
        err.message.contains("duplicate C symbol 'v_shared'"),
        "{err:?}"
    );
    let project = packages(
        api,
        "pub fn value() -> i64 { return units::v_shared(); }",
        MAIN,
    );
    assert_eq!(output(&project), b"42\n");
}

#[test]
fn wasm_links_same_named_package_functions_without_flattening_their_exports() {
    let p = packages(UNITS, CALC, MAIN).compile().unwrap();
    let mut out = Vec::new();
    p.run_jit(&mut &b""[..], &mut out).unwrap();
    assert_eq!(out, b"28\n");
}

#[test]
fn several_packages_share_checked_standard_functions_without_manifest_edges() {
    let project = packages(
        "pub fn n() -> i64 ensures result == 41; { return math::abs(-41); }",
        "pub fn value() -> i64 ensures result == 42; { return mem::align_up(math::max(0, units::n()), 2); }",
        "fn main() -> i64 ensures result == 42; { return math::min(calc::value(), 50); }",
    );
    assert_eq!(output(&project), b"42\n");
    assert_eq!(project.packages().len(), 3);
    let proof = project.compile().unwrap().verify_total().unwrap();
    for name in ["min", "max", "abs", "align_up"] {
        assert_eq!(proof.smt2.matches(&format!("; {name}\n")).count(), 1);
    }
    let bad = packages(
        UNITS,
        "pub fn value() -> i64 { return mem::align_up(42, 3); }",
        MAIN,
    );
    let error = bad
        .compile()
        .unwrap()
        .run(&mut &b""[..], &mut Vec::new())
        .unwrap_err();
    assert!(
        bad.render(&error).starts_with("std/mem.vela:"),
        "{}",
        bad.render(&error)
    );
}

#[test]
fn names_in_comments_and_strings_do_not_import_standard_code() {
    let plain = "fn main() -> i64 { return 42; }";
    let comment = "fn main() -> i64 { return 42; } // math::min(x, y) mem::align_up(x, 2)";
    let a = vela::compile(plain).unwrap();
    let b = vela::compile(comment).unwrap();
    assert_eq!(a.emit_wasm().unwrap(), b.emit_wasm().unwrap());
    assert_eq!(a.verify().unwrap().smt2, b.verify().unwrap().smt2);
    let output = |literal: &str| {
        vela::compile(&format!("fn main(){{ io::print(\"{literal}\"); return; }}"))
            .unwrap()
            .emit_wasm()
            .unwrap()
    };
    assert_eq!(output("foo::align_up").len(), output("mem::align_up").len());
}

#[test]
fn public_records_can_be_named_and_constructed_through_direct_dependencies() {
    let units = "pub struct Code { n:u16 }";
    let calc = "pub struct Container { code: units::Code, count:i64 }
        pub fn make(n:u16)->Container
            ensures result.code.n == n && result.count == 40;
        {
            let code:units::Code = units::Code { n:n };
            return Container { code:code, count:40 };
        }";
    let main = "fn main()->i64 ensures result == 42; {
        let input:calc::Container = calc::make(u16(3));
        let mut changed = calc::Container { count:input.count, code:input.code };
        changed.code.n = u16(2);
        assert mem::offset_of(calc::Container, count) == 8;
        assert input.code.n == u16(3);
        return changed.count + i64(changed.code.n);
    }";
    let project = packages(units, calc, main);
    assert_eq!(output(&project), b"42\n");
    project.compile().unwrap().verify_total().unwrap();
}
