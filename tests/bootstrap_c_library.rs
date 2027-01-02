#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

#[path = "support/axioms.rs"]
mod axioms;
#[path = "support/child.rs"]
mod child;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Output},
};

fn success(output: Output) -> Vec<u8> {
    assert!(output.status.success(), "{output:?}");
    output.stdout
}

fn compiler(dir: &Path, target: &str) {
    let packed = success(
        Command::new("scripts/bootstrap-native-source.py")
            .arg(format!("--{target}"))
            .output()
            .unwrap(),
    );
    let source = String::from_utf8(packed).unwrap();
    let program =
        xeno::compile(&source).unwrap_or_else(|d| panic!("{}", d.render(target, &source)));
    let path = dir.join(target);
    fs::write(&path, program.emit_elf().unwrap()).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

fn consumer(dir: &Path) {
    consumer_call(dir, "c::build(input, env::count() == 2)");
}

fn consumer_call(dir: &Path, call: &str) {
    compiler(dir, "driver");
    let project = dir.join("tools");
    let mut driver = Command::new(dir.join("driver"));
    driver.env_clear().args(["bootstrap", "-o"]).arg(&project);
    success(child::output(&mut driver));
    fs::write(
        project.join("src/main.xeno"),
        r#"fn main() {
            let mut input = vec::new();
            let mut b = io::read();
            while b >= 0 { vec::push(&mut input, b); b = io::read(); }
            let image = ENTRY;
            let path = env::arg(0);
            assert fs::create(&path, &image, false);
            return;
        }"#
        .replace("ENTRY", call),
    )
    .unwrap();
    success(child::output(
        Command::new(dir.join("driver"))
            .env_clear()
            .current_dir(dir)
            .args(["build", "tools", "--locked", "--offline", "-o", "consumer"]),
    ));
}

fn emit(dir: &Path, command: &mut Command, source: &str) -> Output {
    let input = dir.join("source");
    fs::write(&input, source).unwrap();
    child::output(command.env_clear().stdin(fs::File::open(input).unwrap()))
}

fn compile_and_run(dir: &Path, client: Option<&str>) -> Vec<u8> {
    let mut cc = Command::new(std::env::var_os("CC").unwrap_or_else(|| "cc".into()));
    cc.args(["-std=c11", "-Isrc/backends/c"])
        .arg(dir.join("out.c"));
    if let Some(path) = client {
        cc.arg("-iquote").arg(dir).arg(path);
    }
    let program = dir.join("program");
    success(cc.arg("-o").arg(&program).output().unwrap());
    success(child::output(Command::new(program).env_clear()))
}

#[test]
fn both_c_emitters_preserve_padded_bytes_across_vector_growth() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    compiler(dir, "c");
    let source = r#"fn main() {
        let mut bytes=env::arg(0);
        vec::push(&mut bytes,u8(42));
        while vec::len(&bytes)%16!=12 { vec::push(&mut bytes,u8(0)); }
        let mut i=0;
        while i<4 { vec::push(&mut bytes,u8(i)); i=i+1; }
        let mut j=0;
        while j<vec::len(&bytes) { io::write(i64(vec::get(&bytes,j))); j=j+1; }
        return;
    }"#;
    let seed = xeno::compile(source)
        .unwrap()
        .emit_c(xeno::NativeTarget::Executable)
        .unwrap();
    let streamed = success(emit(dir, &mut Command::new(dir.join("c")), source));
    for code in [seed.as_bytes(), &streamed] {
        let file = dir.join("bytes.c");
        let app = dir.join("bytes");
        fs::write(&file, code).unwrap();
        success(
            Command::new(std::env::var_os("CC").unwrap_or_else(|| "cc".into()))
                .args(["-std=c11", "-O3", "-Werror", "-Isrc/backends/c"])
                .arg(&file)
                .arg("-o")
                .arg(&app)
                .output()
                .unwrap(),
        );
        for (len, total) in [(0, 16), (11, 16), (12, 32), (15, 32), (4096, 4112)] {
            let arg = "x".repeat(len);
            let mut expected = arg.as_bytes().to_vec();
            expected.push(42);
            expected.resize(total - 4, 0);
            expected.extend([0, 1, 2, 3]);
            assert_eq!(
                success(child::output(Command::new(&app).arg(arg))),
                expected
            );
        }
    }
}

#[test]
fn a_locked_consumer_receives_the_same_c_bytes_as_the_streaming_compiler() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    consumer(dir);
    compiler(dir, "c");
    let dep = "pub fn read(xs:&[u8])->i64 {return i64(xs[0]);}";
    let root = r#"fn main()->i64 {
        let xs=[u8(42),u8(1)];
        assert -9223372036854775807 == -9223372036854775808 + 1;
        assert u64(0xffff_ffff_ffff_ffff) == ~u64(0);
        io::println("汉字\0\"");
        return dep::read(&xs[..]);
    }"#;
    let input = format!(
        "#!xeno-project-v1\n2\ndep {} 0\n{dep}\napp {} 1 0\n{root}\n",
        dep.len(),
        root.len()
    );
    let expected = success(emit(dir, &mut Command::new(dir.join("c")), &input));
    let file = dir.join("out.c");
    let output = emit(dir, Command::new(dir.join("consumer")).arg(&file), &input);
    assert!(success(output).is_empty());
    assert_eq!(fs::read(&file).unwrap(), expected);
    assert_eq!(compile_and_run(dir, None), "汉字\0\"\n42\n".as_bytes());
}

fn optimized(dir: &Path, file: &Path) -> std::path::PathBuf {
    let exe = dir.join("app");
    success(
        Command::new(std::env::var_os("CC").unwrap_or_else(|| "cc".into()))
            .args(["-std=c11", "-O3", "-Werror", "-Isrc/backends/c"])
            .arg(file)
            .arg("-o")
            .arg(&exe)
            .output()
            .unwrap(),
    );
    exe
}

#[test]
fn literal_divisors_need_no_dynamic_branch_and_never_affect_the_next_function() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    consumer(dir);
    compiler(dir, "c");
    // Right operands reuse temporary number two. Erased proof clauses
    // also allocate that number for the positive literals in their bounds.
    let dep = r#"pub fn thirds(x:i64)->i64 {return x/3;}
        pub fn divide(v:&mut [i64],x:i64,y:i64)->i64 modifies v[0..1]; {return x/y;}
        pub fn modulo(x:i64,z:i64)->i64 decreases 0+1; {return x%z;}
        pub fn mod5(x:u64)->u64 {return x%u64(5);}
        pub fn rem(x:u64,y:u64)->u64 {return x%y;}"#;
    let root = r#"fn main()->i64 {
        let y=io::read();
        let mut v=[0];
        assert -9223372036854775808 / 1 == -9223372036854775808;
        assert u64(0xffff_ffff_ffff_ffff) / u64(1) == ~u64(0);
        assert dep::mod5(u64(0xffff_ffff_ffff_ffff))==u64(0);
        if y<0 {return dep::divide(&mut v[..],-9223372036854775808,y);}
        if y==7 {return dep::thirds(126);}
        if y==8 {return i64(dep::rem(u64(42),u64(0)));}
        if y==9 {return dep::modulo(42,0);}
        return dep::divide(&mut v[..],84,y);
    }"#;
    let input = format!(
        "#!xeno-project-v1\n2\ndep {} 0\n{dep}\napp {} 1 0\n{root}\n",
        dep.len(),
        root.len()
    );
    let streamed = success(emit(dir, &mut Command::new(dir.join("c")), &input));
    let file = dir.join("out.c");
    success(emit(
        dir,
        Command::new(dir.join("consumer")).arg(&file),
        &input,
    ));
    assert_eq!(fs::read(&file).unwrap(), streamed);
    let text = String::from_utf8(streamed).unwrap();
    assert_eq!(text.matches("__builtin_constant_p(").count(), 3);
    assert_eq!(text.matches("\"division by zero\"").count(), 3);
    let exe = optimized(dir, &file);
    for input in ["\x07", "\x02"] {
        assert_eq!(success(emit(dir, &mut Command::new(&exe), input)), b"42\n");
    }
    for (input, op, message) in [
        ("", "/y", "integer overflow"),
        ("\0", "/y", "division by zero"),
        ("\x08", "%y", "division by zero"),
        ("\x09", "%z", "division by zero"),
    ] {
        let failed = emit(dir, &mut Command::new(&exe), input);
        let pos = dep.find(op).unwrap();
        assert_eq!(failed.status.code(), Some(1), "{failed:?}");
        assert!(failed.stdout.is_empty());
        assert_eq!(
            failed.stderr,
            format!("xeno: byte {pos}: {message}\n").as_bytes()
        );
    }
}

#[test]
fn bounded_i64_arithmetic_has_checked_range_proofs() {
    let output = Command::new("lean")
        .args(["-DwarningAsError=true", "proof/BoundedArithmetic.lean"])
        .output()
        .unwrap();
    axioms::check(
        output,
        &[
            "Xeno.BoundedArithmetic.literal",
            "Xeno.BoundedArithmetic.quotient",
            "Xeno.BoundedArithmetic.remainder",
            "Xeno.BoundedArithmetic.mask",
            "Xeno.BoundedArithmetic.addSub",
            "Xeno.BoundedArithmetic.counterexamples",
        ],
    );
}

#[test]
fn bounded_i64_operands_need_no_overflow_branch() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    compiler(dir, "c");
    let source = r#"fn half(x:i64)->i64 {return x/2+1;}
        fn diff(x:i64)->i64 {return 4611686018427387903-x/2;}
        fn rem(x:i64)->i64 {return x%4611686018427387904 + -4611686018427387904;}
        fn masked(x:i64)->i64 {return (x&4611686018427387903) - -4611686018427387904;}
        fn halves(x:i64,y:i64)->i64 {return x/2 + y/2;}
        fn main()->i64 {
            assert halves(-9223372036854775808,-9223372036854775808)==-9223372036854775808;
            assert masked(-1)==9223372036854775807;
            assert rem(-9223372036854775807)==-9223372036854775807;
            assert diff(-9223372036854775808)==9223372036854775807;
            assert half(-9223372036854775808)==-4611686018427387903;
            assert -4611686018427387904 + -4611686018427387904 == -9223372036854775808;
            return half(io::read()) - (io::read()%17);
        }"#;
    let bytes = success(emit(dir, &mut Command::new(dir.join("c")), source));
    let text = String::from_utf8_lossy(&bytes);
    // The call to half returns an unrestricted i64.
    assert!(!text.contains("__builtin_add_overflow("));
    assert_eq!(text.matches("__builtin_sub_overflow(").count(), 1);
    let file = dir.join("out.c");
    fs::write(&file, bytes).unwrap();
    let exe = optimized(dir, &file);
    assert_eq!(success(emit(dir, &mut Command::new(exe), "T\x01")), b"42\n");
}

#[test]
fn unbounded_operands_and_reused_temporary_numbers_still_trap_at_the_operation() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    compiler(dir, "c");
    consumer(dir);
    // The two constants and the next function's two arguments share numbers.
    let dep = r#"pub fn seed()->i64 {return 40+2;}
        pub fn sum(x:i64,y:i64)->i64 decreases 8/2+1; {return x+y;}
        fn post(v:&mut [i64],x:i64)->i64 modifies v[0..1]; ensures result==old(x)+1; {return x;}
        pub fn fail(op:i64)->i64 {
            if op==0 {return sum(9223372036854775807,1);}
            if op==1 {return -9223372036854775808/1 - 1;}
            if op==2 {return 4611686018427387904%4611686018427387905 - -4611686018427387904;}
            if op==3 {return (-1&4611686018427387904) - -4611686018427387904;}
            if op==4 {return (-1&-9223372036854775808) - 1;}
            if op==5 {return -4611686018427387905 + -4611686018427387904;}
            if op==6 {return 4611686018427387904 - -4611686018427387904;}
            if op==7 {return (-9223372036854775808/2) * -2;}
            if op==8 {return (4611686018427387903+4611686018427387903) + 2;}
            let mut v=[0];
            return post(&mut v[..],9223372036854775807);
        }"#;
    let root = "fn main()->i64 {assert dep::seed()==42;return dep::fail(io::read());}";
    let input = format!(
        "#!xeno-project-v1\n2\ndep {} 0\n{dep}\napp {} 1 0\n{root}\n",
        dep.len(),
        root.len()
    );
    let bytes = success(emit(dir, &mut Command::new(dir.join("c")), &input));
    let file = dir.join("out.c");
    success(emit(
        dir,
        Command::new(dir.join("consumer")).arg(&file),
        &input,
    ));
    assert_eq!(fs::read(&file).unwrap(), bytes);
    let exe = optimized(dir, &file);
    for (n, prefix) in [
        "return x",
        "/1 ",
        "%4611686018427387905 ",
        "&4611686018427387904) ",
        "&-9223372036854775808) ",
        "return -4611686018427387905 ",
        "return 4611686018427387904 ",
        "/2) ",
        "+4611686018427387903) ",
        "old(x)",
    ]
    .iter()
    .enumerate()
    {
        let pos = dep.find(prefix).unwrap() + prefix.len();
        let input = (n as u8 as char).to_string();
        let failed = emit(dir, &mut Command::new(&exe), &input);
        assert_eq!(failed.status.code(), Some(1), "case {n}: {failed:?}");
        assert!(failed.stdout.is_empty());
        assert_eq!(
            failed.stderr,
            format!("xeno: byte {pos}: integer overflow\n").as_bytes(),
            "case {n}"
        );
    }
}

#[test]
fn a_library_frame_requires_permission_for_imports_and_retains_c_callbacks_and_layouts() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    consumer(dir);
    let source = include_str!("../examples/ffi/arrays.xeno");
    let frame = format!("#!xeno-library-v1\n1\nnet {} 0\n{source}\n", source.len());
    let file = dir.join("out.c");
    let denied = emit(dir, Command::new(dir.join("consumer")).arg(&file), &frame);
    assert_eq!(denied.status.code(), Some(1), "{denied:?}");
    let pos = source.find("c_route").unwrap();
    assert_eq!(
        denied.stdout,
        format!("\n#error byte {pos} C imports require --allow-ffi\n").as_bytes()
    );
    assert!(!file.exists());
    let output = emit(
        dir,
        Command::new(dir.join("consumer"))
            .arg(&file)
            .arg("--allow-ffi"),
        &frame,
    );
    assert!(success(output).is_empty());
    compiler(dir, "c");
    let streaming = success(emit(dir, &mut Command::new(dir.join("c")), &frame));
    assert_eq!(fs::read(&file).unwrap(), streaming);
    let header = xeno::compile(source).unwrap().c_header();
    fs::write(dir.join("arrays.h"), header).unwrap();
    assert!(compile_and_run(dir, Some("examples/ffi/arrays.c")).is_empty());
}

#[test]
fn exporting_to_c_needs_no_import_permission() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    consumer(dir);
    let source = r#"pub extern "C" fn answer()->i64 {return 42;}"#;
    let frame = format!("#!xeno-library-v1\n1\nnet {} 0\n{source}\n", source.len());
    let file = dir.join("out.c");
    let output = emit(dir, Command::new(dir.join("consumer")).arg(&file), &frame);
    assert!(success(output).is_empty());
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.contains("int64_t answer(void)"));
    assert!(!text.contains("int main("));
}

#[test]
fn a_late_type_error_reports_the_position_without_publishing_partial_c() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    consumer(dir);
    let input = "fn main()->i64 {return 42;}\nfn bad()->i64 {return true;}\n";
    let file = dir.join("out.c");
    let output = emit(dir, Command::new(dir.join("consumer")).arg(&file), input);
    assert!(!file.exists());
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(
        output.stdout,
        b"\n#error byte 50 return type mismatch (expected i64, found bool)\n"
    );
}

#[test]
fn checked_arithmetic_and_escaped_text_fit_in_a_twelve_mib_compiler_process() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    consumer(dir);
    compiler(dir, "c");
    let input = format!(
        "fn main()->i64 {{let mut i=0;{}return i;}}",
        "i=i+1;".repeat(8000)
    );
    let literal = format!(
        r#"fn main(){{io::println("{}");return;}}"#,
        "A".repeat(131072)
    );
    for (name, input, min) in [
        ("arithmetic.c", input, 1 << 20),
        ("literal.c", literal, 1 << 19),
    ] {
        let expected = success(emit(dir, &mut Command::new(dir.join("c")), &input));
        assert!(expected.len() > min);
        let file = dir.join(name);
        let output = emit(
            dir,
            Command::new("prlimit")
                .args(["--as=12582912", "--"])
                .arg(dir.join("consumer"))
                .arg(&file),
            &input,
        );
        assert!(success(output).is_empty());
        assert!(fs::read(file).unwrap() == expected);
    }
}

#[test]
fn a_freestanding_translation_unit_never_needs_libc_or_an_os_entry_point() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    consumer_call(dir, "c::freestanding(input)");
    let output = dir.join("bare.c");
    let cc = std::env::var_os("CC").unwrap_or_else(|| "cc".into());
    let cases = [
        (
            "entry",
            r#"pub extern "C" fn v_add(x:i64,y:i64)->i64 {return x+y;}
            fn main()->i64{return 99;}"#,
        ),
        (
            "local",
            r#"pub extern "C" fn v_add(x:i64,y:i64)->i64 {
                let mut data=[u8(0);4096];data[x]=u8(y);
                let copy=data;return x+i64(copy[x]);
            }"#,
        ),
        ("wire", include_str!("../examples/ffi/wire.xeno")),
        (
            "page",
            r#"pub struct Page { data:[u8;4096] }
            pub extern "C" fn fill_page(byte:u8, offset:i64)->Page
                requires 0 <= offset && offset < 4096;
            {let mut page=Page {data:[byte;4096]};page.data[offset]=u8(7);return page;}
            pub extern "C" fn copy_page(page:Page)->Page {return page;}
            pub extern "C" fn first()->i64 {return text::byte("船",0);}"#,
        ),
    ];
    for (case, source) in cases {
        success(emit(
            dir,
            Command::new(dir.join("consumer")).arg(&output),
            source,
        ));
        let object = dir.join("bare.o");
        success(
            Command::new(&cc)
                .args([
                    "-std=c11",
                    "-O3",
                    "-ffreestanding",
                    "-fno-stack-protector",
                    "-fno-asynchronous-unwind-tables",
                    "-fno-unwind-tables",
                    "-c",
                ])
                .arg(&output)
                .arg("-o")
                .arg(&object)
                .output()
                .unwrap(),
        );
        let undef = success(Command::new("nm").arg("-u").arg(&object).output().unwrap());
        assert!(
            undef.is_empty(),
            "{case} {}",
            String::from_utf8_lossy(&undef)
        );
        let symbols = success(Command::new("nm").arg(&object).output().unwrap());
        let local_copy = String::from_utf8_lossy(&symbols)
            .lines()
            .any(|s| s.ends_with(" t memcpy"));
        assert_eq!(local_copy, matches!(case, "page" | "local"), "{case}");
        let mut client = Command::new(&cc);
        if case == "entry" || case == "local" {
            client.args(["-nostdlib", "-static", "examples/ffi/entry_x86_64_linux.s"]);
        } else {
            let header = xeno::compile(source).unwrap().c_header();
            fs::write(dir.join(format!("{case}.h")), header).unwrap();
            client.arg("-O2").arg("-iquote").arg(dir);
            if case == "wire" {
                client.arg("examples/ffi/wire.c");
            } else {
                fs::write(
                    dir.join("client.c"),
                    r#"#include "page.h"
                int main(void){
                    struct Page page=copy_page(fill_page(1,1023));
                    for (int i=0;i<4096;i++) if (page.data[i] != (i==1023?7:1)) return 1;
                    return first()!=0xe8;
                }"#,
                )
                .unwrap();
                client.arg(dir.join("client.c"));
            }
        }
        success(
            client
                .arg(&object)
                .arg("-o")
                .arg(dir.join("program"))
                .output()
                .unwrap(),
        );
        success(child::output(Command::new(dir.join("program")).env_clear()));
        fs::remove_file(&output).unwrap();
    }
}

#[test]
fn unreachable_dependencies_still_block_freestanding_code_generation() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    consumer_call(dir, "c::freestanding(input)");
    let output = dir.join("bare.c");
    for body in [
        r#"extern "C" fn host();"#,
        "fn unused(){let v=vec::new(u16);return;}",
        "fn unused(v:Vec<u8>){return;}",
        "fn unused(v:&Vec<i64>){return;}",
        "fn unused(v:&mut Vec<i16>){return;}",
        "fn unused(){io::write(1);return;}",
        "fn unused()->i64{return io::read();}",
        "fn unused()->i64{return env::count();}",
        "fn unused()->bool{return fs::unlock();}",
    ] {
        let source = format!(r#"pub extern "C" fn a(){{return;}} {body}"#);
        let program = xeno::compile(&source).unwrap();
        assert!(program.emit_c(xeno::NativeTarget::Freestanding).is_err());
        let out = emit(
            dir,
            Command::new(dir.join("consumer")).arg(&output),
            &source,
        );
        let log = String::from_utf8_lossy(&out.stdout);
        assert!(!out.status.success() && !output.exists(), "{body} {log}");
        assert!(
            log.contains("freestanding") && log.contains("#error byte"),
            "{body} {log}"
        );
    }
    let out = emit(
        dir,
        Command::new(dir.join("consumer")).arg(&output),
        "fn main(){return;}",
    );
    assert!(!out.status.success() && !output.exists());
    assert!(String::from_utf8_lossy(&out.stdout).contains("exported C function"));
}
