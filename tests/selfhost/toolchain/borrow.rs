use super::{Command, fs};

#[path = "../../support/axioms.rs"]
mod axioms;

#[test]
fn call_and_control_flow_rules_have_checked_proofs() {
    let names = [
        "Borrow.conflictsAgree",
        "Borrow.releaseRestores",
        "Borrow.joinExact",
        "Borrow.loopSafe",
    ];
    let mut proof = fs::read_to_string("proof/Borrow.lean").unwrap();
    for name in names {
        proof.push_str(&format!("\n#print axioms {name}\n"));
    }
    let temp = tempfile::tempdir().unwrap();
    let file = temp.path().join("Borrow.lean");
    fs::write(&file, proof).unwrap();
    let replay = Command::new("lean")
        .arg("-DwarningAsError=true")
        .arg(file)
        .output()
        .unwrap();
    axioms::check(replay, &names);
}
