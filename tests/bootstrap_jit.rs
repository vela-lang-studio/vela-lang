#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::io::Write;
use std::process::{Command, Stdio};

#[path = "bootstrap_wasm/pack.rs"]
mod pack;

const RUNNER: &str = include_str!("../scripts/wasm.cjs");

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
