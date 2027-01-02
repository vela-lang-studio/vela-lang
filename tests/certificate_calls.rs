#![cfg(all(target_arch = "x86_64", target_os = "linux"))]

use std::{fs, process::Command};
use xeno::certify;

#[path = "support/axioms.rs"]
mod axioms;

const SOURCE: &str = include_str!("../proof/examples/tail_room.xeno");
const PROOF: &str = include_str!("../proof/examples/tail_room.lean");

#[test]
fn automatic_call_passes_transformed_arguments_and_resumes_in_the_caller() {
    let cert = certify(SOURCE, None).unwrap();
    assert_eq!(cert.symbol, "tail_room");
    assert!(cert.lean.contains("Calls.Preserves subject text"));
    run_c(
        &cert.object,
        r#"
        #include <stdint.h>
        int64_t tail_room(int64_t, int64_t);
        int main(void) {
            if (tail_room(0, 1) != 0) return 1;
            if (tail_room(3, 29) != 25) return 2;
            if (tail_room(0, INT64_MAX) != INT64_MAX - 1) return 3;
            if (tail_room(INT64_MAX - 1, INT64_MAX) != 0) return 4;
            return 0;
        }
        "#,
    );
}

fn run_c(object: &[u8], caller: &str) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("entry.o"), object).unwrap();
    fs::write(dir.path().join("caller.c"), caller).unwrap();
    let linked = Command::new("cc")
        .current_dir(dir.path())
        .args(["-std=c11", "-O2", "caller.c", "entry.o", "-o", "run"])
        .output()
        .unwrap();
    assert!(linked.status.success(), "{linked:?}");
    let run = Command::new(dir.path().join("run")).status().unwrap();
    assert!(run.success(), "{run}");
}

#[test]
fn manual_call_links_the_leaf_contract_to_the_original_inputs() {
    let cert = certify(SOURCE, Some(PROOF)).unwrap();
    assert!(cert.lean.contains("Calls.Certified subject text"));
    assert!(cert.lean.contains("Calls.Meets subject"));
    let replay = format!(
        "{}\n{}\n{}",
        cert.lean,
        include_str!("../proof/examples/tail_room_scope.lean"),
        r#"
        namespace Xeno
        set_option maxRecDepth 16384 in
        example : subject.layout.resume = 151 ∧ subject.layout.target = 246 ∧
            subject.stackWords = 13 ∧ text.length = 416 ∧ subject.codeBound = 1182 := by decide
        end Xeno
        "#,
    );
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("Replay.lean"), replay).unwrap();
    let checked = Command::new("lean")
        .current_dir(dir.path())
        .args(["-DwarningAsError=true", "Replay.lean"])
        .output()
        .unwrap();
    axioms::check(
        checked,
        &[
            "Xeno.object_correct",
            "Xeno.cannotIgnoreUncalledInputs",
            "Xeno.cannotIgnoreUnreturnedResults",
            "Xeno.cannotIgnoreInvalidInput",
            "Xeno.cannotWeakenLeafContract",
        ],
    );
}

#[test]
fn changed_call_or_helper_cannot_reuse_the_same_contract() {
    let wrong_order = SOURCE.replace(
        "distance(capacity, used + 1)",
        "distance(used + 1, capacity)",
    );
    let err = certify(&wrong_order, None).unwrap_err();
    assert!(err.message.contains("precondition"), "{err:?}");

    let overflowing = SOURCE.replace(
        "distance(capacity, used + 1)",
        "distance(capacity, used + 2)",
    );
    let err = certify(&overflowing, None).unwrap_err();
    assert!(err.message.contains("integer overflow"), "{err:?}");

    for changed in [
        SOURCE.replace("return end - start;", "return end;"),
        SOURCE.replace("ensures result == end - start;", "ensures result >= 0;"),
    ] {
        let err = certify(&changed, Some(PROOF)).unwrap_err();
        assert!(err.message.contains("Lean certificate rejected"), "{err:?}");
    }
}

#[test]
fn unmodeled_effects_are_rejected_on_both_sides_of_the_call() {
    for (source, expected) in [
        (SOURCE.replace("== end -", "== old(end) -"), "old"),
        (
            SOURCE.replace("capacity - (used + 1)", "old(capacity) - (used + 1)"),
            "old",
        ),
        (
            SOURCE.replace(
                "ensures result == end - start;",
                "ensures result == end - start; decreases end;",
            ),
            "decreases",
        ),
        (
            String::from(
                r#"
            fn touch(xs:&mut Vec<i64>) -> i64 modifies xs[0..0]; { return 0; }
            pub extern "C" fn call() -> i64 { let mut xs = vec::new(); return touch(&mut xs); }
        "#,
            ),
            "modifies",
        ),
    ] {
        for proof in [None, Some(PROOF)] {
            let error = certify(&source, proof).unwrap_err();
            assert!(error.message.contains(expected), "{error:?}");
        }
    }
}

#[test]
fn no_arguments_and_six_permuted_arguments_use_the_same_call_rule() {
    let zero = r#"
        pub extern "C" fn default_size() -> i64 ensures result == 64; { return size(); }
        fn size() -> i64 ensures result == 64; { return 64; }
    "#;
    run_c(
        &certify(zero, None).unwrap().object,
        "#include <stdint.h>\nint64_t default_size(void); int main(void) { return default_size() != 64; }",
    );

    let six = r#"
        pub extern "C" fn flags(a:i64,b:i64,c:i64,d:i64,e:i64,f:i64) -> i64 {
            return pack(f,e,d,c,b,a);
        }
        fn pack(a:i64,b:i64,c:i64,d:i64,e:i64,f:i64) -> i64 {
            let low = (a & 1) | (b & 2) | (c & 4);
            let high = (d & 8) | (e & 16) | (f & 32);
            if low == 0 { return high; }
            return high | low;
        }
    "#;
    run_c(
        &certify(six, None).unwrap().object,
        r#"
        #include <stdint.h>
        int64_t flags(int64_t, int64_t, int64_t, int64_t, int64_t, int64_t);
        int main(void) {
            for (int mask = 0; mask < 64; ++mask)
                if (flags(mask & 32, mask & 16, mask & 8, mask & 4, mask & 2, mask & 1)
                      != mask) return 1;
            return 0;
        }
        "#,
    );
}

#[test]
fn only_the_named_local_scalar_leaf_is_certified() {
    let entry = r#"pub extern "C" fn call(x:i64) -> i64 { return helper(x); }"#;
    for (helper, expected) in [
        ("extern \"C\" fn helper(x:i64) -> i64;", "function set"),
        (
            "pub extern \"C\" fn helper(x:i64) -> i64 { return x; }",
            "function set",
        ),
        (
            "fn helper(x:i64) -> i64 { return helper(x); }",
            "unsupported certified expression",
        ),
        (
            "fn helper(x:i64) -> i64 { return call(x); }",
            "unsupported certified expression",
        ),
        (
            "fn helper(x:i64) -> i64 { return math::abs(x); }",
            "unsupported certified expression",
        ),
        (
            "fn helper(x:i64) -> i64 { return x; } fn extra() -> i64 { return 0; }",
            "function set",
        ),
    ] {
        let source = format!("{entry}\n{helper}");
        let err = certify(&source, Some(PROOF)).unwrap_err();
        assert!(err.message.contains(expected), "{err:?}");
    }
}

#[test]
fn the_helper_obeys_the_same_signature_and_statement_limits() {
    let code = format!(
        "fn many() -> i64 {{ {} return 0; }}",
        "assert true; ".repeat(256)
    );
    for (declaration, call, expected) in [
        (code.as_str(), "many()", "statement depth exceeds 256"),
        (
            "fn narrow(x:u8) -> i64 { return 1; }",
            "narrow(i8(1))",
            "expected u8, found i8",
        ),
        (
            "fn flag(x:bool) -> i64 { return 1; }",
            "flag(true)",
            "certified parameters must be integers",
        ),
        (
            "fn seven(a:i64,b:i64,c:i64,d:i64,e:i64,f:i64,g:i64) -> i64 { return g; }",
            "seven(1,2,3,4,5,6,7)",
            "unsupported certified function",
        ),
    ] {
        let source =
            format!(r#"{declaration} pub extern "C" fn entry() -> i64 {{ return {call}; }}"#);
        for proof in [None, Some(PROOF)] {
            let err = certify(&source, proof).unwrap_err();
            assert!(err.message.contains(expected), "{err:?}");
        }
    }
}

#[test]
fn a_single_function_missing_the_c_entry_point_keeps_its_source_location() {
    let source = "fn local(x:i64) -> i64 { return x; }";
    let err = certify(source, None).unwrap_err();
    assert_eq!(err.offset, source.find("local"));
    assert_eq!(err.message, "unsupported certified function");
}
