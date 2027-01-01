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

#[test]
fn object_verification_checks_the_source_and_the_entire_supplied_object() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    successor(dir);
    let args = [
        "verify", "inc.vela", "--object", "inc.o", "--proof", "inc.lean",
    ];
    let cert = vela::certify(include_str!("../proof/examples/successor.vela"), None).unwrap();
    fs::write(dir.join("inc.o"), &cert.object).unwrap();
    let out = vela(dir, &args);
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains("successor"));
    let mut altered = cert.object.clone();
    altered[64] ^= 1;
    fs::write(dir.join("inc.o"), altered).unwrap();
    let out = vela(dir, &args);
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("mismatch"),
        "{out:?}"
    );
    fs::write(dir.join("inc.o"), cert.object).unwrap();
    fs::write(
        dir.join("inc.vela"),
        include_str!("../proof/examples/successor.vela").replace("+ 1", "+ 2"),
    )
    .unwrap();
    let out = vela(dir, &args);
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("mismatch"),
        "{out:?}"
    );
}

#[test]
fn certificate_outputs_cannot_replace_a_hand_proof_or_each_other() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    successor(dir);
    for (output, lean) in [
        ("inc.lean", "evidence.lean"),
        ("evidence.lean", "./evidence.lean"),
        ("inc.o", "inc.lean"),
        ("inc.o", "Vela.lock"),
    ] {
        let out = vela(
            dir,
            &[
                "build",
                "inc.vela",
                "--emit",
                "certified-obj",
                "--proof",
                "inc.lean",
                "-o",
                output,
                "--emit-lean",
                lean,
            ],
        );
        assert!(!out.status.success(), "{output}: {lean} {out:?}");
        assert_eq!(
            fs::read_to_string(dir.join("inc.lean")).unwrap(),
            include_str!("../proof/examples/successor.lean")
        );
        assert!(!dir.join("inc.o").exists());
        assert!(!dir.join("evidence.lean").exists());
        assert!(!dir.join("Vela.lock").exists());
    }
}

#[test]
fn an_invalid_object_destination_cannot_leave_a_stale_witness() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    successor(dir);
    for object in ["bad.o/", "bad.o/."] {
        let out = vela(
            dir,
            &[
                "build",
                "inc.vela",
                "--emit",
                "certified-obj",
                "--emit-lean",
                "evidence.lean",
                "-o",
                object,
            ],
        );
        assert!(!out.status.success(), "{out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("bad.o"),
            "{out:?}"
        );
        assert!(!dir.join("bad.o").exists());
        assert!(!dir.join("evidence.lean").exists());
    }
}

#[test]
fn ordinary_builds_preserve_existing_lean_source() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    successor(dir);
    fs::write(dir.join("main.vela"), "fn main() -> i64 { return 42; }").unwrap();
    let out = vela(dir, &["build", "main.vela", "-o", "inc.lean"]);
    assert!(!out.status.success(), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("refusing to overwrite"),
        "{out:?}"
    );
    assert_eq!(
        fs::read_to_string(dir.join("inc.lean")).unwrap(),
        include_str!("../proof/examples/successor.lean")
    );
}

#[test]
fn certified_builds_reject_an_extra_ir_pass_or_foreign_code_opt_in() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    successor(dir);
    for flag in ["--verified", "--allow-ffi"] {
        let out = vela(
            dir,
            &[
                "build",
                "inc.vela",
                "--emit",
                "certified-obj",
                flag,
                "-o",
                "inc.o",
            ],
        );
        assert!(!out.status.success(), "{out:?}");
        let err = String::from_utf8(out.stderr).unwrap();
        assert!(err.contains(flag) && err.contains("certified-obj"), "{err}");
        assert!(!dir.join("inc.o").exists());
    }
}
