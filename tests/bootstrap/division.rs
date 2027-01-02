use super::Session;
use std::process::Command;

#[path = "../support/axioms.rs"]
mod axioms;

#[test]
fn guarded_word_division_preserves_signed_and_unsigned_results() {
    let checked = Command::new("lean")
        .args(["-DwarningAsError=true", "proof/WordDivision.lean"])
        .output()
        .unwrap();
    axioms::check(checked, &["Xeno.WordDivision.narrow"]);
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
            return i64(u64(operand()) % u64(operand()));
        }
    "#;
    let program = session.compile_program(source);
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
