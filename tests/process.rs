#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

#[path = "support/child.rs"]
mod child;
use std::fs;
use std::path::Path;
use std::process::Command;

#[path = "support/host_inputs.rs"]
mod host_inputs;
#[path = "support/linked_image.rs"]
mod linked_image;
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
fn private_reads_reject_shared_files_and_preserve_ordinary_read_semantics() {
    host_inputs::check_private_file(hosted);
    check_host_only(
        "let a=vec::new(u8);let mut b=vec::new(u8);if fs::read_private(&a,&mut b){return 1;}return 0;",
    );
}

#[test]
fn private_directory_checks_the_owner_mode_and_type_without_following_links() {
    host_inputs::check_private_dir(hosted);
    check_host_only("let a=vec::new(u8);if fs::private_dir(&a){return 1;}return 0;");
}

#[test]
fn image_is_the_complete_executing_host_artifact() {
    host_inputs::check_self_image(hosted);
    check_host_only("let mut a=vec::new(u8);if process::image(&mut a){return 1;}return 0;");
}

#[test]
fn environment_values_are_owned_bytes_and_failed_lookups_preserve_the_output() {
    host_inputs::check_variable(hosted);
    check_host_only(
        "let a=vec::new(u8);let mut b=vec::new(u8);if env::var(&a,&mut b){return 1;}return 0;",
    );
}

#[test]
fn standard_error_is_an_independent_binary_stream() {
    process::check_stderr(hosted);
}

#[test]
fn a_linked_test_image_receives_only_its_own_input() {
    let image = linked_image::guest();
    let runner = xeno::compile(linked_image::RUNNER).unwrap();
    let mut out = Vec::new();
    runner.run(&mut image.as_slice(), &mut out).unwrap();
    assert_eq!(out, b"\xff-1\n0\n");
}

#[test]
fn all_hosted_backends_run_linked_images_and_reject_scripts_and_empty_input() {
    process::check_image(hosted);
}

#[test]
fn separate_anonymous_inputs_are_passed_in_argument_order() {
    process::check_files(hosted);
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
    for operation in ["run", "run_quiet", "run_image", "run_files"] {
        check_process_call(operation);
    }
}

#[test]
fn stderr_writes_require_one_shared_byte_vector_and_a_hosted_application() {
    let body = "let a=vec::new(u8); if process::write_stderr(&a){return 1;} return 0;";
    check_host_only(body);
    for (from, to) in [
        ("&a", ""),
        ("&a", "&a,&a"),
        ("&a", "a"),
        ("u8", "i8"),
        ("if process", "let b=a; if process"),
    ] {
        let bad = body.replace(from, to);
        assert!(
            xeno::compile(&format!("fn main()->i64{{{bad}}}")).is_err(),
            "{bad}"
        );
    }
    assert!(
        xeno::compile(
            "fn reject(a:&Vec<u8>) requires process::write_stderr(a); {return;} fn main(){return;}"
        )
        .is_err()
    );
}

fn check_host_only(body: &str) {
    use xeno::NativeTarget::*;
    let program = xeno::compile(&format!("fn main()->i64{{{body}}}")).unwrap();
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
    let library = format!("pub extern \"C\" fn invoke()->i64{{{body}}}");
    let lib = xeno::compile(&library).unwrap();
    for target in [Shared, Static, Object] {
        let err = lib.emit_c(target).unwrap_err();
        assert_eq!(err.message, "host operations require an executable");
        let call = ["process::", "env::", "fs::"]
            .iter()
            .find_map(|module| library.find(module));
        assert_eq!(err.offset, call);
    }
    assert!(lib.emit_c(Freestanding).is_err());
}

fn check_process_call(operation: &str) {
    let body = "let mut a=vec::new(u8); let mut b=vec::new(u8); return process::run(&a,&a,&mut b);";
    let source = |s: &str| s.replace("process::run", &format!("process::{operation}"));
    check_host_only(&source(body));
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
