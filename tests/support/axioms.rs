pub fn check(checked: std::process::Output, names: &[&str]) {
    assert!(
        checked.status.success() && checked.stderr.is_empty(),
        "{}{}",
        String::from_utf8_lossy(&checked.stdout),
        String::from_utf8_lossy(&checked.stderr),
    );
    let report = String::from_utf8(checked.stdout).unwrap();
    let mut lines = report.lines();
    for name in names {
        let line = lines.next().expect("missing theorem dependencies");
        let suffix = line
            .strip_prefix(&format!("'{name}' "))
            .unwrap_or_else(|| panic!("expected {name}: {line}"));
        if suffix != "does not depend on any axioms" {
            let list = suffix
                .strip_prefix("depends on axioms: [")
                .unwrap()
                .strip_suffix(']')
                .unwrap();
            for axiom in list.split(',') {
                assert!(
                    matches!(axiom.trim(), "propext" | "Classical.choice" | "Quot.sound"),
                    "{line}"
                );
            }
        }
    }
    assert!(lines.next().is_none(), "{report}");
}
