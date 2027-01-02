use super::{EXAMPLES, run};
use std::{fs, path::Path, process::Command};

fn instructions(file: &Path, name: &str) -> Vec<u8> {
    let dumped = run(Command::new("objdump")
        .arg(format!("--disassemble={name}"))
        .arg("--insn-width=16")
        .arg(file));
    let listing = String::from_utf8(dumped.stdout).unwrap();
    assert!(listing.contains(&format!("<{name}>:")), "{listing}");
    listing
        .lines()
        .filter_map(|line| {
            let (address, rest) = line.split_once('\t')?;
            if !address.ends_with(':') {
                return None;
            }
            Some(rest.split_once('\t')?.0)
        })
        .flat_map(str::split_whitespace)
        .map(|s| u8::from_str_radix(s, 16).unwrap())
        .collect()
}

fn model_bytes(lean: &[u8]) -> Vec<u8> {
    let source = std::str::from_utf8(lean).unwrap();
    let mut definitions = source.lines().filter_map(|line| {
        line.strip_prefix("def text : List Nat := instructionBytes[")?
            .strip_suffix(']')
    });
    let value = definitions.next().expect("missing text definition");
    assert!(definitions.next().is_none());
    value.split(", ").map(|n| n.parse().unwrap()).collect()
}

// This test checks the relation to the actual linked C program. The
// independent Lean replay is exercised separately by the certificate driver.
#[test]
fn self_hosted_object_bytes_match_lean_and_the_linked_c_executable() {
    let work = super::verifier("certificate");
    let dir = work.path();
    let executable = dir.join("linked");
    let mut cc = Command::new(std::env::var_os("CC").unwrap_or_else(|| "cc".into()));
    cc.args([
        "-std=c11",
        "-O2",
        "-Wall",
        "-Werror",
        "proof/examples/linked.c",
    ]);
    let mut texts = Vec::new();
    for &(name, _) in EXAMPLES {
        let source = format!("proof/examples/{name}.xeno");
        let object = dir.join(format!("{name}.o"));
        let bytes = run(Command::new(dir.join("certificate"))
            .env("PATH", "/nonexistent")
            .arg("--object")
            .stdin(fs::File::open(&source).unwrap()));
        assert!(bytes.stdout.starts_with(b"\x7fELF\x02\x01\x01"));
        fs::write(&object, bytes.stdout).unwrap();
        let lean = run(Command::new(dir.join("certificate"))
            .env("PATH", "/nonexistent")
            .arg(&object)
            .arg(format!("proof/examples/{name}.lean"))
            .stdin(fs::File::open(&source).unwrap()));
        let text = model_bytes(&lean.stdout);
        assert!(!text.is_empty());
        assert_eq!(text, instructions(&object, name), "{name} object");
        texts.push((name, text));
        cc.arg(&object);
    }
    run(cc.arg("-o").arg(&executable));
    for (name, text) in texts {
        assert_eq!(text, instructions(&executable, name), "{name} linked");
    }
    run(&mut Command::new(executable));
}
