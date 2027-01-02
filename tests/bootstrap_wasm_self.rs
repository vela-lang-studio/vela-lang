#![cfg(all(target_arch = "x86_64", target_os = "linux"))]

use std::fs;
use std::process::Command;

#[path = "support/native_run.rs"]
mod native_run;
#[path = "bootstrap_wasm/pack.rs"]
mod pack;

fn run_wasm(module: &[u8], data: &[u8]) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("stage.wasm");
    let stdin = dir.path().join("source");
    fs::write(&file, module).unwrap();
    fs::write(&stdin, data).unwrap();
    let out = Command::new("node")
        .env_remove("NODE_OPTIONS")
        .args(["--liftoff-only", "scripts/wasm.cjs"])
        .arg(&file)
        .stdin(fs::File::open(stdin).unwrap())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

#[test]
fn only_the_file_aware_wasm_compiler_imports_an_error_stream() {
    let stream = pack::packed();
    let driver = pack::with_entry(include_str!("../bootstrap/cli/stream.xeno"));
    let temp = tempfile::tempdir().unwrap();
    let file = temp.path().join("compiler.wasm");
    for (source, ports) in [(stream, "read,write"), (driver, "read,write,write_err")] {
        let module = xeno::compile(&source).unwrap().emit_wasm().unwrap();
        fs::write(&file, module).unwrap();
        let out = Command::new("node")
            .env_remove("NODE_OPTIONS")
            .args([
                "-e",
                r#"
                const m = new WebAssembly.Module(require("node:fs").readFileSync(process.argv[1]));
                const names = WebAssembly.Module.imports(m).map(i => i.module + "." + i.name);
                const expected = process.argv[2].split(",").map(name => "xeno." + name);
                require("node:assert/strict").deepEqual(names, expected);
            "#,
            ])
            .arg(&file)
            .arg(ports)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    }
}

#[test]
fn wasm_compiler_rebuilds_itself_and_runs_the_next_generation() {
    let source = pack::packed();
    let seed = xeno::compile(&source).unwrap();
    let direct = native_run::execute(&seed, true, source.as_bytes());
    assert!(direct.status.success(), "{direct:?}");
    let first = seed.emit_wasm().unwrap();
    let second = run_wasm(&first, source.as_bytes());
    assert!(
        second == direct.stdout,
        "seed Wasm and native compilers disagreed"
    );
    let third = run_wasm(&second, source.as_bytes());
    assert!(
        third == second,
        "compiler failed to reach a bytewise fixed point"
    );
    let application = run_wasm(
        &third,
        include_bytes!("../examples/verified/packed_frame.xeno"),
    );
    assert_eq!(run_wasm(&application, b""), b"42\n");
    let reverse = run_wasm(&third, include_bytes!("../examples/bytes.xeno"));
    assert_eq!(run_wasm(&reverse, b"\xff\0abc"), b"cba\0\xff");
}

#[test]
fn encoding_limits_reject_oversized_signatures_and_live_layouts_before_publication() {
    let emitter = xeno::compile(&pack::packed()).unwrap();
    let fields = (0..10001).map(|i| format!("x{i}:u8,")).collect::<String>();
    let record = format!("struct Huge{{{fields}}}");
    let params = (0..1001)
        .map(|i| format!("p{i}:i64"))
        .collect::<Vec<_>>()
        .join(",");
    let locals = (0..50000)
        .map(|i| format!("let x{i}=0;"))
        .collect::<String>();
    for (source, offset, limit) in [
        (format!("fn f({params}){{return;}}"), 3, "1000 parameters"),
        (format!("fn f(n:i64){{{locals}return;}}"), 3, "50000 locals"),
        (
            format!("{record} struct Outer{{x:Huge}} fn f(v:Outer){{return;}}"),
            7,
            "10000 fields",
        ),
    ] {
        let result = native_run::execute(&emitter, true, source.as_bytes());
        assert_eq!(result.status.code(), Some(1));
        let message = String::from_utf8(result.stdout).unwrap();
        assert!(
            message.starts_with(&format!("\n#error byte {offset} ")) && message.contains(limit),
            "{message}"
        );
    }
    let source = format!(
        "{record} struct Small{{v:i64}}
        fn main()->i64{{let x=Small{{v:mem::size_of(Huge)}};return x.v;}}"
    );
    let result = native_run::execute(&emitter, true, source.as_bytes());
    assert!(result.status.success());
    assert_eq!(run_wasm(&result.stdout, b""), b"10001\n");
}

#[test]
fn temporary_storage_is_reusable_across_constructor_updates_and_short_views() {
    let emitter = xeno::compile(&pack::packed()).unwrap();
    for source in [
        format!(
            "struct Pair{{x:i64,y:i64}} fn main()->i64{{let mut p=Pair{{x:0,y:1}};{}return p.x;}}",
            "p=Pair{y:42,x:0};p.x=p.y;".repeat(12500)
        ),
        format!(
            "fn main()->i64{{let a=[42];{}return 42;}}",
            "assert (&a[..])[0]==42;".repeat(12500)
        ),
    ] {
        let image = native_run::execute(&emitter, true, source.as_bytes());
        assert!(
            image.status.success(),
            "{}",
            String::from_utf8_lossy(&image.stdout)
        );
        assert_eq!(run_wasm(&image.stdout, b""), b"42\n");
    }
}
