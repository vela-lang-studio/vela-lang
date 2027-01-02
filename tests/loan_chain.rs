#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

#[path = "support/axioms.rs"]
mod axioms;
#[path = "support/child.rs"]
mod child;

const INPUT: &str = include_str!("support/loan_chain.xeno");
const POLICY: &str = include_str!("../bootstrap/frontend/loan.xeno");

#[test]
fn signed_slots_follow_the_certified_decision() {
    let work = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let dir = work.path();
    let source = format!("pub extern \"C\" {POLICY}");
    let contract = include_str!("../proof/LoanAction.lean");
    let certificate = xeno::certify(&source, Some(contract)).unwrap();
    let mut proof = certificate.lean;
    proof.push_str(
        include_str!("../proof/Borrow.lean")
            .strip_prefix("import Std\n")
            .unwrap(),
    );
    proof.push_str(include_str!("../proof/LoanActionSpec.lean"));
    proof.push_str(include_str!("../proof/LoanChain.lean"));
    proof.push_str(include_str!("support/loan_chain.lean"));
    for (last, values) in inspect_calls(dir, &certificate.object)
        .into_iter()
        .enumerate()
    {
        proof.push_str(&format!(
            "\nexample (f : Borrow.Chain.Frame) : Borrow.Chain.expected f {last} = {values:?} := by rfl\n"
        ));
    }
    let names = [
        "Xeno.object_correct",
        "Xeno.loanResult",
        "Borrow.loanDecision",
        "Borrow.Chain.accessRefines",
        "Borrow.Chain.releaseRefines",
        "Borrow.Chain.callRestores",
        "Borrow.Chain.traceRefines",
        "Borrow.Chain.numberedRefines",
        "Borrow.Chain.sharedKeeps",
        "Borrow.Chain.noWrap",
        "Borrow.Chain.localBounds",
    ];
    for name in &names[3..] {
        proof.push_str(&format!("\n#print axioms {name}\n"));
    }
    fs::write(dir.join("LoanChain.lean"), proof).unwrap();
    let replay = child::output(
        Command::new("lean")
            .current_dir(dir)
            .args(["-DwarningAsError=true", "LoanChain.lean"]),
    );
    axioms::check(replay, &names);
}

fn inspect_calls(dir: &Path, object: &[u8]) -> [Vec<i64>; 2] {
    let mut caller = packed();
    assert_eq!(caller.matches(POLICY).count(), 1);
    let signature = POLICY.lines().next().unwrap();
    caller = caller.replace(POLICY, &format!("extern \"C\" {signature};\n"));
    fs::write(dir.join("loan.o"), object).unwrap();
    fs::write(dir.join("caller.xeno"), probe(&caller)).unwrap();
    let linked = child::output(
        Command::new(env!("CARGO_BIN_EXE_xeno"))
            .current_dir(dir)
            .args([
                "build",
                "caller.xeno",
                "--release",
                "--allow-ffi",
                "--link",
                "loan.o",
                "-o",
                "probe",
            ]),
    );
    assert!(linked.status.success(), "{linked:?}");
    let compile = |code: &str| {
        let file = dir.join("program.xeno");
        fs::write(&file, code).unwrap();
        child::output(Command::new(dir.join("probe")).stdin(fs::File::open(file).unwrap()))
    };
    let good = compile(INPUT);
    assert!(good.status.success() && good.stderr.is_empty(), "{good:?}");
    let (passed, image) = observed(&good.stdout);
    assert!(image.starts_with(b"\x7fELF"));
    let program = dir.join("program");
    fs::write(&program, image).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
    let run = child::output(&mut Command::new(program));
    assert!(run.status.success() && run.stderr.is_empty(), "{run:?}");
    assert_eq!(run.stdout, b"42\n");

    let conflict = INPUT.replace("take(b))", "take(a))");
    let expected = conflict.rfind("a))").unwrap();
    let err = xeno::compile(&conflict).unwrap_err();
    assert_eq!(err.offset, Some(expected));
    assert!(err.message.contains("conflicting borrow"), "{err:?}");
    let rejected = compile(&conflict);
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    let (denied, message) = observed(&rejected.stdout);
    assert_eq!(
        std::str::from_utf8(message).unwrap().trim(),
        format!("#error byte {expected} conflicting borrow")
    );
    [denied, passed]
}

fn observed(output: &[u8]) -> (Vec<i64>, &[u8]) {
    let start = output.iter().position(|&b| b == 0x7f || b == b'#').unwrap();
    let events = std::str::from_utf8(&output[..start])
        .unwrap()
        .split_ascii_whitespace()
        .map(|n| n.parse().unwrap())
        .collect();
    (events, &output[start..])
}

fn packed() -> String {
    let out = child::output(&mut Command::new("scripts/bootstrap-native-source.py"));
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn probe(source: &str) -> String {
    let entry = include_str!("../bootstrap/cli/stream.xeno");
    assert_eq!(source.matches(entry).count(), 1);
    let mut source = source.to_owned();
    for function in ["access", "release_loans"] {
        let original = format!("fn {function}(");
        assert_eq!(source.matches(&original).count(), 1);
        source = source.replace(&original, &format!("fn actual_{function}("));
    }
    source.replace(entry, include_str!("support/loan_watch.xeno"))
}

#[test]
fn nested_windows_keep_old_slots_and_pop_both_signed_endpoints() {
    let source = probe(&packed());
    for (rule, changed, conflict) in [
        ("loan > -first", "loan >= -first", None),
        ("loan < first", "loan <= first", Some(420)),
        ("i + 6, previous", "i + 6, -1", Some(439)),
        ("i + 4, -hold", "i + 4, hold", None),
    ] {
        assert_eq!(source.matches(rule).count(), 1);
        let mutant = source.replace(rule, changed);
        let mut bytes = Vec::new();
        let err = xeno::compile(&mutant)
            .unwrap()
            .run(&mut INPUT.as_bytes(), &mut bytes)
            .unwrap_err();
        assert_eq!(err.message, "assertion failed");
        if let Some(pos) = conflict {
            assert!(bytes.ends_with(format!("#error byte {pos} conflicting borrow\n").as_bytes()));
        } else {
            assert!(bytes.is_empty());
            assert!(err.offset.unwrap() >= mutant.find("fn last_mark(").unwrap());
        }
    }
    let mut bytes = Vec::new();
    xeno::compile(&source)
        .unwrap()
        .run(&mut INPUT.as_bytes(), &mut bytes)
        .unwrap();
    let (events, image) = observed(&bytes);
    assert_eq!(events.len(), 117);
    assert!(image.starts_with(b"\x7fELF"));
}
