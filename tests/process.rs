#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

#[path = "support/child.rs"]
mod child;
use std::fs;
use std::path::Path;
use std::process::Command;

#[path = "support/process.rs"]
mod process;
use process::ok;

fn hosted(dir: &Path, source: &str) -> Vec<Command> {
    fs::write(dir.join("program.xeno"), source).unwrap();
    let xeno = env!("CARGO_BIN_EXE_xeno");
    let mut interpreter = Command::new(xeno);
    interpreter
        .current_dir(dir)
        .args(["run", "program.xeno", "--"]);
    let mut programs = vec![interpreter];
    for (name, flags) in [("optimized", &["--release"][..]), ("direct", &[])] {
        ok(Command::new(xeno)
            .current_dir(dir)
            .args(["build", "program.xeno", "-o", name])
            .args(flags));
        let mut run = Command::new(dir.join(name));
        run.current_dir(dir);
        programs.push(run);
    }
    programs
}

#[test]
fn a_linked_test_image_receives_only_its_own_input() {
    let image = xeno::compile(
        "fn main()->i64{assert env::count()==0;io::write(io::read());return io::read();}",
    )
    .unwrap()
    .emit_elf()
    .unwrap();
    let runner = xeno::compile(
        r#"
        fn main()->i64 {
            let mut image=vec::new(u8);
            let mut b=io::read();
            while b>=0 {
                vec::push(&mut image,u8(b));
                b=io::read();
            }
            let mut input=vec::new(u8);
            vec::push(&mut input,u8(255));
            let mut output=vec::new(u8);
            let code=process::run_image(&image,&input,&mut output);
            let mut i=0;
            while i<vec::len(&output) {
                io::write(i64(vec::get(&output,i)));
                i=i+1;
            }
            return code;
        }
        "#,
    )
    .unwrap();
    let mut out = Vec::new();
    runner.run(&mut image.as_slice(), &mut out).unwrap();
    assert_eq!(out, b"\xff-1\n0\n");
}

#[test]
fn all_hosted_backends_run_linked_images_and_reject_scripts_and_empty_input() {
    process::check_image(hosted);
}

#[test]
fn child_input_and_output_are_raw_owned_bytes() {
    let src = r#"
        fn main()->i64 {
            let mut tool=env::arg(0);
            vec::push(&mut tool,u8(0));
            let mut input=vec::new(u8);
            vec::push(&mut input,u8(0));
            vec::push(&mut input,u8(255));
            let mut output=vec::new(u8);
            vec::push(&mut output,u8(42));
            let code=process::run(&tool,&input,&mut output);
            assert vec::len(&output)==2;
            io::write(i64(vec::get(&output,0)));
            io::write(i64(vec::get(&output,1)));
            return code;
        }
    "#;
    let dir = tempfile::tempdir().unwrap();
    for mut run in hosted(dir.path(), src) {
        assert_eq!(ok(run.arg("/bin/cat")), b"\x00\xff0\n");
    }
}

#[test]
fn exit_codes_signals_and_launch_errors_are_distinct_and_only_launch_errors_keep_output() {
    process::check_status(hosted);
}

#[test]
fn child_gets_raw_arguments_environment_and_only_inheritable_handles_even_with_closed_stdio() {
    process::check_handles(hosted);
}

#[test]
fn child_can_write_large_output_before_consuming_large_input() {
    process::check_exchange(hosted);
}

#[test]
fn process_is_a_host_call_with_two_shared_arguments_and_an_exclusive_result() {
    for operation in ["run", "run_quiet", "run_image"] {
        check_process_call(operation);
    }
}

fn check_process_call(operation: &str) {
    use xeno::NativeTarget::*;
    let body = "let mut a=vec::new(u8); let mut b=vec::new(u8); return process::run(&a,&a,&mut b);";
    let source = |s: &str| s.replace("process::run", &format!("process::{operation}"));
    let program = xeno::compile(&source(&format!("fn main()->i64{{{body}}}"))).unwrap();
    assert!(
        program
            .verify()
            .unwrap_err()
            .message
            .contains("unsupported")
    );
    assert!(program.emit_wasm().unwrap_err().message.contains("host"));
    assert!(
        program
            .run_jit(&mut &b""[..], &mut Vec::new())
            .unwrap_err()
            .message
            .contains("host")
    );
    let library = source(&format!("pub extern \"C\" fn invoke()->i64{{{body}}}"));
    let lib = xeno::compile(&library).unwrap();
    for target in [Shared, Static, Object] {
        let err = lib.emit_c(target).unwrap_err();
        assert_eq!(err.message, "host operations require an executable");
        assert_eq!(err.offset, library.find("process::"));
    }
    assert!(lib.emit_c(Freestanding).is_err());
    for (from, to) in [
        ("run(&a,&a,&mut b)", "run(&a,&a)"),
        ("run(&a,&a,&mut b)", "run(&a,&a,&b)"),
        ("run(&a,&a,&mut b)", "run(&a,&b,&mut b)"),
        ("run(&a,&a,&mut b)", "run(&a,&a,&mut a)"),
        ("a=vec::new(u8)", "a=vec::new(i8)"),
        ("b=vec::new(u8)", "b=vec::new()"),
        ("run(&a,&a,&mut b)", "spawn(&a,&a,&mut b)"),
        ("return process", "let c=a; return process"),
    ] {
        let bad = source(&body.replace(from, to));
        assert!(
            xeno::compile(&format!("fn main()->i64{{{bad}}}")).is_err(),
            "{bad}"
        );
    }
    assert!(xeno::compile(&source("fn reject(a:&Vec<u8>,b:&mut Vec<u8>) requires process::run(a,a,b)==0; {return;} fn main(){return;}")).is_err());
    let valid = "fn process(a:&Vec<u8>, b:&mut Vec<u8>)->i64 {return process::run(a,a,b);} fn main(){return;}";
    xeno::compile(&source(valid)).unwrap();
}

#[test]
fn process_does_not_reserve_additional_c_names() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let c = xeno::compile(process::ABI_NAMES)
        .unwrap()
        .emit_c(xeno::NativeTarget::Executable)
        .unwrap();
    fs::write(dir.join("program.c"), c).unwrap();
    ok(
        Command::new(std::env::var_os("CC").unwrap_or_else(|| "cc".into()))
            .current_dir(dir)
            .args(["-std=c11", "-pedantic-errors", "program.c", "-o", "program"]),
    );
    assert_eq!(ok(&mut Command::new(dir.join("program"))), b"42\n");
}
