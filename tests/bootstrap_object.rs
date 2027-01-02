#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use tempfile::TempDir;

fn success(cmd: &mut Command) -> Vec<u8> {
    let result = cmd.output().unwrap();
    assert!(result.status.success(), "{cmd:?}\n{result:?}");
    result.stdout
}

fn compiler() -> Command {
    Command::new(std::env::var_os("CC").unwrap_or_else(|| "cc".into()))
}

struct Session {
    work: TempDir,
}

impl Session {
    fn path(&self, name: &str) -> PathBuf {
        self.work.path().join(name)
    }

    fn invoke(&self, exe: &str, input: &[u8]) -> Output {
        let path = self.path("input");
        fs::write(&path, input).unwrap();
        Command::new(self.path(exe))
            .env("PATH", "/nonexistent")
            .stdin(Stdio::from(fs::File::open(path).unwrap()))
            .output()
            .unwrap()
    }

    fn bootstrap() -> Self {
        let session = Self {
            work: tempfile::tempdir().unwrap(),
        };
        let packed = success(&mut Command::new("scripts/bootstrap-native-source.py"));
        let source = String::from_utf8(packed).unwrap();
        let compiler = session.path("compiler.xeno");
        fs::write(&compiler, &source).unwrap();
        success(
            Command::new(env!("CARGO_BIN_EXE_xeno"))
                .arg("build")
                .arg(compiler)
                .arg("-o")
                .arg(session.path("stage1")),
        );
        let stream = include_str!("../bootstrap/cli/stream.xeno");
        assert!(source.contains(stream));
        let objects = source.replace(
            stream,
            "fn main(){let image=compile_object(read_source());publish_image(&image);return;}",
        );
        fs::write(session.path("objects.xeno"), &objects).unwrap();
        let stage2 = session.invoke("stage1", objects.as_bytes());
        fs::remove_file(session.path("stage1")).unwrap();
        assert!(stage2.status.success(), "{stage2:?}");
        let tool = session.path("xenoc-obj");
        fs::write(&tool, stage2.stdout).unwrap();
        fs::set_permissions(&tool, fs::Permissions::from_mode(0o700)).unwrap();
        session
    }

    fn object(&self, source: &str, name: &str) -> PathBuf {
        let output = self.invoke("xenoc-obj", source.as_bytes());
        assert!(output.status.success(), "{output:?}");
        assert!(output.stdout.starts_with(b"\x7fELF\x02\x01\x01"));
        assert_eq!(
            &output.stdout[16..20],
            &[1, 0, 62, 0],
            "expected x86-64 ET_REL"
        );
        let path = self.path(name);
        fs::write(&path, output.stdout).unwrap();
        path
    }

    fn client(&self, source: &str, client: &str) -> PathBuf {
        let obj = self.object(source, "unit.o");
        let header = xeno::compile(source).unwrap().c_header();
        fs::write(self.path("api.h"), header).unwrap();
        fs::write(
            self.path("client.c"),
            format!("#include \"api.h\"\n{client}"),
        )
        .unwrap();
        success(
            compiler()
                .args([
                    "-std=c11",
                    "-O3",
                    "-Wall",
                    "-Wextra",
                    "-Werror",
                    "-pedantic-errors",
                ])
                .arg(self.path("client.c"))
                .arg(&obj)
                .arg("-o")
                .arg(self.path("program")),
        );
        obj
    }

    fn link(&self, object: &Path, flags: &[&str]) {
        success(
            compiler()
                .args(flags)
                .arg(object)
                .arg("-o")
                .arg(self.path("program")),
        );
    }
}

#[test]
fn linked_application_runs_after_self_hosted_compilation() {
    let session = Session::bootstrap();
    let object = session.object("fn main()->i64{return 42;}", "main.o");
    let sections = success(Command::new("readelf").args(["-SW"]).arg(&object));
    for name in [".text", ".symtab", ".strtab", ".note.GNU-stack"] {
        assert!(String::from_utf8_lossy(&sections).contains(name));
    }
    assert!(!String::from_utf8_lossy(&sections).contains(".bss"));
    for mode in ["-pie", "-no-pie", "-static"] {
        session.link(&object, &[mode]);
        let run = session.invoke("program", b"");
        assert!(run.status.success(), "{mode}: {run:?}");
        assert_eq!(run.stdout, b"42\n");
        assert!(run.stderr.is_empty());
    }
}

#[test]
fn linked_entry_preserves_arguments_and_returns_to_the_host() {
    let session = Session::bootstrap();
    let object = session.object(
        r#"fn main()->i64 {
        let path=env::arg(1);
        return env::count()+i64(vec::get(&path,1));
    }"#,
        "args.o",
    );
    session.link(&object, &["-pie"]);
    let run = success(Command::new(session.path("program")).args(["alpha", "A("]));
    assert_eq!(run, b"42\n");
}

#[test]
fn linked_object_compiler_reproduces_its_own_object_without_tools() {
    let session = Session::bootstrap();
    let source = fs::read_to_string(session.path("objects.xeno")).unwrap();
    let object = session.object(&source, "compiler.o");
    session.link(&object, &["-pie"]);
    let rebuilt = session.invoke("program", source.as_bytes());
    assert!(rebuilt.status.success(), "{rebuilt:?}");
    assert!(
        rebuilt.stdout == fs::read(&object).unwrap(),
        "object fixed point differs"
    );
    fs::write(&object, rebuilt.stdout).unwrap();
    session.link(&object, &["-static"]);
    let example = include_str!("../examples/verified/vector_window.xeno");
    let output = session.invoke("program", example.as_bytes());
    assert!(output.status.success(), "{output:?}");
    fs::write(&object, output.stdout).unwrap();
    session.link(&object, &["-pie"]);
    let run = session.invoke("program", b"");
    assert!(run.status.success(), "{run:?}");
    assert_eq!(run.stdout, b"42\n");
}

#[test]
fn exported_scalar_links_from_static_and_shared_libraries() {
    let session = Session::bootstrap();
    let obj = session.object(include_str!("../examples/ffi/math.xeno"), "math.o");
    let symbols = success(Command::new("nm").args(["-g", "--defined-only"]).arg(&obj));
    let globals = String::from_utf8(symbols).unwrap();
    assert_eq!(globals.lines().count(), 1, "{globals}");
    assert!(globals.ends_with(" T v_add\n"), "{globals}");
    let header = session.path("xeno_math.h");
    fs::write(
        header,
        "#include <stdint.h>\nint64_t v_add(int64_t,int64_t);\n",
    )
    .unwrap();
    let archive = session.path("libmath.a");
    success(Command::new("ar").arg("crsD").arg(&archive).arg(&obj));
    let shared = session.path("libmath.so");
    success(
        compiler()
            .args(["-shared", "-Wl,-z,defs,-z,text"])
            .arg(&obj)
            .arg("-o")
            .arg(&shared),
    );
    for library in [archive, shared] {
        success(
            compiler()
                .arg("-I")
                .arg(session.work.path())
                .arg("examples/ffi/caller.c")
                .arg(library)
                .arg("-o")
                .arg(session.path("program")),
        );
        let out = session.invoke("program", b"");
        assert!(out.status.success(), "{out:?}");
        assert_eq!(out.stdout, b"42\n");
    }
}

#[test]
fn library_host_access_is_rejected_at_the_builtin_without_object_bytes() {
    let session = Session::bootstrap();
    for expr in [
        "env::count()",
        "env::arg(0)",
        "fs::read(&path,&mut data)",
        "fs::list(&path,&mut data)",
        "fs::create(&path,&path,false)",
    ] {
        let source = format!(
            "pub extern \"C\" fn test_host(){{let path=vec::new(u8);let mut data=vec::new(u8);let y={expr};return;}}"
        );
        let offset = source.find(expr).unwrap();
        let err = session.invoke("xenoc-obj", source.as_bytes());
        assert_eq!(err.status.code(), Some(1), "{source}");
        assert_eq!(
            String::from_utf8(err.stdout).unwrap(),
            format!("\n#error byte {offset} host operations require an executable\n"),
            "{source}"
        );
    }
}

#[test]
fn called_imports_need_real_linker_resolution() {
    let session = Session::bootstrap();
    let src = include_str!("../examples/ffi/use_host.xeno");
    let obj = session.object(&format!("extern \"C\" fn unused_symbol();\n{src}"), "app.o");
    let rel = String::from_utf8(success(Command::new("readelf").args(["-rW"]).arg(&obj))).unwrap();
    assert!(
        rel.contains("R_X86_64_PLT32") && rel.contains("c_add - 4"),
        "{rel}"
    );
    let undef = String::from_utf8(success(Command::new("nm").arg("-u").arg(&obj))).unwrap();
    assert_eq!(undef.trim(), "U c_add");
    let fail = compiler()
        .arg(&obj)
        .arg("-o")
        .arg(session.path("missing"))
        .output()
        .unwrap();
    assert!(!fail.status.success());
    assert!(String::from_utf8_lossy(&fail.stderr).contains("c_add"));
    for flag in ["-pie", "-static"] {
        session.link(&obj, &[flag, "examples/ffi/host.c"]);
        let out = session.invoke("program", b"");
        assert!(out.status.success(), "{out:?}");
        assert_eq!(out.stdout, b"42\n");
    }
}

#[test]
fn integer_callbacks_cross_both_registers_and_stack() {
    use std::fmt::Write;
    let session = Session::bootstrap();
    let mut source = String::from(
        r#"
        extern "C" fn host(a:i8,b:u8,c:i16,d:u16,e:i32,f:u32,g:i64,h:u64,i:u8);
        pub extern "C" fn mix(a:i8,b:u8,c:i16,d:u16,e:i32,f:u32,g:i64,h:u64,i:u8)
            requires a==i8(-128) && i==u8(42);
        {host(a,b,c,d,e,f,g,h,i);return;}
        pub extern "C" fn answer()->i64{return 42;}
        extern "C" fn unused();
    "#,
    );
    let mut client = String::from(
        r#"
        #include <stdlib.h>
        #include <stdio.h>
        void host(int8_t a,uint8_t b,int16_t c,uint16_t d,int32_t e,uint32_t f,int64_t g,uint64_t h,uint8_t i){
            if(a!=INT8_MIN || b!=UINT8_MAX || c!=INT16_MIN || d!=UINT16_MAX ||
                e!=INT32_MIN || f!=UINT32_MAX || g!=INT64_MIN || h!=UINT64_MAX || i!=answer()) abort();
            putchar('A');
        }"#,
    );
    let mut main = String::from(
        r#"int main(void){
        mix(INT8_MIN,UINT8_MAX,INT16_MIN,UINT16_MAX,INT32_MIN,UINT32_MAX,INT64_MIN,UINT64_MAX,42);
    "#,
    );
    for bits in [8, 16, 32, 64] {
        for (prefix, cty, bound) in [
            ("i", "int", format!("INT{bits}_MIN")),
            ("u", "uint", format!("UINT{bits}_MAX")),
        ] {
            let ty = format!("{prefix}{bits}");
            let c = format!("{cty}{bits}_t");
            writeln!(
                source,
                r#"extern "C" fn send_{ty}(x:{ty})->{ty};
                pub extern "C" fn pass_{ty}(x:{ty})->{ty}{{
                    let answer=send_{ty}(x);
                    assert answer==x;
                    return send_{ty}(answer);
                }}"#
            )
            .unwrap();
            writeln!(
                client,
                "{c} send_{ty}({c} x){{if(x!={bound}) abort(); return x;}}"
            )
            .unwrap();
            writeln!(main, "if(pass_{ty}({bound})!={bound}) return 1;").unwrap();
        }
    }
    let obj = session.client(&source, &format!("{client}\n{main}return 0;}}"));
    let out = session.invoke("program", b"");
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"A");
    let rel = String::from_utf8(success(Command::new("readelf").args(["-rW"]).arg(obj))).unwrap();
    assert_eq!(rel.matches("R_X86_64_PLT32").count(), 9);
}

#[test]
fn project_linker_selects_archive_members_and_resolves_shared_dependencies() {
    let session = Session::bootstrap();
    session.object(r#"pub extern "C" fn add(n:i64)->i64{return n+1;}"#, "add.o");
    session.object(
        r#"extern "C" fn missing();
        pub extern "C" fn never_called(){missing();return;}"#,
        "unused.o",
    );
    session.object(
        r#"extern "C" fn add(n:i64)->i64;
        pub extern "C" fn answer()->i64{return add(41);}"#,
        "api.o",
    );
    session.object(
        r#"extern "C" fn answer()->i64;
        fn main()->i64{return answer();}"#,
        "app.o",
    );
    let link = |kind: &str, name: &str, objects: &[&str]| {
        success(
            Command::new(env!("CARGO_BIN_EXE_xeno"))
                .current_dir(session.work.path())
                .args(["link", "--emit", kind, "-o", name])
                .args(objects),
        );
    };
    link("static", "libadd.a", &["add.o", "unused.o"]);
    link("exe", "from_archive", &["app.o", "api.o", "libadd.a"]);
    link("shared", "libadd.so", &["add.o"]);
    link("shared", "libapi.so", &["api.o", "libadd.so"]);
    link("exe", "from_shared", &["app.o", "libapi.so"]);
    for exe in ["from_archive", "from_shared"] {
        let out = session.invoke(exe, b"");
        assert!(out.status.success(), "{exe}: {out:?}");
        assert_eq!(out.stdout, b"42\n");
    }
}

fn ffi_example(session: &Session, name: &str) {
    let xeno = fs::read_to_string(format!("examples/ffi/{name}.xeno")).unwrap();
    let client = fs::read_to_string(format!("examples/ffi/{name}.c")).unwrap();
    session.client(
        &xeno,
        client
            .strip_prefix(&format!("#include \"{name}.h\""))
            .unwrap(),
    );
    let run = session.invoke("program", b"");
    assert!(run.status.success(), "{name}: {run:?}");
    assert!(
        run.stderr.is_empty() && run.stdout.is_empty(),
        "{name}: {run:?}"
    );
}

#[test]
fn by_value_records_cross_the_boundary_in_both_directions() {
    let session = Session::bootstrap();
    for example in ["records", "arrays", "header"] {
        ffi_example(&session, example);
    }
}

#[test]
fn register_rollback_and_hidden_result_pointers_survive_nested_calls() {
    let session = Session::bootstrap();
    session.client(
        r#"
        pub struct Pair { first: i64, second: u64 }
        pub struct Photo { pixels: [u8; 17] }
        extern "C" fn c_pair(a:i8, b:u16, c:i32, d:i64, e:u64, p:Pair, tail:i16)->Pair;
        extern "C" fn c_photo(a:i8, b:u16, c:i32, d:i64, p:Pair, tail:i16, frame:Photo)->Photo;
        pub extern "C" fn v_pair(a:i8, b:u16, c:i32, d:i64, e:u64, p:Pair, tail:i16)->Pair {
            return c_pair(a,b,c,d,e,p,tail);
        }
        pub extern "C" fn v_photo(a:i8, b:u16, c:i32, d:i64, p:Pair, tail:i16, frame:Photo)->Photo {
            let mut x = c_photo(a,b,c,d,p,tail,frame);
            x.pixels[0] = u8(42);
            return x;
        }
        "#,
        r#"
        struct Pair c_pair(int8_t a, uint16_t b, int32_t c, int64_t d, uint64_t e,
                           struct Pair p, int16_t tail) {
            if (a != -1 || b != UINT16_MAX || c != INT32_MIN || d != 7 ||
                e != UINT64_MAX || tail != -17) return (struct Pair){0,0};
            return (struct Pair){p.first+1,p.second-1};
        }
        struct Photo c_photo(int8_t a, uint16_t b, int32_t c, int64_t d,
                             struct Pair p, int16_t tail, struct Photo frame) {
            struct Pair result = v_pair(a,b,c,d,UINT64_MAX,p,tail);
            if (result.first == -41 && result.second == UINT64_MAX - 3)
                frame.pixels[16] += 1;
            return frame;
        }
        int main(void) {
            struct Pair p = {-42, UINT64_MAX - 2};
            struct Photo input = {{[16]=41}};
            struct Box { struct Photo image; uint8_t guard[7]; };
            struct Box out = {{{0}}, {1,2,3,4,5,6,7}};
            out.image = v_photo(-1,UINT16_MAX,INT32_MIN,7,p,-17,input);
            if (out.image.pixels[0] != 42 || out.image.pixels[16] != 42) return 1;
            if (input.pixels[0] || input.pixels[16] != 41) return 2;
            for (int i=0; i<7; i++) if (out.guard[i] != i+1) return 3;
            return 0;
        }"#,
    );
    let run = session.invoke("program", b"");
    assert!(run.status.success(), "{run:?}");
}

#[test]
fn borrowed_windows_cross_both_call_directions() {
    let session = Session::bootstrap();
    for example in ["buffers", "wire", "vector_window"] {
        ffi_example(&session, example);
    }
}

#[test]
fn paired_arguments_can_straddle_a_register_and_the_stack_after_a_record() {
    let session = Session::bootstrap();
    session.client(
        r#"
        pub struct Pair { first: i64, last: i64 }
        extern "C" fn adjust(a:i64,b:i64,c:i64,d:i64,e:i64,p:Pair,#[ptr_len] data:&mut [u16],tail:i8)->i64;
        pub extern "C" fn copy(a:i64,b:i64,c:i64,d:i64,e:i64,p:Pair,#[ptr_len] data:&mut [u16],tail:i8)->i64
            requires data.len()==4;
            ensures data[1]==old(data[1])+u16(1);
        {
            return adjust(a,b,c,d,e,p,&mut data[1..],tail);
        }"#,
        r#"
        int64_t adjust(int64_t a,int64_t b,int64_t c,int64_t d,int64_t e,struct Pair p,
                       uint16_t *data,size_t count,int8_t tail) {
            if (count!=3 || data[0]!=41 || data[2]!=17) return -1;
            data[0]++;
            return a+b+c+d+e+p.first+p.last+tail;
        }
        int main(void) {
            uint16_t values[4]={11,41,0,17};
            int64_t sum=copy(1,2,3,4,5,(struct Pair){-1,30},values,4,-2);
            return sum!=42 || values[0]!=11 || values[1]!=42 || values[3]!=17;
        }"#,
    );
    let run = session.invoke("program", b"");
    assert!(run.status.success(), "{run:?}");
}

#[test]
fn c_buffer_checks_precede_contracts_and_report_the_export_name() {
    let session = Session::bootstrap();
    let source = r#"
    pub extern "C" fn check_ranges(#[ptr_len] head:&[u8], #[ptr_len] same:&[u8],
        #[ptr_len] work:&mut [u32], #[ptr_len] end:&mut [u16], value:i64)->i64
        requires value==0;
    {
        return head.len()+same.len()+work.len()+end.len();
    }"#;
    session.client(
        source,
        r#"
        #include <stdio.h>
        int main(void) {
            uint32_t words[4]={0};
            uint8_t *p=(uint8_t *)words;
            uint16_t *q=(uint16_t *)(words+3);
            switch(getchar()){
                case EOF:
                    if(check_ranges(p,4,p+1,3,words+1,2,q,2,0)!=11) return 1;
                    if(check_ranges(p+1,0,p,0,words,4,(uint16_t *)p,0,0)!=4) return 2;
                    return check_ranges(NULL,0,NULL,0,NULL,0,NULL,0,0)!=0;
                case 'l': check_ranges(p,0,p,0,words,16385,NULL,0,1); break;
                case 's': check_ranges(p,0,p,0,NULL,SIZE_MAX,NULL,0,1); break;
                case 'n': check_ranges(p,0,p,0,NULL,1,NULL,0,1); break;
                case 'a': check_ranges(p,0,p,0,(uint32_t *)((uintptr_t)p+1),1,NULL,0,1); break;
                case 'x': check_ranges(p,0,p,0,(uint32_t *)(UINTPTR_MAX-3),1,NULL,0,1); break;
                case 'f': check_ranges(p,5,p,0,words+1,1,q,2,1); break;
                case 'm': check_ranges(p,4,p+1,4,words+1,1,q,2,1); break;
                case 'b': check_ranges(p,4,p,4,words+1,3,q,1,1); break;
                case 't': check_ranges(p,4,p,4,words+1,2,(uint16_t *)p,1,1); break;
                case 'v': check_ranges(p,8,p,4,words+1,2,NULL,1,1); break;
                case 'p': check_ranges(p,4,p,4,words+1,2,q,2,1); break;
            }
            return 0;
        }"#,
    );
    let pass = session.invoke("program", b"");
    assert!(pass.status.success(), "{pass:?}");
    for (input, message) in [
        ("l", "C buffer too long"),
        ("s", "C buffer too long"),
        ("n", "null C buffer"),
        ("a", "misaligned C buffer"),
        ("x", "C buffer address overflow"),
        ("f", "overlapping C buffers"),
        ("m", "overlapping C buffers"),
        ("b", "overlapping C buffers"),
        ("t", "overlapping C buffers"),
        ("v", "null C buffer"),
        ("p", "precondition failed"),
    ] {
        let run = session.invoke("program", input.as_bytes());
        let pos = source
            .find(if input == "p" { "==0" } else { "check_ranges" })
            .unwrap();
        assert_eq!(run.status.code(), Some(1), "{input}: {run:?}");
        assert!(run.stdout.is_empty(), "{input}: {run:?}");
        assert_eq!(
            String::from_utf8(run.stderr).unwrap(),
            format!("error at byte {pos}: {message}\n"),
            "{input}"
        );
    }
}

#[test]
fn pointer_count_limits_use_the_size_of_each_integer_element() {
    let session = Session::bootstrap();
    let source = r#"
        pub extern "C" fn update(
            #[ptr_len] a:&mut [i8], #[ptr_len] b:&mut [u8],
            #[ptr_len] c:&mut [i16], #[ptr_len] d:&mut [u16],
            #[ptr_len] e:&mut [i32], #[ptr_len] f:&mut [u32],
            #[ptr_len] g:&mut [i64], #[ptr_len] h:&mut [u64], v:u64
        )->u64 {
            a[a.len()-1]=i8(-1); b[b.len()-1]=u8(255);
            c[c.len()-1]=i16(-2); d[d.len()-1]=u16(0xfffe);
            e[e.len()-1]=i32(-3); f[f.len()-1]=u32(0xffff_fffd);
            g[g.len()-1]=-4;
            let before=h[h.len()-1];
            h[h.len()-1]=v;
            return before;
        }"#;
    session.client(
        source,
        r#"
        #include <stdio.h>
        int main(void) {
            static int8_t a[65536]; static uint8_t b[65536];
            static int16_t c[32768]; static uint16_t d[32768];
            static int32_t e[16384]; static uint32_t f[16384];
            static int64_t g[8192]; static uint64_t h[8192]={[8191]=UINT64_MAX};
            int k=getchar();
            uint64_t prev=update(a,65536+(k=='a'),b,65536+(k=='b'),
                                 c,32768+(k=='c'),d,32768+(k=='d'),
                                 e,16384+(k=='e'),f,16384+(k=='f'),
                                 g,8192+(k=='g'),h,8192+(k=='h'),42);
            if(a[65535]!=-1 || b[65535]!=255 || c[32767]!=-2 || d[32767]!=65534) return 1;
            if(e[16383]!=-3 || f[16383]!=UINT32_MAX-2 || g[8191]!=-4) return 2;
            return prev!=UINT64_MAX || h[8191]!=42;
        }"#,
    );
    let pass = session.invoke("program", b"");
    assert!(pass.status.success(), "{pass:?}");
    for &which in b"abcdefgh" {
        let run = session.invoke("program", &[which]);
        let pos = source.find("update").unwrap();
        assert_eq!(run.status.code(), Some(1), "{which}: {run:?}");
        assert_eq!(
            String::from_utf8(run.stderr).unwrap(),
            format!("error at byte {pos}: C buffer too long\n")
        );
    }
}

#[test]
fn callbacks_recover_program_arguments_when_the_host_uses_r12() {
    let session = Session::bootstrap();
    let app = session.object(
        r#"
        extern "C" fn call_back()->i64;
        pub extern "C" fn args_value()->i64 {
            if env::count()==0 {return -1;}
            let first=env::arg(0);
            return env::count()+i64(vec::get(&first,0));
        }
        fn main()->i64 {
            assert args_value()==42;
            return call_back();
        }"#,
        "args.o",
    );
    let relocs =
        String::from_utf8(success(Command::new("readelf").args(["-Wr"]).arg(&app))).unwrap();
    assert_eq!(relocs.matches("R_X86_64_PC32").count(), 2, "{relocs}");
    assert_eq!(relocs.matches(".bss - 4").count(), 2, "{relocs}");
    assert!(
        relocs.contains("R_X86_64_PLT32") && relocs.contains("call_back - 4"),
        "{relocs}"
    );
    // The ABI permits the host to reuse r12 between its own save and restore.
    let host = session.path("host.S");
    fs::write(
        &host,
        r#"
        .text
        .global call_back
        call_back:
            push %r12
            lea empty(%rip), %r12
            call args_value
            lea empty(%rip), %rcx
            cmp %rcx, %r12
            je saved
            mov $-2, %rax
        saved:
            pop %r12
            ret
        empty:
            .quad 0
        .section .note.GNU-stack,"",@progbits
        "#,
    )
    .unwrap();
    for flag in ["-pie", "-no-pie", "-static"] {
        session.link(&app, &[flag, host.to_str().unwrap()]);
        let run = success(Command::new(session.path("program")).args(["(", "extra"]));
        assert_eq!(run, b"42\n");
    }
}

#[test]
fn host_arguments_survive_nested_calls_with_hidden_results_and_buffers() {
    let session = Session::bootstrap();
    let app = session.object(
        r#"
        pub struct Packet { data:[u8;17] }
        extern "C" fn call_back()->i64;
        pub extern "C" fn receive(#[ptr_len] out:&mut [u8], #[ptr_len] input:&[u8])->Packet {
            let arg=env::arg(0);
            out[1]=vec::get(&arg,0);
            let mut result_buffer=Packet { data:[u8(0);17] };
            result_buffer.data[16]=out[1]+input[0];
            return result_buffer;
        }
        fn main()->i64 {return call_back()+env::count();}"#,
        "args.o",
    );
    let host = session.path("host.c");
    fs::write(
        &host,
        r#"
        #include <stdint.h>
        #include <stddef.h>
        struct Packet { uint8_t data[17]; };
        extern struct Packet receive(uint8_t *,size_t,const uint8_t *,size_t);
        int64_t call_back(void) {
            uint8_t out[3]={0};
            uint8_t in[1]={1};
            struct Packet p=receive(out,3,in,1);
            if (out[1]!=40) return -1;
            return p.data[16];
        }"#,
    )
    .unwrap();
    session.link(&app, &["-pie", host.to_str().unwrap()]);
    let run = success(Command::new(session.path("program")).arg("("));
    assert_eq!(run, b"42\n");
    let err = session.invoke("program", b"");
    assert_eq!(err.status.code(), Some(1), "{err:?}");
    assert!(String::from_utf8_lossy(&err.stderr).contains("argument index out of bounds"));
}
