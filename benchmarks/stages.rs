use std::time::Instant;

fn measured<T>(stage: &str, f: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let value = std::hint::black_box(f());
    let elapsed = start.elapsed().as_nanos();
    println!("{stage} {elapsed}");
    value
}

fn main() {
    let path = std::env::args_os().nth(1).expect("provide a .vela file");
    let source = measured("read", || std::fs::read_to_string(path).unwrap());
    let program = measured("check", || vela::compile(&source).unwrap());
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    measured("elf", || program.emit_elf().unwrap());
    measured("wasm", || program.emit_wasm().unwrap());
    measured("c", || {
        program.emit_c(vela::NativeTarget::Executable).unwrap()
    });
}
