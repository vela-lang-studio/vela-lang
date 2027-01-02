use super::Session;
use std::process::Command;

#[path = "../support/axioms.rs"]
mod axioms;

#[test]
fn word_division_preserves_signed_and_unsigned_results() {
    let checked = Command::new("lean")
        .args(["-DwarningAsError=true", "proof/WordDivision.lean"])
        .output()
        .unwrap();
    axioms::check(
        checked,
        &[
            "Xeno.WordDivision.narrow",
            "Xeno.WordDivision.bits",
            "Xeno.WordDivision.reciprocal",
        ],
    );
}

#[test]
fn bounded_i64_arithmetic_has_checked_range_proofs() {
    let output = Command::new("lean")
        .args(["-DwarningAsError=true", "proof/BoundedArithmetic.lean"])
        .output()
        .unwrap();
    axioms::check(
        output,
        &[
            "Xeno.BoundedArithmetic.literal",
            "Xeno.BoundedArithmetic.quotient",
            "Xeno.BoundedArithmetic.remainder",
            "Xeno.BoundedArithmetic.mask",
            "Xeno.BoundedArithmetic.addSub",
            "Xeno.BoundedArithmetic.counterexamples",
        ],
    );
}

pub(super) fn check(session: &Session) {
    let source = r#"
        fn operand() -> i64 {
            let n = io::read();
            if n == 0 { return -9223372036854775808; }
            if n == 1 { return -1; }
            if n == 2 { return 0; }
            if n == 3 { return 1; }
            if n == 4 { return 4294967295; }
            if n == 5 { return 4294967296; }
            return -4294967297;
        }
        fn main() -> i64 {
            let op = io::read();
            if op == 0 { return operand() / operand(); }
            if op == 1 { return operand() % operand(); }
            if op == 2 { return i64(u64(operand()) / u64(operand())); }
            if op == 4 { return io::read() / 1 + io::read() % 1 + io::read(); }
            if op == 5 { return io::read() / (io::read() % 7); }
            return i64(u64(operand()) % u64(operand()));
        }
    "#;
    let program = session.compile_program(source);
    session.compare(source, &program, &[4, 7, 8, 9]);
    session.compare(source, &program, &[5, 42, 7]);
    session.compare(source, &program, &[5, 42, 13]);
    for op in 0..4 {
        for (a, b) in [(4, 2), (4, 3), (3, 4), (5, 4), (4, 5), (5, 5)] {
            session.compare(source, &program, &[op, a, b]);
        }
        if op < 2 {
            for (a, b) in [(0, 1), (0, 4), (6, 4), (4, 6), (4, 1)] {
                session.compare(source, &program, &[op, a, b]);
            }
        }
    }
}
