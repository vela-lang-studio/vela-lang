use super::{run, verifier};
use std::{fs, path::Path, process::Command};

#[path = "certificate_api.rs"]
mod api;
#[path = "artifacts.rs"]
mod artifacts;

const EXAMPLES: &[(&str, bool)] = &[
    ("successor", false),
    ("swap", false),
    ("maximum", false),
    ("magnitude", false),
    ("checked_octet", false),
    ("be16", false),
    ("field_sum", false),
    ("cap_size", false),
    ("window_end", false),
    ("advance_by", true),
    ("batch_remainder", true),
    ("quota_grant", true),
    ("tail_room", false),
    ("remaining", false),
    ("framed_size", false),
    ("wide_echo", false),
];

fn reflect(dir: &Path, name: &str) {
    let source = fs::read_to_string(format!("proof/examples/{name}.xeno")).unwrap();
    let proof = fs::read_to_string(format!("proof/examples/{name}.lean")).unwrap();
    let expected = xeno::certify(&source, Some(&proof)).unwrap();
    fs::write(dir.join("input.xeno"), source).unwrap();
    fs::write(dir.join("hand.lean"), proof).unwrap();
    let candidate = run(Command::new(dir.join("certificate"))
        .current_dir(dir)
        .env("PATH", "/nonexistent")
        .arg("--object")
        .stdin(fs::File::open(dir.join("input.xeno")).unwrap()));
    assert_eq!(candidate.stdout, expected.object);
    fs::write(dir.join("actual.o"), candidate.stdout).unwrap();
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
    let built = build(work.path());
    assert!(
        built.status.success() && built.stderr.is_empty(),
        "{built:?}"
    );
    assert_eq!(
        built.stdout,
        fs::read(work.path().join("actual.o")).unwrap()
    );
    rejects_untrusted_axioms(work.path());
    automatic_verification(work.path());
    source_and_object_are_bound(work.path());
    model_selection(work.path());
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

fn build(dir: &Path) -> std::process::Output {
    Command::new("bootstrap/verification/certificate/build.sh")
        .arg(dir.join("certificate"))
        .arg(dir.join("hand.lean"))
        .stdin(fs::File::open(dir.join("input.xeno")).unwrap())
        .output()
        .unwrap()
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
    let rejected = build(dir);
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(rejected.stdout.is_empty(), "{rejected:?}");
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("unsupported proof syntax"),
        "{rejected:?}"
    );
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
    let checked = invoke(good);
    assert!(checked.status.success());
    assert_eq!(
        checked.stdout,
        b"checked Lean axiom reports for 1 theorem\n"
    );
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

// The individual report mode checks a transcript only. Exercise the choice
// of subject and required theorem names separately from running Lean.
fn model_selection(dir: &Path) {
    let input = dir.join("input.xeno");
    fs::write(
        dir.join("report"),
        "'Xeno.object_correct' does not depend on any axioms\n",
    )
    .unwrap();
    let invoke = |source: &str| {
        fs::write(&input, source).unwrap();
        Command::new(dir.join("certificate"))
            .current_dir(dir)
            .env("PATH", "/nonexistent")
            .args(["--check", "report"])
            .stdin(fs::File::open(&input).unwrap())
            .output()
            .unwrap()
    };
    for &(name, counted) in EXAMPLES {
        let source = fs::read_to_string(format!("proof/examples/{name}.xeno")).unwrap();
        let out = invoke(&source);
        if counted {
            super::refused(out, "unexpected Lean axiom report");
        } else {
            assert!(out.status.success(), "{name} {out:?}");
        }
    }
    for (source, reason) in [
        ("fn main(){return;}", "unsupported certified function set"),
        (
            r#"pub extern "C" fn f(x:i64)->i64 {let a=[x;2];return a[0];}"#,
            "unsupported operation in verification",
        ),
        (
            r#"pub struct Pair {x:i64} pub extern "C" fn f(p:Pair)->i64 {return p.x;}"#,
            "unsupported parameter type in verification",
        ),
        (
            r#"pub extern "C" fn f(x:i64)->i64 {let mut v=vec::new();vec::push(&mut v,x);return x;}"#,
            "unsupported builtin in verification",
        ),
        (
            "pub extern \"C\" fn f(x:i64)->i64 ensures result == old(x); {return x;}",
            "unsupported certified old",
        ),
        (
            "pub extern \"C\" fn f(x:i64)->i64 {return ~x;}",
            "unsupported certified operator",
        ),
        (
            "fn h()->i64{return 1;} pub extern \"C\" fn f()->i64{return h()+1;}",
            "expected a direct certified call",
        ),
        (
            "fn h()->i64{return 1;} pub extern \"C\" fn f()->i64{return h()+h();}",
            "expected one call",
        ),
        (
            "pub extern \"C\" fn f(x:i64)->i64 {let mut y=x;while y>0 decreases y; {y=y-1;}return y;}",
            "missing certified loop invariant",
        ),
    ] {
        super::refused(invoke(source), reason);
    }
}

// Keep the SMT proof separate from the Lean theorem about the actual bytes.
fn automatic_verification(dir: &Path) {
    let smt = verifier("verify");
    let verifier_path = smt.path().join("verify");
    let input = dir.join("input.xeno");
    let original = fs::read_to_string(&input).unwrap();
    let translated = run(Command::new(dir.join("certificate"))
        .current_dir(dir)
        .env("PATH", "/nonexistent")
        .args(["--translate", "actual.o"])
        .stdin(fs::File::open(&input).unwrap()));
    let proof = String::from_utf8(translated.stdout).unwrap();
    assert!(proof.contains("theorem object_correct : Preserves subject text :="));
    assert!(!proof.contains("theorem user_contract :"));
    let auto = |verifier: &Path| {
        Command::new("bootstrap/verification/certificate/build.sh")
            .arg(dir.join("certificate"))
            .arg("--auto")
            .arg(verifier)
            .stdin(fs::File::open(&input).unwrap())
            .output()
            .unwrap()
    };
    let built = auto(&verifier_path);
    assert!(
        built.status.success() && built.stderr.is_empty(),
        "{built:?}"
    );
    assert_eq!(built.stdout, fs::read(dir.join("actual.o")).unwrap());
    for (source, reason, process) in [
        (
            original.clone(),
            "missing SMT obligations",
            Path::new("/bin/true"),
        ),
        (
            original.replace("result > x", "result < x"),
            "postcondition obligation counterexample",
            verifier_path.as_path(),
        ),
        (
            include_str!("../../proof/examples/advance_by.xeno")
                .replace("decreases remaining;", "decreases 1;"),
            "loop decrease obligation counterexample",
            verifier_path.as_path(),
        ),
    ] {
        fs::write(&input, source).unwrap();
        let rejected = auto(process);
        assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
        assert!(
            rejected.stdout.is_empty()
                && String::from_utf8_lossy(&rejected.stderr).contains(reason),
            "{rejected:?}"
        );
    }
    fs::write(input, original).unwrap();
}
