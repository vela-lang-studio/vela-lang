#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

#[path = "support/child.rs"]
mod child;
use std::fs;
use std::path::Path;
use std::process::Command;

fn ok(cmd: &mut Command) -> Vec<u8> {
    let result = child::output(cmd);
    assert!(result.status.success(), "{cmd:?}: {result:?}");
    result.stdout
}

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
