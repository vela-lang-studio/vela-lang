use std::{env, fs, path::PathBuf, process::Command};

fn run(command: &mut Command) -> String {
    let output = command
        .output()
        .unwrap_or_else(|error| panic!("{command:?}: {error}"));
    assert!(
        output.status.success(),
        "{command:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn main() {
    println!("cargo:rerun-if-changed=src/backends/x86_64/runtime.S");
    if env::var("CARGO_CFG_TARGET_ARCH").as_deref() != Ok("x86_64")
        || env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("linux")
    {
        return;
    }
    // Resolve the position-independent helpers once when building the seed, never per user program.
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let object = out.join("runtime.o");
    let image = out.join("runtime.elf");
    run(Command::new("as")
        .args(["--64", "src/backends/x86_64/runtime.S", "-o"])
        .arg(&object));
    run(Command::new("ld")
        .args(["-nostdlib", "-Ttext=0", "--entry=0", "-o"])
        .arg(&image)
        .arg(&object));
    run(Command::new("objcopy")
        .args(["-O", "binary", "-j", ".text"])
        .arg(&image)
        .arg(out.join("runtime.bin")));
    let symbols = run(Command::new("nm")
        .args(["--defined-only", "-g"])
        .arg(&image));
    let mut constants = String::new();
    for line in symbols.lines() {
        let mut fields = line.split_ascii_whitespace();
        let at = fields.next().unwrap();
        if fields.next() == Some("T") {
            let name = fields.next().unwrap().to_ascii_uppercase();
            if name.starts_with('_') {
                continue;
            }
            constants.push_str(&format!("pub const {name}: usize = 0x{at};\n"));
        }
    }
    fs::write(out.join("symbols.rs"), constants).unwrap();
}
