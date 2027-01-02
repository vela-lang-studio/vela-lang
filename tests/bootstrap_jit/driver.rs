use std::process::Command;

#[path = "../bootstrap_wasm/pack.rs"]
mod pack;

pub const RUNNER: &str = include_str!("../../scripts/wasm.cjs");

pub fn node() -> String {
    let out = Command::new("node")
        .env_remove("NODE_OPTIONS")
        .args(["-p", "process.execPath"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap().trim_end().to_owned()
}

pub fn packet(node: &str, source: &str, input: &[u8]) -> Vec<u8> {
    [node.as_bytes(), b"\0", source.as_bytes(), b"\0", input].concat()
}

pub fn jit_driver(runner: &str) -> String {
    let adapter = include_str!("../../bootstrap/backends/jit/adapter.xeno");
    let main = include_str!("driver.xeno");
    with_driver(&format!(
        "{adapter}\nfn runner() -> str {{ return {runner:?}; }}\n{main}"
    ))
}

pub fn with_driver(driver: &str) -> String {
    let stream = include_str!("../../bootstrap/backends/wasm/stream.xeno");
    let source = pack::packed();
    assert!(source.contains(stream));
    source.replacen(stream, driver, 1)
}
