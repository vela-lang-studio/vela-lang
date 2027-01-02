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

const PROBE: &str = r#"
    fn main() {
        let command_path=env::arg(0);
        let data_path=env::arg(1);
        let mut command=vec::new(u8);
        let mut data=vec::new(u8);
        assert fs::read(&command_path,&mut command);
        assert fs::read(&data_path,&mut data);
        let mut output=vec::new(u8);
        vec::push(&mut output,u8(42));
        let code=process::run(&command,&data,&mut output);
        io::println(code);
        let mut i=0;
        while i<vec::len(&output) {
            io::write(i64(vec::get(&output,i)));
            i=i+1;
        }
        return;
    }
"#;

fn compile_helper(dir: &Path, name: &str, source: &str) {
    let file = format!("{name}.c");
    fs::write(dir.join(&file), source).unwrap();
    ok(
        Command::new(std::env::var_os("CC").unwrap_or_else(|| "cc".into()))
            .current_dir(dir)
            .args(["-std=c11", "-Wall", "-Wextra", "-Werror", &file, "-o", name]),
    );
}

#[test]
fn exit_codes_signals_and_launch_errors_are_distinct_and_only_launch_errors_keep_output() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    compile_helper(
        dir,
        "worker name",
        r#"
        #include <signal.h>
        #include <stdlib.h>
        #include <unistd.h>
        int main(int argc, char **argv) {
            if (argc != 2 || write(1,"!",1)!=1) return 2;
            if (argv[1][0]=='s') raise(SIGPIPE);
            return atoi(argv[1]);
        }
    "#,
    );
    fs::write(dir.join("empty"), []).unwrap();
    fs::write(dir.join("invalid"), []).unwrap();
    fs::set_permissions(dir.join("invalid"), fs::Permissions::from_mode(0o700)).unwrap();
    for mut run in hosted(dir, PROBE) {
        run.args(["cmd", "empty"]);
        for (command, expected) in [
            (&b""[..], &b"-22\n*"[..]),
            (b"\0", b"-22\n*"),
            (b"\0/bin/cat\0", b"-22\n*"),
            (b"/bin/cat", b"-22\n*"),
            (b"cat\0", b"-22\n*"),
            (b"cat\0/a\0", b"-22\n*"),
            (b"./missing\0", b"-2\n*"),
            (b"./empty\0", b"-13\n*"),
            (b"./invalid\0", b"-8\n*"),
            (b"./worker name\0sig\0", b"269\n!"),
            (b"./worker name\x00127\0", b"127\n!"),
            (b"./worker name\x00255\0", b"255\n!"),
            (b"/bin/true\0", b"0\n"),
        ] {
            fs::write(dir.join("cmd"), command).unwrap();
            assert_eq!(ok(&mut run), expected, "{run:?}, {command:?}");
        }
    }
}

#[test]
fn child_gets_raw_arguments_environment_and_only_inheritable_handles_even_with_closed_stdio() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    compile_helper(
        dir,
        "launcher",
        r#"
        #include <fcntl.h>
        #include <signal.h>
        #include <stdlib.h>
        #include <sys/resource.h>
        #include <unistd.h>
        int main(int argc, char **argv) {
            if (argc < 3) return 10;
            struct rlimit limit = {16, 16};
            if (setrlimit(RLIMIT_NOFILE,&limit)!=0) return 11;
            for (int i=3; i<16; ++i) close(i);
            if (dup2(1,15)!=15 || dup2(1,14)!=14 || fcntl(14,F_SETFD,FD_CLOEXEC)) return 12;
            signal(SIGPIPE,SIG_IGN);
            int mask=atoi(argv[1]);
            for (int i=0; i<3; ++i) if (mask & (1<<i)) close(i);
            execv(argv[2],argv+2);
            return 13;
        }
    "#,
    );
    compile_helper(
        dir,
        "child",
        r#"
        #include <fcntl.h>
        #include <signal.h>
        #include <stdlib.h>
        #include <string.h>
        #include <unistd.h>
        int main(int argc, char **argv) {
            if (argc!=6 || strcmp(argv[0],"./child") || argv[1][0] ||
                strcmp(argv[2],"a * $HOME") || strcmp(argv[3],"\xff") ||
                strcmp(argv[4],"def") || argv[5][0]) return 10;
            if (!getenv("XENO_PROBE") || strcmp(getenv("XENO_PROBE"),"from parent")) return 11;
            for (int i=3; i<15; ++i) if (fcntl(i,F_GETFD)!=-1) return 12;
            if (fcntl(15,F_GETFD)<0) return 13;
            unsigned char byte=0;
            if (read(0,&byte,1)!=1 || byte!=255 || read(0,&byte,1)!=0) return 14;
            if (write(1,&byte,1)!=1) return 15;
            write(2,"X",1);
            raise(SIGPIPE);
            return 16;
        }
    "#,
    );
    fs::write(dir.join("cmd"), b"./child\0\0a * $HOME\0\xff\0def\0\0").unwrap();
    let program = r#"
        fn main() {
            let path=env::arg(0);
            let here=env::arg(1);
            let mut command=vec::new(u8);
            assert fs::read(&path,&mut command);
            let mut data=vec::new(u8);
            vec::push(&mut data,u8(255));
            let mut output=vec::new(u8);
            let mut i=0;
            while i<12 {
                if i%2==0 { assert fs::lock(&here,false); }
                let code=process::run(&command,&data,&mut output);
                assert code==269;
                assert vec::len(&output)==1;
                assert vec::pop(&mut output)==u8(255);
                if i%2==0 { assert fs::unlock(); }
                i=i+1;
            }
            return;
        }
    "#;
    for run in hosted(dir, program) {
        for mask in 0..8 {
            let mut launch = Command::new(dir.join("launcher"));
            launch
                .current_dir(dir)
                .env_clear()
                .env("XENO_PROBE", "from parent")
                .arg(mask.to_string())
                .arg(run.get_program())
                .args(run.get_args())
                .args(["cmd", "."]);
            let output = child::output(&mut launch);
            assert!(output.status.success(), "{launch:?} -> {output:?}");
            assert!(output.stdout.is_empty());
            let expected = if mask & 4 == 0 { 12 } else { 0 };
            assert_eq!(output.stderr, vec![b'X'; expected], "{launch:?}");
        }
    }
}

#[test]
fn child_can_write_large_output_before_consuming_large_input() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    compile_helper(
        dir,
        "exchange",
        r#"
        #include <stdio.h>
        int main(void) {
            for (int i=0; i<262144; ++i) if (putchar(i&255)==EOF) return 1;
            if (fflush(stdout)) return 2;
            for (int i=0; i<262144; ++i) if (getchar()!=(i&255)) return 3;
            return getchar()!=EOF;
        }
    "#,
    );
    let data = (0..=255u8).cycle().take(262144).collect::<Vec<_>>();
    fs::write(dir.join("input"), &data).unwrap();
    let src = r#"
        fn main()->i64 {
            let mut tool=env::arg(0);
            vec::push(&mut tool,u8(0));
            let file=env::arg(1);
            let mut data=vec::new(u8);
            assert fs::read(&file,&mut data);
            let mut out=vec::new(u8);
            let result_code=process::run(&tool,&data,&mut out);
            assert result_code==0;
            assert vec::len(&out)==262144;
            let path=env::arg(2);
            assert fs::create(&path,&out,false);
            return 42;
        }
    "#;
    for (i, mut run) in hosted(dir, src).into_iter().enumerate() {
        let output = format!("result-{i}");
        assert_eq!(ok(run.args(["./exchange", "input", &output])), b"42\n");
        assert_eq!(fs::read(dir.join(output)).unwrap(), data);
    }
}

#[test]
fn process_is_a_host_call_with_two_shared_arguments_and_an_exclusive_result() {
    use xeno::NativeTarget::*;
    let body = "let mut a=vec::new(u8); let mut b=vec::new(u8); return process::run(&a,&a,&mut b);";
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
    let source = format!("pub extern \"C\" fn invoke()->i64{{{body}}}");
    let lib = xeno::compile(&source).unwrap();
    for target in [Shared, Static, Object] {
        let err = lib.emit_c(target).unwrap_err();
        assert_eq!(err.message, "host operations require an executable");
        assert_eq!(err.offset, source.find("process::"));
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
        let bad = body.replace(from, to);
        assert!(
            xeno::compile(&format!("fn main()->i64{{{bad}}}")).is_err(),
            "{bad}"
        );
    }
    assert!(xeno::compile("fn reject(a:&Vec<u8>,b:&mut Vec<u8>) requires process::run(a,a,b)==0; {return;} fn main(){return;}").is_err());
    let valid = "fn process(a:&Vec<u8>, b:&mut Vec<u8>)->i64 {return process::run(a,a,b);} fn main(){return;}";
    xeno::compile(valid).unwrap();
}
