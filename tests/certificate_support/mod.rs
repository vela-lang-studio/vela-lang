use std::{fs, process::Command};

#[path = "../support/axioms.rs"]
mod axioms;

pub fn run_c(object: &[u8], source: &str) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("entry.o"), object).unwrap();
    fs::write(dir.path().join("caller.c"), source).unwrap();
    let output = Command::new("cc")
        .current_dir(dir.path())
        .args([
            "-std=c11", "-O2", "-Wall", "-Werror", "caller.c", "entry.o", "-o", "run",
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let status = Command::new(dir.path().join("run"))
        .current_dir(dir.path())
        .status()
        .unwrap();
    assert!(status.success(), "{status}");
}

pub fn replay(lean: &str, checks: &str, names: &[&str]) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("Checks.lean"), format!("{lean}\n{checks}")).unwrap();
    let checked = Command::new("lean")
        .current_dir(dir.path())
        .args(["-DwarningAsError=true", "Checks.lean"])
        .output()
        .unwrap();
    axioms::check(checked, names);
}
