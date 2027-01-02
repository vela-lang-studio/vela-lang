use std::process::Command;
use xeno::compile;

#[path = "support/axioms.rs"]
mod axioms;

#[test]
fn subtracting_a_positive_batch_preserves_the_truncating_remainder() {
    let source = include_str!("../proof/examples/batch_remainder.xeno");
    let proof = compile(source).unwrap().verify_total().unwrap();
    assert_eq!(proof.obligations, 24);
    assert_eq!(proof.smt2.matches("(assert ").count(), proof.obligations);
    assert_eq!(proof.smt2.matches("division by zero").count(), 6);
    assert_eq!(proof.smt2.matches("integer overflow").count(), 7);
}

#[test]
fn lean_checks_the_signed_remainder_rules_without_extra_axioms() {
    let checked = Command::new("lean")
        .args(["-DwarningAsError=true", "proof/Remainder.lean"])
        .output()
        .unwrap();
    axioms::check(
        checked,
        &[
            "Xeno.Remainder.small",
            "Xeno.Remainder.safe",
            "Xeno.Remainder.subtract",
            "Xeno.Remainder.loop",
        ],
    );
}
