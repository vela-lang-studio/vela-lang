#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};
use tempfile::TempDir;

fn run(command: &mut Command) -> Output {
    let out = command.output().unwrap();
    assert!(
        out.status.success() && out.stderr.is_empty(),
        "{command:?}: {out:?}"
    );
    out
}

fn verifier() -> TempDir {
    let work = tempfile::tempdir().unwrap();
    let dir = work.path();
    let compiler = run(&mut Command::new("scripts/bootstrap-native-source.py"));
    fs::write(dir.join("compiler.xeno"), compiler.stdout).unwrap();
    let seed = Command::new(env!("CARGO_BIN_EXE_xeno"))
        .current_dir(dir)
        .args(["build", "compiler.xeno", "-o", "stage1"])
        .output()
        .unwrap();
    assert!(seed.status.success(), "{seed:?}");
    let source = run(Command::new("scripts/bootstrap-native-source.py").arg("--verify"));
    fs::write(dir.join("verify.xeno"), source.stdout).unwrap();
    for (compiler, input, output) in [
        ("stage1", "compiler.xeno", "stage2"),
        ("stage2", "verify.xeno", "verify"),
    ] {
        let image = run(Command::new(dir.join(compiler))
            .env("PATH", "/nonexistent")
            .stdin(fs::File::open(dir.join(input)).unwrap()));
        assert!(image.stdout.starts_with(b"\x7fELF"));
        fs::write(dir.join(output), image.stdout).unwrap();
        fs::set_permissions(dir.join(output), fs::Permissions::from_mode(0o700)).unwrap();
    }
    work
}

fn emit(dir: &Path, source: &str) -> String {
    fs::write(dir.join("input.xeno"), source).unwrap();
    let out = run(Command::new(dir.join("verify"))
        .env("PATH", "/nonexistent")
        .stdin(fs::File::open(dir.join("input.xeno")).unwrap()));
    String::from_utf8(out.stdout).unwrap()
}

fn replay(dir: &Path, script: &str) -> String {
    fs::write(dir.join("goals.smt2"), script).unwrap();
    let out = run(Command::new("z3")
        .current_dir(dir)
        .args(["-t:5000", "-T:30", "goals.smt2"]));
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn self_hosted_verification_is_replayed_by_z3() {
    let work = verifier();
    let dir = work.path();
    checked_successor(dir);
    counterexample(dir);
    inconclusive_replies(dir);
    contract_safety(dir);
    assignments_and_captures(dir);
    solver_process(dir);
    nonvacuity_and_blame(dir);
    rejection_before_output(dir);
}

fn checked_successor(dir: &Path) {
    let source = include_str!("../proof/examples/successor.xeno");
    let script = emit(dir, source);
    assert!(script.contains("(set-logic QF_BV)"));
    for (token, reason, answer) in [
        ("successor", "inconsistent preconditions", "sat"),
        ("+", "integer overflow", "unsat"),
        ("> x;", "postcondition", "unsat"),
    ] {
        let pos = source.find(token).unwrap();
        assert!(
            script.contains(&format!("; {reason} at byte {pos} expect {answer}\n")),
            "{script}"
        );
    }
    let replies = replay(dir, &script);
    assert_eq!(replies, "sat\nunsat\nunsat\n");
    let out = check(dir, &replies);
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    assert_eq!(out.stdout, b"checked 3 scalar obligations\n");
}

fn check(dir: &Path, replies: &str) -> Output {
    fs::write(dir.join("replies"), replies).unwrap();
    Command::new(dir.join("verify"))
        .current_dir(dir)
        .env("PATH", "/nonexistent")
        .args(["--check", "replies"])
        .stdin(fs::File::open(dir.join("input.xeno")).unwrap())
        .output()
        .unwrap()
}

fn refused(out: Output, message: &str) {
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let diagnostic = String::from_utf8_lossy(&out.stdout);
    assert!(
        diagnostic.starts_with("\n#error byte ") && diagnostic.contains(message),
        "{out:?}"
    );
}

fn counterexample(dir: &Path) {
    let source = include_str!("../proof/examples/successor.xeno")
        .replace("requires x < 9223372036854775807;", "");
    let replies = replay(dir, &emit(dir, &source));
    let pos = source.find('+').unwrap();
    refused(
        check(dir, &replies),
        &format!("byte {pos} integer overflow obligation counterexample"),
    );
}

fn inconclusive_replies(dir: &Path) {
    let source = include_str!("../proof/examples/successor.xeno");
    let mut script = emit(dir, source);
    // Ask Z3 to exhaust a tiny deterministic resource budget on the first check.
    script.insert_str(0, "(set-option :rlimit 1)\n");
    let unknown = replay(dir, &script);
    assert!(unknown.starts_with("unknown\n"), "{unknown}");
    refused(check(dir, &unknown), "solver returned unknown");
    for (replies, reason) in [
        ("sat\ntimeout\n", "solver timeout"),
        ("sat\nunsat\n", "missing solver response"),
        ("sat\nunsat\nunsat\nsat\n", "unexpected solver response"),
        ("sat\nunsatisfied\n", "unexpected solver response"),
    ] {
        refused(check(dir, replies), reason);
    }
}

fn contract_safety(dir: &Path) {
    // Checking a postcondition only on the concrete return value misses its overflow.
    let source = "fn main() -> i64 ensures result + 1 > 0; {return 0;}";
    let replies = replay(dir, &emit(dir, source));
    refused(
        check(dir, &replies),
        &format!("byte {} integer overflow", source.find('+').unwrap()),
    );
}

fn checked(dir: &Path, source: &str) {
    let replies = replay(dir, &emit(dir, source));
    let out = check(dir, &replies);
    assert!(
        out.status.success() && out.stderr.is_empty(),
        "{source}: {out:?}"
    );
}

fn assignments_and_captures(dir: &Path) {
    let source = "pub extern \"C\" fn next(x:i64)->i64
        requires x < 9223372036854775807;
        ensures result > old(x);
        {let mut y = x; y = y + 1; assert y > x; return y;}";
    checked(dir, source);
    let wrong = source.replace("y = y + 1", "y = x");
    let replies = replay(dir, &emit(dir, &wrong));
    refused(check(dir, &replies), "assertion obligation counterexample");
}

fn solve(dir: &Path, source: &str) -> Output {
    fs::write(dir.join("input.xeno"), source).unwrap();
    Command::new("bootstrap/verification/check.sh")
        .arg(dir.join("verify"))
        .stdin(fs::File::open(dir.join("input.xeno")).unwrap())
        .output()
        .unwrap()
}

fn solver_process(dir: &Path) {
    let source = include_str!("../proof/examples/successor.xeno");
    let proved = solve(dir, source);
    assert!(
        proved.status.success() && proved.stderr.is_empty(),
        "{proved:?}"
    );
    assert_eq!(proved.stdout, b"checked 3 scalar obligations\n");
    refused(
        solve(dir, &source.replace("result > x", "result < x")),
        "postcondition obligation counterexample",
    );
}

fn nonvacuity_and_blame(dir: &Path) {
    let impossible = "fn dead(x:i64) requires x > 0; requires x < 0; {return;} fn main(){return;}";
    refused(solve(dir, impossible), "inconsistent preconditions");
    refused(
        solve(dir, "fn main() requires false; {return;}"),
        "main precondition obligation counterexample",
    );
    let source = "fn never(b:bool) {assert b == true; return;} fn main(){return;}";
    refused(solve(dir, source), "assertion obligation counterexample");
    checked(dir, include_str!("../proof/examples/swap.xeno"));
}

fn rejection_before_output(dir: &Path) {
    for (source, reason) in [
        (
            "fn main(){return;} fn unused(){io::println(1); return;}",
            "unsupported builtin in verification",
        ),
        (
            "fn main(){return;} fn unused(){let x = [1,2]; return;}",
            "unsupported operation in verification",
        ),
        (
            "fn main(){return;} fn bad() -> i64 {return true;}",
            "return type mismatch",
        ),
        (
            "extern \"C\" fn read()->i64; fn main(){return;}",
            "unsupported C import",
        ),
    ] {
        refused(solve(dir, source), reason);
    }
}
