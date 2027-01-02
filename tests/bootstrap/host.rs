#![cfg(all(target_os = "linux", target_arch = "x86_64"))]
use super::{Format, Session};
use std::process::Command;

#[test]
fn a_new_host_call_requires_an_explicit_native_target() {
    let packed = Command::new("scripts/bootstrap-native-source.py")
        .output()
        .unwrap();
    assert!(packed.status.success(), "{packed:?}");
    let calls = include_str!("../../bootstrap/frontend/calls.xeno");
    let source = String::from_utf8(packed.stdout).unwrap();
    for member in ["future_call", "read"] {
        let variant = calls.replace("\"run_quiet\"", &format!("\"{member}\""));
        let compiler = xeno::compile(&source.replace(calls, &variant)).unwrap();
        let guest = format!(
            "fn main()->i64{{let a=vec::new(u8);let mut b=vec::new(u8);return process::{member}(&a,&a,&mut b);}}"
        );
        let mut output = Vec::new();
        compiler
            .run(&mut guest.as_bytes(), &mut output)
            .unwrap_err();
        let text = String::from_utf8(output).unwrap();
        let pos = guest.find("process::").unwrap();
        assert!(
            text.contains(&format!("#error byte {pos} unsupported host operation")),
            "{text}"
        );
    }
}

#[test]
fn both_compilers_forward_owned_arguments_and_reject_wrong_indexes() {
    for format in [Format::Elf, Format::C] {
        let session = Session::bootstrap(format);
        session.compile_program(
            "fn main()->i64 {
            assert env::count()==3;
            let empty=env::arg(0);
            assert vec::len(&empty)==0;
            let mut data=env::arg(1);
            assert vec::len(&data)==8192;
            assert vec::get(&data,8191)==u8(80);
            vec::push(&mut data,u8(42));
            io::write(65);
            let word=env::arg(2);
            assert vec::len(&word)==3;
            return i64(vec::pop(&mut data));
        }",
        );
        let output = Command::new(session.work.path().join("program"))
            .env("PATH", "/nonexistent")
            .args(["", &"P".repeat(8192), "文"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, b"A42\n");
        session.trap(
            "fn main(){let a=env::arg(-1);return;}",
            "argument index out of bounds",
        );
        session.reject_at_seed_offset("fn main(){let a=env::arg(true);return;}", "expected i64");
    }
}

#[test]
fn a_bootstrapped_program_can_read_a_binary_file_without_a_host_command() {
    for format in [Format::Elf, Format::C] {
        let session = Session::bootstrap(format);
        let file = session.work.path().join("source data");
        std::fs::write(&file, [0, 255, 42]).unwrap();
        session.compile_program(
            "fn main()->i64 {
            let mut data=vec::new(u8);
            let name=env::arg(0);
            assert fs::read(&name,&mut data);
            assert vec::len(&data)==3;
            assert vec::get(&data,0)==u8(0);
            assert vec::get(&data,1)==u8(255);
            let empty=vec::new(u8);
            assert !fs::read(&empty,&mut data);
            return i64(vec::pop(&mut data));
        }",
        );
        let output = Command::new(session.work.path().join("program"))
            .env("PATH", "/nonexistent")
            .arg(file)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, b"42\n");
    }
}

#[test]
fn a_bootstrapped_writer_can_publish_a_file_once() {
    for format in [Format::Elf, Format::C] {
        let session = Session::bootstrap(format);
        let file = session.work.path().join("new file");
        session.compile_program(
            "fn main()->i64 {
            let mut data=vec::new(u8);
            vec::push(&mut data,u8(42));
            let name=env::arg(0);
            assert fs::create(&name,&data,false);
            assert !fs::create(&name,&name,true);
            let empty=vec::new(u8);
            assert !fs::replace(&name,&empty,&empty);
            assert fs::replace(&name,&data,&empty);
            assert fs::replace(&name,&empty,&data);
            assert fs::publish(&name,&empty,false);
            assert !fs::replace(&name,&data,&empty);
            assert fs::publish(&name,&data,true);
            assert fs::same_file(&name,&name);
            assert !fs::same_file(&empty,&name);
            return 42;
        }",
        );
        let output = Command::new(session.work.path().join("program"))
            .env("PATH", "/nonexistent")
            .arg(&file)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, b"42\n");
        assert_eq!(std::fs::read(&file).unwrap(), [42]);
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(file).unwrap().permissions().mode() & 0o777,
            0o700
        );
    }
}

#[test]
fn bootstrapped_directory_readers_emit_the_filename_and_terminator() {
    for format in [Format::Elf, Format::C] {
        let session = Session::bootstrap(format);
        let dir = session.work.path().join("vendor");
        std::fs::create_dir(&dir).unwrap();
        std::fs::create_dir(dir.join("1.2.0")).unwrap();
        session.compile_program(
            "fn main()->i64 {
            let name=env::arg(0);
            let mut data=vec::new(u8);
            assert fs::list(&name,&mut data);
            assert vec::len(&data)==6;
            assert vec::get(&data,5)==u8(0);
            assert vec::get(&data,0)==u8(49);
            return 42;
        }",
        );
        let output = Command::new(session.work.path().join("program"))
            .env("PATH", "/nonexistent")
            .arg(&dir)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, b"42\n");
    }
}

#[test]
fn a_c_library_cannot_depend_on_the_process_entry_point() {
    let session = Session::bootstrap(Format::C);
    session.compile_program(process::ABI_NAMES);
    assert_eq!(session.run("program", b"").stdout, b"42\n");
    for body in [
        "return env::count();",
        "let a=env::arg(0); return 1;",
        "let p=vec::new(u8); let mut d=vec::new(u8); assert env::var(&p,&mut d);return 1;",
        "let mut d=vec::new(u8); assert process::image(&mut d);return 1;",
        "let p=vec::new(u8); assert fs::private_dir(&p);return 1;",
        "let p=vec::new(u8); let mut d=vec::new(u8); assert fs::read_private(&p,&mut d);return 1;",
        "let p=vec::new(u8); let mut d=vec::new(u8); return process::run(&p,&p,&mut d);",
        "let p=vec::new(u8); let mut d=vec::new(u8); return process::run_quiet(&p,&p,&mut d);",
        "let p=vec::new(u8); let mut d=vec::new(u8); return process::run_image(&p,&p,&mut d);",
        "let p=vec::new(u8); let mut d=vec::new(u8); return process::run_files(&p,&p,&mut d);",
        "let p=vec::new(u8); let ok=process::write_stderr(&p);return 1;",
        "let p=vec::new(u8); let mut d=vec::new(u8); assert fs::read(&p,&mut d);return 1;",
        "let p=vec::new(u8); let mut d=vec::new(u8); assert fs::list(&p,&mut d);return 1;",
        "let p=vec::new(u8); assert fs::create(&p,&p,false);return 1;",
        "let p=vec::new(u8); assert fs::publish(&p,&p,false);return 1;",
        "let p=vec::new(u8); assert fs::same_file(&p,&p);return 1;",
    ] {
        let source = format!("pub extern \"C\" fn probe()->i64 {{{body}}}");
        let error = xeno::compile(&source)
            .unwrap()
            .emit_c(xeno::NativeTarget::Object)
            .unwrap_err();
        let pos = error.offset.unwrap();
        assert_eq!(error.message, "host operations require an executable");
        session.reject_bytes(
            source.as_bytes(),
            &format!("#error byte {pos} {}", error.message),
        );
    }
}

#[test]
fn both_compilers_create_only_the_requested_directory() {
    for format in [Format::Elf, Format::C] {
        let session = Session::bootstrap(format);
        session.compile_program(
            "fn main()->i64 {
                let path=env::arg(0);
                assert fs::mkdir(&path);
                assert !fs::mkdir(&path);
                let mut names=vec::new(u8);
                assert fs::list(&path,&mut names);
                assert vec::len(&names)==0;
                assert fs::cwd(&mut names);
                assert vec::get(&names,0)==u8(47);
                return 42;
            }",
        );
        let root = session.work.path();
        let out = Command::new(root.join("program"))
            .env_clear()
            .arg(root.join("新目录"))
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        assert!(root.join("新目录").is_dir());
        assert_eq!(out.stdout, b"42\n");
    }
}

#[path = "../support/host_inputs.rs"]
mod host_inputs;
#[path = "../support/process.rs"]
mod process;

#[test]
fn both_compilers_run_explicit_tools_with_raw_environment_and_launch_status() {
    for format in [Format::Elf, Format::C] {
        let session = Session::bootstrap(format);
        let compile = |dir: &std::path::Path, source: &str| {
            session.compile_program(source);
            let mut cmd = Command::new(session.work.path().join("program"));
            cmd.current_dir(dir);
            vec![cmd]
        };
        host_inputs::check_variable(compile);
        host_inputs::check_self_image(compile);
        host_inputs::check_private_dir(compile);
        host_inputs::check_private_file(compile);
        process::check_stderr(compile);
        process::check_image(compile);
        process::check_files(compile);
        process::check_status(compile);
        process::check_handles(compile);
        process::check_exchange(compile);
        session.reject_at_seed_offset(
            "fn reject(a:&Vec<u8>,b:&mut Vec<u8>) requires process::run_quiet(a,a,b)==0; {return;} fn main(){return;}",
            "calls are not allowed in contracts",
        );
        session.reject_at_seed_offset(
            "fn reject(a:&Vec<u8>) requires process::write_stderr(a); {return;} fn main(){return;}",
            "calls are not allowed in contracts",
        );
        for (call, reason) in [
            ("process::run(&a,&a)", "invalid arguments"),
            ("process::spawn(&a,&a,&mut b)", "unknown builtin"),
            ("process::run_quiet(&x,&a,&mut b)", "expected &Vec<u8>"),
            ("process::run(&a,&x,&mut b)", "expected &Vec<u8>"),
            ("process::run_quiet(&a,&a,&b)", "expected &mut Vec<u8>"),
            ("process::run(&a,&a,&mut x)", "expected &mut Vec<u8>"),
            ("process::run(&a,&a,&mut a)", "conflicting borrow"),
            ("process::run_quiet(&a,&b,&mut b)", "conflicting borrow"),
            ("process::run_image(&a,&a,&mut a)", "conflicting borrow"),
            ("process::run_files(&a,&a,&mut a)", "conflicting borrow"),
            ("process::run_image(&x,&a,&mut b)", "expected &Vec<u8>"),
            ("process::write_stderr()", "invalid arguments"),
            ("process::write_stderr(&x)", "expected &Vec<u8>"),
            ("env::var(&x,&mut b)", "expected &Vec<u8>"),
            ("env::var(&a,&b)", "expected &mut Vec<u8>"),
            ("env::var(&a)", "invalid arguments"),
            ("process::image(&a)", "expected &mut Vec<u8>"),
            ("process::image(&mut x)", "expected &mut Vec<u8>"),
            ("process::image()", "invalid arguments"),
            ("fs::private_dir(&x)", "expected &Vec<u8>"),
            ("fs::private_dir(&a,&b)", "invalid arguments"),
            ("fs::read_private(&x,&mut a)", "expected &Vec<u8>"),
            ("fs::read_private(&a,&x)", "expected &mut Vec<u8>"),
            ("fs::read_private(&a)", "invalid arguments"),
        ] {
            session.reject_at_seed_offset(&format!(
                "fn main()->i64{{let mut a=vec::new(u8);let mut b=vec::new(u8);let mut x=vec::new();return {call};}}"
            ), reason);
        }
        session.reject_at_seed_offset(
            "fn main(){let mut a=vec::new(u8);let bad=env::var(&a,&mut a);return;}",
            "conflicting borrow",
        );
    }
}
