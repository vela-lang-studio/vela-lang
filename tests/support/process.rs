use crate::child;
use std::fs;
use std::path::Path;
use std::process::Command;

pub fn ok(cmd: &mut Command) -> Vec<u8> {
    let result = child::output(cmd);
    assert!(result.status.success(), "{cmd:?}: {result:?}");
    result.stdout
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

pub fn check_stderr(hosted: impl FnOnce(&Path, &str) -> Vec<Command>) {
    use std::os::unix::process::ExitStatusExt;
    let temp = tempfile::tempdir().unwrap();
    let source = r#"
        fn main()->i64 {
            let mut bytes=vec::new(u8);
            assert process::write_stderr(&bytes);
            io::write(33);
            let mut i=0;
            while i<32769 {
                vec::push(&mut bytes,u8(0));
                vec::push(&mut bytes,u8(255));
                i=i+1;
            }
            if process::write_stderr(&bytes) {return 42;}
            return -1;
        }
    "#;
    for mut run in hosted(temp.path(), source) {
        let out = child::output(&mut run);
        assert!(out.status.success(), "{run:?}: {out:?}");
        assert_eq!(out.stdout, b"!42\n");
        assert!(out.stderr == [0, 255].repeat(32769));
        for broken in [
            fs::File::open("/dev/null").unwrap(),
            fs::OpenOptions::new()
                .write(true)
                .open("/dev/full")
                .unwrap(),
        ] {
            let out = run.stderr(broken).output().unwrap();
            assert!(out.status.success(), "{run:?}: {out:?}");
            assert_eq!(out.stdout, b"!-1\n", "{run:?}");
        }
        let launch = |script: &str| {
            let mut cmd = Command::new("sh");
            cmd.current_dir(temp.path())
                .args(["-c", script, "stdio"])
                .arg(run.get_program())
                .args(run.get_args());
            cmd
        };
        let interpreter = run.get_program() == env!("CARGO_BIN_EXE_xeno");
        // Rust startup may reopen a missing descriptor on /dev/null.
        if !interpreter {
            let closed = child::output(&mut launch("exec 2>&-; exec \"$@\""));
            assert!(closed.status.success(), "{run:?}: {closed:?}");
            assert_eq!(closed.stdout, b"!-1\n");
        }
        for (policy, ignore) in [
            ("trap - PIPE; exec \"$@\"", false),
            ("trap '' PIPE; exec \"$@\"", true),
        ] {
            let (reader, writer) = std::io::pipe().unwrap();
            drop(reader);
            let out = launch(policy).stderr(writer).output().unwrap();
            if ignore || interpreter {
                assert!(out.status.success(), "{run:?}: {out:?}");
                assert_eq!(out.stdout, b"!-1\n");
            } else {
                assert_eq!(out.status.signal(), Some(13), "{run:?}: {out:?}");
            }
        }
    }
}

pub fn check_image(hosted: impl FnOnce(&Path, &str) -> Vec<Command>) {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let image = xeno::compile(
        "fn main()->i64{assert env::count()==0;io::write(io::read());io::write(io::read());return io::read();}",
    )
    .unwrap()
    .emit_elf()
    .unwrap();
    fs::write(dir.join("input"), [255, 0]).unwrap();
    let src = PROBE.replace("process::run", "process::run_image");
    for mut run in hosted(dir, &src) {
        run.args(["image", "input"]);
        fs::write(dir.join("image"), &image).unwrap();
        assert_eq!(ok(&mut run), b"0\n\xff\0-1\n", "{run:?}");
        let script = format!("#!/bin/sh\nexit 7\n#{}\n", "x".repeat(64));
        for invalid in [&b""[..], script.as_bytes(), &image[..64]] {
            fs::write(dir.join("image"), invalid).unwrap();
            assert_eq!(ok(&mut run), b"-8\n*", "{run:?}");
        }
    }
}

pub fn check_files(hosted: impl FnOnce(&Path, &str) -> Vec<Command>) {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let files = |parts: &[&[u8]]| {
        let mut input = Vec::new();
        for part in parts {
            input.extend_from_slice(&(part.len() as u64).to_le_bytes());
            input.extend_from_slice(part);
        }
        input
    };
    let source = PROBE.replace("process::run", "process::run_files");
    fs::write(dir.join("named file"), b"middle").unwrap();
    for mut run in hosted(dir, &source) {
        run.args(["cmd", "data"]);
        for (args, payload, expected) in [
            (
                b"/bin/cat\0\0named file\0\0-\0\0".as_slice(),
                files(&[b"\xff\0", b"", b"tail"]),
                b"0\n\xff\0middletail".as_slice(),
            ),
            (b"/bin/cat\0\0", files(&[b""]), b"0\n"),
            (b"/bin/cat\0-\0", vec![], b"0\n"),
            (b"./missing\0\0", files(&[b"test"]), b"-2\n*"),
            (b"cat\0\0", files(&[b"test"]), b"-22\n*"),
            (b"/bin/cat\0\0", vec![], b"-22\n*"),
            (b"/bin/cat\0\0", vec![0; 7], b"-22\n*"),
            (b"/bin/cat\0\0", vec![255; 8], b"-22\n*"),
            (b"/bin/cat\0\0", vec![1, 0, 0, 0, 0, 0, 0, 0], b"-22\n*"),
            (b"/bin/cat\0\0\0", files(&[b"one"]), b"-22\n*"),
            (b"/bin/cat\0", files(&[b"extra"]), b"-22\n*"),
            (b"/bin/cat\0\0", files(&[b"yes", b"extra"]), b"-22\n*"),
        ] {
            fs::write(dir.join("cmd"), args).unwrap();
            fs::write(dir.join("data"), payload).unwrap();
            assert_eq!(ok(&mut run), expected, "{run:?}, {args:?}");
        }
        // The names and the pointer array together exceed a single page.
        let mut cmd = b"/bin/cat\0".to_vec();
        let mut payload = Vec::new();
        let mut expected = b"0\n".to_vec();
        for byte in 0..100 {
            cmd.push(0);
            payload.extend(files(&[&[byte]]));
            expected.push(byte);
        }
        fs::write(dir.join("cmd"), cmd).unwrap();
        fs::write(dir.join("data"), payload).unwrap();
        assert_eq!(ok(&mut run), expected);
    }
}

pub fn check_status(hosted: impl Fn(&Path, &str) -> Vec<Command>) {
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
            if (argc==1) return write(1,"!",1)==1 ? 127 : 1;
            if (argc != 2 || write(1,"!",1)!=1) return 2;
            if (argv[1][0]=='s') raise(SIGPIPE);
            if (argv[1][0]=='e') {
                char block[4096]={0};
                for (int i=0; i<64; ++i)
                    if (write(2,block,sizeof block)!=(ssize_t)sizeof block) return 3;
                return argv[1][1]=='0' ? 0 : 127;
            }
            return atoi(argv[1]);
        }
    "#,
    );
    fs::write(dir.join("empty"), []).unwrap();
    fs::write(dir.join("invalid"), []).unwrap();
    fs::set_permissions(dir.join("invalid"), fs::Permissions::from_mode(0o700)).unwrap();
    for builtin in ["run", "run_quiet", "run_image"] {
        let source = PROBE.replace("process::run", &format!("process::{builtin}"));
        for mut run in hosted(dir, &source) {
            if builtin == "run_image" {
                assert_eq!(ok(run.args(["worker name", "empty"])), b"127\n!");
                continue;
            }
            run.args(["cmd", "empty"]);
            if builtin == "run_quiet" {
                for arg in ["e0", "e127"] {
                    fs::write(dir.join("cmd"), format!("./worker name\0{arg}\0")).unwrap();
                    let result = child::output(&mut run);
                    assert!(result.status.success(), "{run:?}");
                    assert!(result.stderr.is_empty(), "{run:?} forwarded child stderr");
                    assert_eq!(result.stdout, b"-4096\n*", "{run:?}");
                }
            }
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
}

pub fn check_handles(hosted: impl FnOnce(&Path, &str) -> Vec<Command>) {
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
            int mask=atoi(argv[1]);
            struct rlimit limit = {mask==9 ? 4 : mask==8 ? 5 : 16, 16};
            if (setrlimit(RLIMIT_NOFILE,&limit)!=0) return 11;
            for (int i=3; i<16; ++i) close(i);
            if (mask<8 && (dup2(1,15)!=15 || dup2(1,14)!=14 || fcntl(14,F_SETFD,FD_CLOEXEC))) return 12;
            signal(SIGPIPE,SIG_IGN);
            for (int i=0; i<3; ++i) if (mask<8 && (mask & (1<<i))) close(i);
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
            if (argc==1) {
                if (strcmp(argv[0],"xeno-test")) return 10;
            } else if (argc!=6 || strcmp(argv[0],"./child") ||
                strcmp(argv[2],"a * $HOME") || strcmp(argv[3],"\xff") ||
                strcmp(argv[4],"def") || !!argv[1][0]!=!!argv[5][0]) return 10;
            if (!getenv("XENO_PROBE") || strcmp(getenv("XENO_PROBE"),"from parent")) return 11;
            for (int i=3; i<15; ++i) if (fcntl(i,F_GETFD)!=-1) return 12;
            if (fcntl(15,F_GETFD)<0) return 13;
            unsigned char byte=0;
            if (argc==6 && argv[1][0]) {
                if (read(0,&byte,1)!=0) return 17;
                for (int i=1; i<=5; i+=4) {
                    int fd=open(argv[i],O_RDWR);
                    if (fd<0 || read(fd,&byte,1)!=1 || byte!=i || read(fd,&byte,1)!=0) return 18;
                    if (write(fd,"!",1)!=-1 || lseek(fd,0,SEEK_SET)!=0 || write(fd,"!",1)!=-1) return 19;
                    close(fd);
                }
            } else if (read(0,&byte,1)!=1 || byte!=255 || read(0,&byte,1)!=0) return 14;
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
            let image_path=env::arg(2);
            let mut image=vec::new(u8);
            assert fs::read(&image_path,&mut image);
            let mut data=vec::new(u8);
            vec::push(&mut data,u8(255));
            let mut files=vec::new(u8);
            vec::push(&mut files,u8(1));
            while vec::len(&files)<8 {vec::push(&mut files,u8(0));}
            vec::push(&mut files,u8(1));
            vec::push(&mut files,u8(1));
            while vec::len(&files)<17 {vec::push(&mut files,u8(0));}
            vec::push(&mut files,u8(5));
            let mut output=vec::new(u8);
            if env::count()==5 {
                assert fs::lock(&here,false);
                vec::push(&mut output,u8(42));
                assert !process::image(&mut output);
                assert vec::len(&output)==1 && vec::pop(&mut output)==u8(42);
                assert fs::unlock();
                assert process::image(&mut output);
                assert vec::get(&output,0)==u8(127);
                return;
            }
            if env::count()==4 {
                vec::push(&mut output,u8(42));
                assert process::run(&command,&data,&mut output)== -24;
                assert process::run_quiet(&command,&data,&mut output)== -24;
                assert process::run_image(&image,&data,&mut output)== -24;
                assert process::run_files(&command,&files,&mut output)== -24;
                assert vec::pop(&mut output)==u8(42);
                assert fs::lock(&here,false);
                assert fs::read(&path,&mut command);
                assert fs::unlock();
                return;
            }
            let mut i=0;
            while i<12 {
                if i%2==0 { assert fs::lock(&here,false); }
                let quiet=process::run_quiet(&command,&data,&mut output);
                assert quiet== -4096;
                assert vec::len(&output)==0;
                let code=process::run(&command,&data,&mut output);
                assert code==269;
                assert vec::len(&output)==1;
                assert vec::pop(&mut output)==u8(255);
                assert process::run_image(&image,&data,&mut output)==269;
                assert vec::len(&output)==1;
                assert vec::pop(&mut output)==u8(255);
                assert process::run_files(&command,&files,&mut output)==269;
                assert vec::len(&output)==1;
                assert vec::pop(&mut output)==u8(5);
                if i%2==0 { assert fs::unlock(); }
                i=i+1;
            }
            return;
        }
    "#;
    for run in hosted(dir, program) {
        // Eight closed-stdio masks, then leave two or one available descriptors.
        for mask in 0..=9 {
            let mut launch = Command::new(dir.join("launcher"));
            launch
                .current_dir(dir)
                .env_clear()
                .env("XENO_PROBE", "from parent")
                .arg(mask.to_string())
                .arg(run.get_program())
                .args(run.get_args())
                .args(["cmd", ".", "child"]);
            if mask == 8 {
                launch.arg("expect EMFILE");
            } else if mask == 9 {
                launch.args(["reserve last descriptor", "expect EMFILE"]);
            }
            let output = child::output(&mut launch);
            assert!(output.status.success(), "{launch:?} -> {output:?}");
            assert!(output.stdout.is_empty());
            let expected = if mask < 4 { 36 } else { 0 };
            assert_eq!(output.stderr, vec![b'X'; expected], "{launch:?}");
        }
    }
}

pub fn check_exchange(hosted: impl FnOnce(&Path, &str) -> Vec<Command>) {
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

pub const ABI_NAMES: &str = r#"
    extern "C" fn waitpid(n:i64)->i64;
    extern "C" fn pipe2(n:i64)->i64;
    extern "C" fn dup2(n:i64)->i64;
    extern "C" fn signal(n:i64)->i64;
    pub extern "C" fn process()->i64 {return 42;}
    fn main()->i64 {
        let process=vec::new(u8);
        let mut out=vec::new(u8);
        assert process::run(&process,&process,&mut out)== -22;
        return process();
    }
"#;
