const POLICY: &str = include_str!("../bootstrap/frontend/loan.xeno");

#[test]
fn loan_decisions_distinguish_conflicts_from_keeping_and_installing_slots() {
    let mut program = POLICY.to_owned();
    program.push_str("fn main() {\n");
    let words = [i64::MIN, -4294967297, -1, 0, 1, 4294967297, i64::MAX];
    for active in words {
        for exclusive in words {
            for hold in words {
                let conflict = active < 0 || (active != 0 && exclusive != 0);
                let expected = if conflict {
                    -1
                } else {
                    i64::from(hold != 0 && active == 0)
                };
                program.push_str(&format!(
                    "assert loan_action({active}, {exclusive}, {hold}) == {expected};\n"
                ));
            }
        }
    }
    program.push_str("return; }");
    xeno::compile(&program)
        .unwrap()
        .run(&mut &b""[..], &mut Vec::new())
        .unwrap();
}

#[test]
fn every_possible_slot_decision_is_required_by_the_contract() {
    let code = format!("pub extern \"C\" {POLICY}");
    let (spec, _) = code.split_once('{').unwrap();
    for wrong in ["-1", "0", "1", "2", "active", "hold"] {
        let source = format!("{spec}{{ return {wrong}; }}");
        let error = xeno::compile(&source).unwrap().verify_total().unwrap_err();
        assert!(
            error
                .message
                .contains("postcondition obligation counterexample"),
            "{error:?}"
        );
    }
    xeno::compile(&code).unwrap().verify_total().unwrap();
}
