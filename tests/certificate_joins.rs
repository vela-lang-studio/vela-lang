#![cfg(all(target_arch = "x86_64", target_os = "linux"))]

use std::{fs, process::Command};
use xeno::certify;

fn run_caller(object: &[u8], caller: &str) {
    let temp = tempfile::tempdir().unwrap();
    fs::write(temp.path().join("xeno.o"), object).unwrap();
    fs::write(temp.path().join("caller.c"), caller).unwrap();
    let link = Command::new("cc")
        .current_dir(temp.path())
        .args(["-std=c11", "-O2", "caller.c", "xeno.o", "-o", "run"])
        .output()
        .unwrap();
    assert!(
        link.status.success(),
        "{}",
        String::from_utf8_lossy(&link.stderr)
    );
    let status = Command::new("./run")
        .current_dir(temp.path())
        .status()
        .unwrap();
    assert!(status.success(), "{status}");
}

#[test]
fn branch_assignments_reach_a_shared_return_and_postconditions() {
    let source = r#"pub extern "C" fn sorted(x:i64,y:i64) -> i64
        ensures result >= x;
        ensures result >= y;
        ensures result == x || result == y;
    {
        let mut high = 0;
        let mut low = 0;
        if x > y {
            high = x;
            low = y;
        } else {
            high = y;
            low = x;
        }
        assert low <= high;
        return high;
    }"#;
    let cert = certify(source, None).unwrap();
    run_caller(
        &cert.object,
        r#"
        #include <stdint.h>
        int64_t sorted(int64_t, int64_t);
        int main(void) {
            int64_t values[] = {INT64_MIN, INT64_MAX, 0, -12, 41, -15};
            for (int i = 0; i < 6; ++i)
                for (int j = 0; j < 6; ++j) {
                    int64_t x = values[i], y = values[j];
                    if (sorted(x,y) != (x > y ? x : y)) return 1;
                }
            return 0;
        }
    "#,
    );
}

#[test]
fn manual_proof_checks_a_join_and_rejects_a_wrong_assignment() {
    let source = fs::read_to_string("proof/examples/magnitude.xeno").unwrap();
    let proof = fs::read_to_string("proof/examples/magnitude.lean").unwrap();
    let cert = certify(&source, Some(&proof)).unwrap();
    run_caller(
        &cert.object,
        r#"
        #include <stdint.h>
        int64_t magnitude(int64_t);
        int main(void) {
            if (magnitude(INT64_MIN + 1) != INT64_MAX) return 1;
            if (magnitude(INT64_MAX) != INT64_MAX) return 2;
            for (int64_t i = -4096; i < 4096; ++i)
                if (magnitude(i) != (i < 0 ? -i : i)) return 3;
            return 0;
        }
    "#,
    );
    let changed = source.replace("value = -x;", "value = x;");
    let err = certify(&changed, Some(&proof)).unwrap_err();
    assert!(err.message.contains("Lean certificate rejected"), "{err:?}");
}

#[test]
fn the_certificate_proves_a_linear_limit_for_repeated_joins() {
    let step = "if x < 0 { v = v ^ 1; } else { v = v ^ 2; }\n";
    let source = format!(
        "pub extern \"C\" fn chain(x:i64) -> i64 ensures result == x; \
         {{ let mut v = x; {} return v; }}",
        step.repeat(10)
    );
    let cert = certify(&source, None).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let proof = cert.lean
        + r#"
example : Xeno.text.length ≤ Xeno.subject.codeBound := Xeno.object_correct.1
set_option maxRecDepth 8192 in
example : Xeno.text.length < 2000 := by decide
example : Xeno.StackBound Xeno.subject Xeno.text := Xeno.object_correct.2.1
set_option maxRecDepth 8192 in
example : Xeno.subject.stackWords = 32 := by decide
"#;
    fs::write(temp.path().join("Bound.lean"), proof).unwrap();
    let lean = Command::new("lean")
        .current_dir(temp.path())
        .args(["-DwarningAsError=true", "Bound.lean"])
        .output()
        .unwrap();
    assert!(
        lean.status.success(),
        "{}",
        String::from_utf8_lossy(&lean.stdout)
    );
}

#[test]
fn early_returns_cleanup_nested_scopes_and_bypass_unsafe_suffixes() {
    let source = r#"pub extern "C" fn ratio(x:i64,d:i64) -> i64
        ensures d != 0 || result == 42;
    {
        let mut value = 0;
        if d == 0 {
            let answer = 42;
            return answer;
        } else {
            let special = d == -1;
            if special {
                let least = -9223372036854775808;
                if x == least { return 9223372036854775807; }
                value = -x;
            } else {
                let normal = x / d;
                value = normal;
            }
        }
        assert d != 0;
        return value;
    }"#;
    let cert = certify(source, None).unwrap();
    run_caller(
        &cert.object,
        r#"
        #include <stdint.h>
        int64_t ratio(int64_t, int64_t);
        int main(void) {
            int64_t samples[] = {INT64_MIN, INT64_MAX, -1, 0, 1, -7, 31};
            for (int i = 0; i < 7; ++i)
                for (int j = 0; j < 7; ++j) {
                    int64_t x = samples[i], d = samples[j];
                    int64_t want = d == 0 ? 42 : (x == INT64_MIN && d == -1 ? INT64_MAX : x / d);
                    if (ratio(x,d) != want) return 1;
                }
            return 0;
        }
    "#,
    );
    let bad = source.replace("return answer;", "value = answer;");
    let err = certify(&bad, None).unwrap_err();
    assert!(err.message.contains("assert"), "{err:?}");
}
