#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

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
            let image = c::build(input, env::count() == 2);
            let path = env::arg(0);
            assert fs::create(&path, &image, false);
            return;
        }"#,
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
