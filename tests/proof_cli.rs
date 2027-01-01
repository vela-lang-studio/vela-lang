#![cfg(all(target_os = "linux", target_arch = "x86_64"))]
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn vela(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vela"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

fn successor(dir: &Path) {
    fs::write(
        dir.join("inc.vela"),
        include_str!("../proof/examples/successor.vela"),
    )
    .unwrap();
    fs::write(
        dir.join("inc.lean"),
        include_str!("../proof/examples/successor.lean"),
    )
    .unwrap();
}

#[test]
fn a_hand_proof_binds_a_c_callable_object_and_replays_independently() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    successor(dir);
    let out = vela(
        dir,
        &[
            "build",
            "inc.vela",
            "--emit",
            "certified-obj",
            "--proof",
            "inc.lean",
            "--emit-lean",
            "Evidence.lean",
            "-o",
            "inc.o",
        ],
    );
    assert!(out.status.success(), "{out:?}");
    let object = fs::read(dir.join("inc.o")).unwrap();
    assert!(object.starts_with(b"\x7fELF"));
    let lean = Command::new("lean")
        .args(["-DwarningAsError=true", "Evidence.lean"])
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(lean.status.success(), "{lean:?}");
    assert!(String::from_utf8_lossy(&lean.stdout).contains("Vela.object_correct"));
    fs::write(dir.join("caller.c"), "#include <stdint.h>\nint64_t successor(int64_t);\nint main(void) { return successor(41) != 42 || successor(-9) != -8; }").unwrap();
    let link = Command::new("cc")
        .current_dir(dir)
        .args(["caller.c", "inc.o", "-o", "call"])
        .output()
        .unwrap();
    assert!(link.status.success(), "{link:?}");
    assert!(Command::new(dir.join("call")).status().unwrap().success());
}
