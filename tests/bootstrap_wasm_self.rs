#![cfg(all(target_arch = "x86_64", target_os = "linux"))]

use std::fs;
use std::process::Command;

#[path = "support/native_run.rs"]
mod native_run;
#[path = "bootstrap_wasm/pack.rs"]
mod pack;

#[test]
fn wasm_compiler_rebuilds_itself_and_runs_the_next_generation() {
    let source = pack::packed();
    let seed = xeno::compile(&source).unwrap();
    let direct = native_run::execute(&seed, true, source.as_bytes());
    assert!(direct.status.success(), "{direct:?}");
    let dir = tempfile::tempdir().unwrap();
    let run = |module: &[u8], data: &[u8]| {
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
    };
    let first = seed.emit_wasm().unwrap();
    let second = run(&first, source.as_bytes());
    assert!(
        second == direct.stdout,
        "seed Wasm and native compilers disagreed"
    );
    let third = run(&second, source.as_bytes());
    assert!(
        third == second,
        "compiler failed to reach a bytewise fixed point"
    );
    let application = run(
        &third,
        include_bytes!("../examples/verified/packed_frame.xeno"),
    );
    assert_eq!(run(&application, b""), b"42\n");
    let reverse = run(&third, include_bytes!("../examples/bytes.xeno"));
    assert_eq!(run(&reverse, b"\xff\0abc"), b"cba\0\xff");
}
