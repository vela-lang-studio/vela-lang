use super::{emit, refused, replay, run, verifier};
use std::{fs, path::Path, process::Command};

fn inspect(dir: &Path, replies: &str) -> String {
    fs::write(dir.join("answers"), replies).unwrap();
    let out = run(Command::new(dir.join("verify"))
        .current_dir(dir)
        .env("PATH", "/nonexistent")
        .args(["--inspect", "answers"])
        .stdin(fs::File::open(dir.join("input.xeno")).unwrap()));
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn self_hosted_counterexamples() {
    let work = verifier("verify");
    scalar(work.path());
    decode(work.path());
    unknown(work.path());
}

fn scalar(dir: &Path) {
    let source = "fn main(){return;}
        fn successor(x:i64)->i64 ensures result>x; {return x+1;}";
    let full = emit(dir, source);
    let replies = replay(dir, &full);
    let prefix = inspect(dir, &replies);
    let (script, terms) = prefix.split_once("(get-value ").unwrap();
    assert!(full.starts_with(script) && script.ends_with("(check-sat)\n"));
    assert_eq!(script.matches("(check-sat)").count(), 3);
    assert_eq!(terms, "(v1))\n");
    assert_eq!(
        replay(dir, &prefix),
        "sat\nsat\nsat\n((v1 #x7fffffffffffffff))\n"
    );
    refused(
        super::check(dir, &replies),
        "integer overflow obligation counterexample",
    );
}

fn diagnose(dir: &Path, model: &str) -> std::process::Output {
    fs::write(dir.join("model"), model).unwrap();
    Command::new(dir.join("verify"))
        .current_dir(dir)
        .env("PATH", "/nonexistent")
        .args(["--diagnose", "answers", "model"])
        .stdin(fs::File::open(dir.join("input.xeno")).unwrap())
        .output()
        .unwrap()
}

fn decode(dir: &Path) {
    let source = "fn main(){return;}
        fn projection(flag:bool, tiny:i8, small:u16, neg:i64, all:u64)
            requires flag;
            requires tiny==i8(-128);
            requires small==u16(65535);
            requires neg == -9223372036854775808;
            requires all==~u64(0);
        {assert false;return;}";
    let answers = replay(dir, &emit(dir, source));
    let model = replay(dir, &inspect(dir, &answers));
    let msg = "assertion obligation counterexample in projection(flag=true, tiny=-128, small=65535, neg=-9223372036854775808, all=18446744073709551615)";
    let pos = source.find("false").unwrap();
    refused(diagnose(dir, &model), &format!("byte {pos} {msg}"));
    refused(super::solve(dir, source), msg);
    refused(super::total(dir, source), msg);
    for wrong in [
        model.replacen("sat\n", "unsat\n", 1),
        model.replace("#x80", "#x0"),
        model.replace("true", "truth"),
        model.replace("v1 ", "v2 "),
        model.replace("#x80", "#xgz"),
        model.lines().take(2).collect::<Vec<_>>().join("\n"),
        format!("{model}extra\n"),
    ] {
        refused(diagnose(dir, &wrong), "invalid z3 counterexample");
    }
}

fn unknown(dir: &Path) {
    let source = include_str!("../../proof/examples/successor.xeno");
    let full = emit(dir, source);
    let good = replay(dir, &full);
    assert_eq!(inspect(dir, &good), "checked 3 scalar obligations\n");
    refused(diagnose(dir, &good), "no failed obligation to diagnose");
    let replies = "sat\nunknown\nunsat\n";
    let query = inspect(dir, replies);
    let script = query.strip_suffix("(get-info :reason-unknown)\n").unwrap();
    assert!(full.starts_with(script) && script.ends_with("(check-sat)\n"));
    assert_eq!(script.matches("(check-sat)").count(), 2);
    for (response, reason) in [
        (
            "sat\nunknown\n(:reason-unknown \"timeout\")\n",
            "solver timeout",
        ),
        (
            "sat\nunknown\n(:reason-unknown \"incomplete\")\n",
            "solver returned unknown",
        ),
        (
            "sat\nunknown\n(:reason-unknown \"timeout\")\nextra\n",
            "solver returned unknown",
        ),
        (
            "unsat\nunknown\n(:reason-unknown \"timeout\")\n",
            "solver returned unknown",
        ),
    ] {
        refused(diagnose(dir, response), reason);
    }
}
