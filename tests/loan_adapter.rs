#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

#[path = "support/axioms.rs"]
mod axioms;
#[path = "support/child.rs"]
mod child;

fn success(cmd: &mut Command) -> Vec<u8> {
    let out = child::output(cmd);
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    out.stdout
}

fn build_caller(dir: &Path, object: &[u8]) {
    let packed = success(Command::new("scripts/bootstrap-native-source.py").arg("--driver"));
    let driver = xeno::compile(std::str::from_utf8(&packed).unwrap()).unwrap();
    fs::write(dir.join("driver"), driver.emit_elf().unwrap()).unwrap();
    fs::set_permissions(dir.join("driver"), fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(dir.join("loan.o"), object).unwrap();
    success(
        Command::new("python3")
            .arg("tests/support/loan_replay.py")
            .arg(dir),
    );
}

#[test]
fn six_linked_callers_receive_the_certified_result_above_their_unchanged_frame() {
    let work = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let dir = work.path();
    let policy = include_str!("../bootstrap/frontend/loan.xeno");
    let source = format!("pub extern \"C\" {policy}");
    let spec = include_str!("../proof/LoanAction.lean");
    let certificate = xeno::certify(&source, Some(spec)).unwrap();
    build_caller(dir, &certificate.object);
    let image = success(Command::new("scripts/bootstrap-loan-adapter.py").arg(dir));

    let mut proof = certificate.lean;
    proof.push_str(
        include_str!("../proof/Borrow.lean")
            .strip_prefix("import Std\n")
            .unwrap(),
    );
    proof.push_str(include_str!("../proof/LoanActionSpec.lean"));
    proof.push_str(include_str!("../proof/PrivateABI.lean"));
    proof.push_str(include_str!("../proof/LoanAdapter.lean"));
    proof.push_str(include_str!("../proof/LoanSites.lean"));
    proof.push_str(std::str::from_utf8(&image).unwrap());
    proof.push_str(include_str!("../proof/LoanAdapterSpec.lean"));
    proof.push_str(include_str!("support/loan_adapter.lean"));
    fs::write(dir.join("Replay.lean"), proof).unwrap();
    let replay = child::output(
        Command::new("lean")
            .current_dir(dir)
            .args(["-DwarningAsError=true", "Replay.lean"]),
    );
    axioms::check(
        replay,
        &[
            "Xeno.object_correct",
            "Xeno.loanResult",
            "Borrow.loanDecision",
            "Borrow.Adapter.linkedFits",
            "Borrow.Adapter.forwardArguments",
            "Borrow.Adapter.adapterArguments",
            "Borrow.Adapter.returns",
            "Borrow.Adapter.adapterCall",
            "Borrow.Adapter.route",
            "Borrow.Adapter.stackLimit",
            "Borrow.Adapter.linkedCorrect",
            "Borrow.Adapter.linkedDecision",
            "Borrow.Adapter.linkedSites",
            "Borrow.Adapter.siteArguments",
            "Borrow.Adapter.siteCall",
            "Borrow.Adapter.linkedAccess",
            "Borrow.Adapter.linkedInputs",
        ],
    );

    let input = include_str!("support/loan_chain.xeno");
    fs::write(dir.join("test.xeno"), input).unwrap();
    let mut run = Command::new(dir.join("xeno"));
    run.current_dir(dir)
        .env_clear()
        .env("PATH", "/nonexistent")
        .env("XDG_CACHE_HOME", dir)
        .env("TMPDIR", dir)
        .args(["run", "test.xeno"]);
    assert_eq!(success(&mut run), b"42\n");
    fs::write(dir.join("test.xeno"), input.replace("take(b))", "take(a))")).unwrap();
    let denied = child::output(&mut run);
    assert_eq!(denied.status.code(), Some(1), "{denied:?}");
    assert_eq!(denied.stdout, b"\n#error byte 439 conflicting borrow\n");
}
