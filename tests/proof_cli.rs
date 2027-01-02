#![cfg(all(target_os = "linux", target_arch = "x86_64"))]
use sha2::{Digest, Sha256};
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn xeno(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_xeno"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

fn successor(dir: &Path) {
    fs::write(
        dir.join("inc.xeno"),
        include_str!("../proof/examples/successor.xeno"),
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
    let out = xeno(
        dir,
        &[
            "build",
            "inc.xeno",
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
    assert!(String::from_utf8_lossy(&lean.stdout).contains("Xeno.object_correct"));
    fs::write(dir.join("caller.c"), "#include <stdint.h>\nint64_t successor(int64_t);\nint main(void) { return successor(41) != 42 || successor(-9) != -8; }").unwrap();
    let link = Command::new("cc")
        .current_dir(dir)
        .args(["caller.c", "inc.o", "-o", "call"])
        .output()
        .unwrap();
    assert!(link.status.success(), "{link:?}");
    assert!(Command::new(dir.join("call")).status().unwrap().success());
    let out = xeno(
        dir,
        &[
            "verify",
            "inc.xeno",
            "--object",
            "inc.o",
            "--linked",
            "call",
            "--proof",
            "inc.lean",
            "--emit-lean",
            "Linked.lean",
        ],
    );
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains("matched 121 linked function bytes"));
    let mut image = fs::read(dir.join("call")).unwrap();
    let digest = format!("linked image sha256 {:x}", Sha256::digest(&image));
    assert!(
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .any(|line| line == digest)
    );
    assert!(
        fs::read(dir.join("Linked.lean")).unwrap() == fs::read(dir.join("Evidence.lean")).unwrap()
    );
    let code = &object[64..64 + 121];
    let offset = image.windows(code.len()).position(|b| b == code).unwrap();
    image[offset + 60] ^= 1;
    image.extend_from_slice(code);
    fs::write(dir.join("changed"), &image).unwrap();
    let out = xeno(
        dir,
        &[
            "verify",
            "inc.xeno",
            "--object",
            "inc.o",
            "--linked",
            "changed",
            "--proof",
            "inc.lean",
            "--emit-lean",
            "Unused.lean",
        ],
    );
    assert!(!out.status.success() && out.stdout.is_empty(), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("function bytes differ"),
        "{out:?}"
    );
    assert!(!dir.join("Unused.lean").exists());
}

#[test]
fn linked_evidence_only_applies_to_one_object_and_one_linked_input() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    successor(dir);
    for (args, expected) in [
        (
            &["verify", "inc.xeno", "--linked", "call"][..],
            "--linked requires verify --object",
        ),
        (
            &[
                "verify", "inc.xeno", "--object", "inc.o", "--linked", "call", "--linked", "other",
            ],
            "unexpected evidence option",
        ),
        (
            &[
                "verify", "inc.xeno", "--object", "inc.o", "--linked", "call", "--total",
            ],
            "--object cannot be combined",
        ),
        (
            &[
                "build",
                "inc.xeno",
                "--emit",
                "certified-obj",
                "--linked",
                "call",
            ],
            "--linked",
        ),
        (
            &["verify", "inc.xeno", "--object", "inc.o", "--linked"],
            "missing value",
        ),
    ] {
        let out = xeno(dir, args);
        assert!(
            !out.status.success() && out.stdout.is_empty(),
            "{args:?} {out:?}"
        );
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(expected),
            "{out:?}"
        );
    }
}

#[test]
fn object_verification_checks_the_source_and_the_entire_supplied_object() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    successor(dir);
    let args = [
        "verify", "inc.xeno", "--object", "inc.o", "--proof", "inc.lean",
    ];
    let cert = xeno::certify(include_str!("../proof/examples/successor.xeno"), None).unwrap();
    fs::write(dir.join("inc.o"), &cert.object).unwrap();
    let out = xeno(dir, &args);
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains("successor"));
    let mut altered = cert.object.clone();
    altered[64] ^= 1;
    fs::write(dir.join("inc.o"), altered).unwrap();
    let out = xeno(dir, &args);
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("mismatch"),
        "{out:?}"
    );
    fs::write(dir.join("inc.o"), cert.object).unwrap();
    fs::write(
        dir.join("inc.xeno"),
        include_str!("../proof/examples/successor.xeno").replace("+ 1", "+ 2"),
    )
    .unwrap();
    let out = xeno(dir, &args);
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
        ("inc.o", "Xeno.lock"),
    ] {
        let out = xeno(
            dir,
            &[
                "build",
                "inc.xeno",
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
        assert!(!dir.join("Xeno.lock").exists());
    }
}

#[test]
fn an_invalid_object_destination_cannot_leave_a_stale_witness() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    successor(dir);
    for object in ["bad.o/", "bad.o/."] {
        let out = xeno(
            dir,
            &[
                "build",
                "inc.xeno",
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
    fs::write(dir.join("main.xeno"), "fn main() -> i64 { return 42; }").unwrap();
    let out = xeno(dir, &["build", "main.xeno", "-o", "inc.lean"]);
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
        let out = xeno(
            dir,
            &[
                "build",
                "inc.xeno",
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
