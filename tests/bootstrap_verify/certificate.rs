use super::{run, verifier};
use std::{fs, path::Path, process::Command};

fn reflect(dir: &Path, name: &str) {
    let source = fs::read_to_string(format!("proof/examples/{name}.xeno")).unwrap();
    let proof = fs::read_to_string(format!("proof/examples/{name}.lean")).unwrap();
    let expected = xeno::certify(&source, Some(&proof)).unwrap();
    fs::write(dir.join("input.xeno"), source).unwrap();
    fs::write(dir.join("hand.lean"), proof).unwrap();
    fs::write(dir.join("actual.o"), &expected.object).unwrap();
    let actual = run(Command::new(dir.join("certificate"))
        .current_dir(dir)
        .env("PATH", "/nonexistent")
        .args(["actual.o", "hand.lean"])
        .stdin(fs::File::open(dir.join("input.xeno")).unwrap()));
    let emitted = String::from_utf8(actual.stdout).unwrap();
    if emitted != expected.lean {
        let difference = emitted
            .lines()
            .zip(expected.lean.lines())
            .find(|(a, b)| a != b);
        panic!("certificate changed for {name} at {difference:?}");
    }
}

#[test]
fn self_hosted_reflection_matches_the_checked_machine_code_theorem() {
    let work = verifier("certificate");
    reflect(work.path(), "successor");
    replay(work.path());
    rejects_untrusted_axioms(work.path());
    source_and_object_are_bound(work.path());
}

fn check(dir: &Path) -> std::process::Output {
    Command::new("bootstrap/verification/certificate/check.sh")
        .arg(dir.join("certificate"))
        .arg(dir.join("actual.o"))
        .arg(dir.join("hand.lean"))
        .stdin(fs::File::open(dir.join("input.xeno")).unwrap())
        .output()
        .unwrap()
}

fn replay(dir: &Path) {
    let ok = check(dir);
    assert!(ok.status.success() && ok.stderr.is_empty(), "{ok:?}");
    assert_eq!(ok.stdout, b"checked Lean machine code certificate\n");
}

fn rejection(dir: &Path, reason: &str) {
    let out = check(dir);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(
        out.stdout.is_empty() && String::from_utf8_lossy(&out.stderr).contains(reason),
        "{out:?}"
    );
}

fn source_and_object_are_bound(dir: &Path) {
    let source = dir.join("input.xeno");
    let object = dir.join("actual.o");
    let original = fs::read_to_string(&source).unwrap();
    fs::write(&source, format!("{original}\n")).unwrap();
    rejection(dir, "certified object mismatch");
    fs::write(&source, original).unwrap();
    let bytes = fs::read(&object).unwrap();
    let len = bytes.len();
    for at in [0, 40, len - 1, len - 384 + 96 + 7, len - 384 - 24] {
        let mut changed = bytes.clone();
        changed[at] ^= 0x80;
        fs::write(&object, changed).unwrap();
        rejection(dir, "certified object mismatch");
    }
    fs::write(&object, &bytes[..64]).unwrap();
    rejection(dir, "certified object mismatch");
    let mut wrong_code = bytes.clone();
    wrong_code[64] ^= 1;
    fs::write(&object, wrong_code).unwrap();
    rejection(dir, "Lean certificate rejected");
    fs::write(&object, bytes).unwrap();
    fs::write(dir.join("hand.lean"), "by sorry").unwrap();
    rejection(dir, "unsupported proof syntax");
}

fn rejects_untrusted_axioms(dir: &Path) {
    let invoke = |text: &str| {
        fs::write(dir.join("report"), text).unwrap();
        Command::new(dir.join("certificate"))
            .current_dir(dir)
            .env("PATH", "/nonexistent")
            .args(["--check", "report"])
            .stdin(fs::File::open(dir.join("input.xeno")).unwrap())
            .output()
            .unwrap()
    };
    let good = "'Xeno.object_correct' depends on axioms: [propext, Classical.choice, Quot.sound]\n";
    assert!(invoke(good).status.success());
    super::refused(
        invoke(&good.replace("propext", "sorryAx")),
        "unapproved Lean axiom",
    );
    super::refused(
        invoke(&good.replace("object_correct", "user_contract")),
        "unexpected Lean axiom report",
    );
    super::refused(invoke(&format!("{good}extra\n")), "extra Lean output");
    super::refused(invoke(""), "unexpected Lean axiom report");
}
