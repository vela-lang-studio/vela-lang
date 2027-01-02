#![cfg(all(target_os = "linux", target_arch = "x86_64"))]
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};
use xeno::compile;

fn run(dir: &Path, source: &str, args: &[&str]) -> Vec<Output> {
    let input = dir.join("program.xeno");
    fs::write(&input, source).unwrap();
    let xeno = env!("CARGO_BIN_EXE_xeno");
    let mut results = vec![
        Command::new(xeno)
            .arg("run")
            .arg(&input)
            .arg("--")
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap(),
    ];
    for (name, flags) in [("direct", &[][..]), ("optimized", &["--release"][..])] {
        let exe = dir.join(name);
        let built = Command::new(xeno)
            .arg("build")
            .arg(&input)
            .args(flags)
            .arg("-o")
            .arg(&exe)
            .output()
            .unwrap();
        assert!(built.status.success(), "{built:?}");
        results.push(
            Command::new(exe)
                .args(args)
                .current_dir(dir)
                .output()
                .unwrap(),
        );
    }
    results
}

#[test]
fn arguments_exclude_the_program_name_and_are_owned_byte_vectors() {
    let d = tempfile::tempdir().unwrap();
    let src = r#"fn main()->i64 {
        assert env::count()==4;
        let empty=env::arg(0);
        assert vec::len(&empty)==0;
        let mut word=env::arg(1);
        assert vec::len(&word)==3;
        vec::set(&mut word,0,u8(0));
        let copy=env::arg(1);
        let flag=env::arg(2);
        assert vec::len(&flag)==5;
        let spaced=env::arg(3);
        assert vec::len(&spaced)==3;
        io::write(i64(vec::get(&copy,0)));
        io::write(i64(vec::get(&copy,1)));
        io::write(i64(vec::get(&copy,2)));
        assert env::count()==4;
        return i64(vec::get(&spaced,2));
    }"#;
    for result in run(d.path(), src, &["", "文", "--jit", "a *"]) {
        assert!(result.status.success(), "{result:?}");
        assert_eq!(result.stdout, "文42\n".as_bytes());
    }
}

#[test]
fn invalid_arguments_trap_before_access_and_keep_the_call_position() {
    for index in ["0", "-1", "9223372036854775807"] {
        let d = tempfile::tempdir().unwrap();
        let src = format!("fn main() {{let data=env::arg({index});return;}}");
        for result in run(d.path(), &src, &[]) {
            assert_eq!(result.status.code(), Some(1), "{result:?}");
            assert!(
                String::from_utf8_lossy(&result.stderr).contains("argument index out of bounds"),
                "{result:?}"
            );
        }
    }
}

#[test]
fn host_operations_require_a_hosted_target_and_explicit_inputs() {
    let p = compile("fn main()->i64 {return env::count();}").unwrap();
    let mut out = Vec::new();
    p.run(&mut &b""[..], &mut out).unwrap();
    assert_eq!(out, b"0\n");
    assert!(p.verify().unwrap_err().message.contains("unsupported"));
    assert!(p.emit_wasm().unwrap_err().message.contains("host"));
    assert!(compile("fn main() requires env::count()==1; {return;}").is_err());
}

#[test]
fn arguments_survive_multiple_mappings_io_and_further_owner_growth() {
    let d = tempfile::tempdir().unwrap();
    let data = "j".repeat(16384);
    let src = r#"fn main()->i64 {
        let mut data=env::arg(0);
        assert vec::len(&data)==16384;
        assert vec::get(&data,0)==u8(106);
        assert vec::get(&data,16383)==u8(106);
        let mut i=0;
        while i<17000 {
            vec::push(&mut data,u8(42));
            i=i+1;
        }
        io::write(65);
        let again=env::arg(0);
        assert vec::len(&again)==16384;
        return i64(vec::pop(&mut data));
    }"#;
    for result in run(d.path(), src, &[&data]) {
        assert!(result.status.success(), "{result:?}");
        assert_eq!(result.stdout, b"A42\n");
    }
}
