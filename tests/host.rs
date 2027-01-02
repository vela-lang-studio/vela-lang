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

#[test]
fn reads_replace_only_on_success_and_do_not_follow_symlinks_or_block_on_fifos() {
    use std::os::unix::fs::symlink;
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    fs::create_dir(root.join("sub")).unwrap();
    fs::write(root.join("empty"), []).unwrap();
    let data = (0_u8..=255).cycle().take(131_072).collect::<Vec<_>>();
    fs::write(root.join("sub/数据"), &data).unwrap();
    symlink("sub/数据", root.join("link")).unwrap();
    symlink("sub", root.join("jump")).unwrap();
    let made = Command::new("mkfifo")
        .arg(root.join("pipe"))
        .status()
        .unwrap();
    assert!(made.success());
    let source = r#"fn load(name:&Vec<u8>, data:&mut Vec<u8>) -> bool {
        return fs::read(name,data);
    }
    fn main()->i64 {
        let mut data=vec::new(u8);
        vec::push(&mut data,u8(1));
        let mut path=env::arg(0);
        assert load(&path,&mut data);
        assert vec::len(&data)==131072;
        assert vec::get(&data,0)==u8(0);
        assert vec::get(&data,131071)==u8(255);
        assert vec::get(&data,65537)==u8(1);
        vec::push(&mut path,u8(0));
        assert !load(&path,&mut data);
        let mut i=2;
        while i<env::count() {
            let invalid=env::arg(i);
            assert !load(&invalid,&mut data);
            assert vec::len(&data)==131072;
            assert vec::get(&data,131071)==u8(255);
            i=i+1;
        }
        let empty=env::arg(1);
        assert load(&empty,&mut data);
        assert vec::len(&data)==0;
        vec::push(&mut data,u8(42));
        return i64(vec::pop(&mut data));
    }"#;
    for r in run(
        root,
        source,
        &[
            "sub/../sub/数据",
            "empty",
            "missing",
            "link",
            "jump/数据",
            "sub",
            "pipe",
            "/dev/null",
            "",
            "/",
            &"x".repeat(4096),
        ],
    ) {
        assert!(r.status.success(), "{r:?}");
        assert_eq!(r.stdout, b"42\n");
    }
    assert_eq!(fs::read(root.join("sub/数据")).unwrap(), data);
}

#[test]
fn reads_require_distinct_bytes_and_are_not_proof_observations() {
    let valid = "fn load(path:&Vec<u8>, data:&mut Vec<u8>)->bool {return fs::read(path,data);}";
    let p = compile(valid).unwrap();
    assert!(
        p.verify_total()
            .unwrap_err()
            .message
            .contains("unsupported")
    );
    assert!(p.emit_wasm().unwrap_err().message.contains("host"));
    for bad in [
        valid.replace("&Vec<u8>", "&Vec<i8>"),
        valid.replace("&mut Vec<u8>", "&Vec<u8>"),
        valid.replace("fs::read(path,data)", "fs::read(&data,data)"),
        valid.replace(
            "return fs::read(path,data);",
            "let x=fs::read(path); return x;",
        ),
    ] {
        assert!(compile(&bad).is_err(), "{bad}");
    }
}
