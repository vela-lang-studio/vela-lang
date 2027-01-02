#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};

#[path = "support/child.rs"]
mod child;
#[path = "bootstrap_wasm/pack.rs"]
mod pack;

const RUNNER: &str = include_str!("../scripts/wasm.cjs");

fn jit_driver(runner: &str) -> String {
    let adapter = include_str!("../bootstrap/backends/jit/adapter.xeno");
    with_driver(&format!(
        r#"
        {adapter}
        fn runner() -> str {{ return {runner:?}; }}
        fn show(bytes:&Vec<u8>) {{
            let mut i=0;
            while i<vec::len(bytes) {{
                io::write(i64(vec::get(bytes,i)));
                i=i+1;
            }}
            return;
        }}
        fn main() {{
            let node=env::arg(0);
            let arg=env::arg(1);
            let mut source=vec::new();
            let mut i=0;
            while i<vec::len(&arg) {{
                vec::push(&mut source,i64(vec::get(&arg,i)));
                i=i+1;
            }}
            let mut entry=vec::new();
            let module=compile_wasm_with_entry(source,&mut entry);
            let mut input=vec::new(u8);
            let mut byte=io::read();
            while byte>=0 {{
                vec::push(&mut input,u8(byte));
                byte=io::read();
            }}
            let mut output=vec::new(u8);
            let mut message=vec::new(u8);
            let status=jit_run(&node,runner(),&module,vec::get(&entry,0),&input,&mut output,&mut message);
            io::println(status.kind);
            io::println(status.position);
            io::println(vec::len(&output));
            show(&output);
            show(&message);
            return;
        }}
    "#
    ))
}

fn ok(command: &mut Command) -> Vec<u8> {
    let out = child::output(command);
    assert!(out.status.success(), "{out:?}");
    out.stdout
}

fn node() -> String {
    let path = ok(Command::new("node")
        .env_remove("NODE_OPTIONS")
        .args(["-p", "process.execPath"]));
    String::from_utf8(path).unwrap().trim_end().to_owned()
}

fn run(runner: &str, node: &str, source: &str, input: &[u8]) -> Vec<u8> {
    run_with_options(runner, node, source, input, "")
}

fn run_with_options(
    runner: &str,
    node: &str,
    source: &str,
    input: &[u8],
    options: &str,
) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    fs::write(dir.join("driver.xeno"), jit_driver(runner)).unwrap();
    ok(Command::new(env!("CARGO_BIN_EXE_xeno"))
        .current_dir(dir)
        .args(["build", "driver.xeno", "-o", "driver"]));
    fs::write(dir.join("input"), input).unwrap();
    ok(Command::new(dir.join("driver"))
        .current_dir(dir)
        .env("PATH", "/nonexistent")
        .env("NODE_OPTIONS", options)
        .args([node, source])
        .stdin(fs::File::open(dir.join("input")).unwrap()))
}

#[test]
fn engine_rejections_are_tool_errors_without_a_guest_source_position() {
    let runner = "const fs=require('node:fs');
        fs.writeSync(1,Buffer.from([3,1,17,0,0,0]));
        fs.writeSync(1,'unsupported module');
        process.exitCode=1;";
    let src = "fn main(){return;}";
    assert_eq!(
        run(runner, &node(), src, b""),
        b"2\n0\n0\nunsupported module"
    );
}

#[test]
fn traps_keep_output_and_the_byte_offset_in_the_dependency() {
    let dep = format!(
        "{}pub fn fail(x:i64)->i64{{io::write(255);return 1/x;}}",
        " ".repeat(300)
    );
    let root = "fn main()->i64{return dep::fail(0);}";
    let project = format!(
        "#!xeno-project-v1\n2\ndep {} 0\n{dep}\napp {} 1 0\n{root}\n",
        dep.len(),
        root.len()
    );
    let mut expected = format!("1\n{}\n1\n", dep.find('/').unwrap()).into_bytes();
    expected.extend(b"\xffdivision by zero");
    assert_eq!(run(RUNNER, &node(), &project, b""), expected);
}

#[test]
fn malformed_or_inconsistent_events_never_publish_output_or_success() {
    let engine = node();
    for (tail, status) in [
        ("2,1,1,0,0,0", 0),
        ("2,1,0,0,0,0", 1),
        ("2,1,0,0,0,0,8", 0),
        ("0,1,0,0,0,0", 0),
        ("1,1,4,0,0,0", 1),
        ("3,1,0,0,0,0,88", 0),
        ("4,1,0,0,0,0", 0),
        ("2,1,0", 0),
        ("", 0),
    ] {
        let runner = format!(
            "require('node:fs').writeSync(1,Buffer.from([65,0,0,0,0,0,{tail}]));process.exitCode={status};"
        );
        let out = run(&runner, &engine, "fn main(){return;}", b"");
        assert_eq!(
            out, b"2\n0\n0\ninvalid response from Wasm JIT",
            "{tail} ({status})"
        );
    }
}

#[test]
fn oversized_runner_reports_host_launch_failure() {
    let runner = " ".repeat(131_072);
    assert_eq!(
        run(&runner, &node(), "fn main(){return;}", b""),
        b"2\n0\n0\nWasm JIT process failed, errno 7"
    );
}

#[test]
fn signal_termination_is_distinct_from_an_exit_status() {
    let runner = "process.kill(process.pid, 'SIGKILL');";
    let src = "fn main(){return;}";
    assert_eq!(
        run(runner, &node(), src, b""),
        b"2\n0\n0\nNode.js terminated by signal 9"
    );
}

#[test]
fn missing_node_reports_status_127_without_falling_back() {
    let src = "fn main()->i64{return 42;}";
    assert_eq!(
        run(RUNNER, "/nonexistent/node", src, b""),
        b"2\n0\n0\nNode.js exited with status 127"
    );
}

#[test]
fn jit_refuses_a_library_before_starting_node() {
    let src = "fn value()->i64{return 42;}";
    assert_eq!(
        run(RUNNER, "/nonexistent/node", src, b""),
        b"2\n0\n0\nmissing main function"
    );
}

#[test]
fn node_must_be_an_explicit_absolute_program_not_an_environment_assignment() {
    let source = "fn main(){return;}";
    for invalid in ["node", "./node", "/tmp/a=b", ""] {
        assert_eq!(
            run(RUNNER, invalid, source, b""),
            b"2\n0\n0\ninvalid Node.js executable path"
        );
    }
}

#[test]
fn inherited_node_options_cannot_load_code_from_the_project() {
    let source = "fn main()->i64{return 42;}";
    let out = run_with_options(RUNNER, &node(), source, b"", "--require ./unavailable.cjs");
    assert_eq!(out, b"0\n0\n3\n42\n");
}

#[test]
fn xeno_compiles_and_runs_binary_input_outside_the_source_tree() {
    let source = "fn main()->i64 {
        io::write(io::read());
        io::write(io::read());
        assert io::read()==-1;
        return io::read();
    }";
    assert_eq!(
        run(RUNNER, &node(), source, b"\xff\0"),
        b"0\n0\n5\n\xff\0-1\n"
    );
}

fn with_driver(driver: &str) -> String {
    let stream = include_str!("../bootstrap/backends/wasm/stream.xeno");
    let source = pack::packed();
    assert!(source.contains(stream));
    source.replacen(stream, driver, 1)
}

#[test]
fn wasm_entry_locates_the_project_root_and_reports_an_absent_main() {
    let driver = with_driver(
        "fn main() {
        let mut entry=vec::new();
        let module=compile_wasm_with_entry(read_source(),&mut entry);
        io::println(vec::get(&entry,0));
        publish_image(&module);
        return;
    }",
    );
    let compiler =
        xeno::compile(&driver).unwrap_or_else(|e| panic!("{}", e.render("driver.xeno", &driver)));
    let dep = "pub fn value()->i64{return 42;}";
    let root = "// main\nfn main()->i64{return dep::value();}";
    let project = format!(
        "#!xeno-project-v1\n2\ndep {} 0\n{dep}\napp {} 1 0\n{root}\n",
        dep.len(),
        root.len()
    );
    for (source, offset) in [
        (
            project.as_str(),
            (dep.len() + 1 + root.rfind("main").unwrap()) as i64,
        ),
        ("fn v()->i64{return 7;}", -1),
    ] {
        let mut out = Vec::new();
        compiler.run(&mut source.as_bytes(), &mut out).unwrap();
        assert!(
            out.starts_with(format!("{offset}\n\0asm").as_bytes()),
            "{out:?}"
        );
    }
}

#[test]
fn buffered_runner_reads_raw_bytes_and_repeats_eof_with_positioned_output() {
    let source = "fn main()->i64 {
        io::write(io::read());
        io::write(io::read());
        assert io::read()==-1;
        return io::read();
    }";
    let module = xeno::compile(source).unwrap().emit_wasm().unwrap();
    let mut child = Command::new("node")
        .env_remove("NODE_OPTIONS")
        .args(["--liftoff-only", "-e", RUNNER, "--", "xeno-buffer", "3"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    input
        .write_all(&(module.len() as u32).to_le_bytes())
        .unwrap();
    input.write_all(&module).unwrap();
    input.write_all(b"\0\xff").unwrap();
    drop(input);
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    let mut expected = Vec::new();
    for (code, pos) in [
        (0u16, source.find("io::write").unwrap()),
        (255, source.rfind("io::write").unwrap()),
        (45, 3),
        (49, 3),
        (10, 3),
        (258, 0),
    ] {
        expected.extend(code.to_le_bytes());
        expected.extend((pos as u32).to_le_bytes());
    }
    assert_eq!(out.stdout, expected);
}
