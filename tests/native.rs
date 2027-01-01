use vela::compile;

#[test]
fn interpreter_refuses_c_imports_before_running_even_unused_calls() {
    for body in ["return c_add(20, 22);", "assert false; return 0;"] {
        let source =
            format!("fn main() -> i64 {{ {body} }} extern \"C\" fn c_add(x:i64,y:i64)->i64;");
        let program = compile(&source).unwrap();
        let err = program.run(&mut &b""[..], &mut Vec::new()).unwrap_err();
        assert!(err.message.contains("C import"), "{err:?}");
        assert_eq!(err.offset, source.rfind("c_add").unwrap());
    }
}

#[test]
fn exported_functions_still_obey_vela_call_and_return_rules() {
    let source = r#"
        fn main()->i64 { setup(); return v_add(19, 23); }
        pub extern "C" fn v_add(x:i64, y:i64)->i64 { return x + y; }
        pub extern "C" fn setup() { return; }
    "#;
    let mut out = Vec::new();
    compile(source)
        .unwrap()
        .run(&mut &b""[..], &mut out)
        .unwrap();
    assert_eq!(out, b"42\n");
    for invalid in [
        r#"pub extern "C" fn f()->i64 { 42 }"#,
        r#"pub extern "C" fn f()->i64;"#,
        r#"extern "C" fn f() { return; }"#,
        r#"extern "Rust" fn f();"#,
        r#"extern " C " fn f();"#,
        r#"extern "C" fn f()"#,
        r#"extern "C" fn f(); pub extern "C" fn f() { return; }"#,
    ] {
        assert!(compile(invalid).is_err(), "accepted {invalid}");
    }
}

#[test]
fn c_signatures_reject_values_without_a_defined_layout() {
    for source in [
        r#"extern "C" fn check(ok:bool);"#,
        r#"pub extern "C" fn ready()->bool { return true; }"#,
    ] {
        let err = compile(source).unwrap_err();
        assert!(err.message.contains("C ABI"), "{err:?}");
    }
    for source in [
        r#"extern "C" fn inc(x:i64)->i64; fn main()->i64 { return inc(false); }"#,
        r#"extern "C" fn inc(x:i64)->i64; fn main()->i64 { return inc(); }"#,
    ] {
        assert!(compile(source).is_err(), "accepted {source}");
    }
}

#[test]
fn c_declarations_reject_reserved_symbols_but_internal_names_are_hygienic() {
    for name in [
        "main",
        "_start",
        "vela_rt_f0",
        "switch",
        "inline",
        "int64_t",
        "INT64_MIN",
        "exit",
        "malloc",
        "memcpy",
        "printf",
        "stdin",
        "errno",
    ] {
        for source in [
            format!(r#"extern "C" fn {name}();"#),
            format!(r#"pub extern "C" fn {name}() {{ return; }}"#),
        ] {
            let err = compile(&source).unwrap_err();
            assert_eq!(err.offset, source.find(name).unwrap());
            assert!(err.message.contains("reserved C symbol"), "{err:?}");
        }
    }
    compile("fn switch() { return; } fn printf() { switch(); return; }").unwrap();
}

#[test]
fn c_imports_are_visible_to_the_caller_before_selecting_an_engine() {
    let external = compile(r#"extern "C" fn get_num()->i64;"#).unwrap();
    let own = compile(r#"pub extern "C" fn get_num()->i64 { return 42; }"#).unwrap();
    assert!(external.has_c_imports());
    assert!(!own.has_c_imports());
}
